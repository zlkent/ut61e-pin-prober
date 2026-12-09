use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;
use ut61e_core::beep::{BeepKind, play_beep};
use ut61e_core::calibration::{CalibrationCollector, CalibrationStep, ProbeCalibration};
use ut61e_core::chip::{ChipConfig, ChipSession, PackageType, ProbeDirection};
use ut61e_core::dmm::mock::MockReadingKind;
use ut61e_core::dmm::{
    Command, MeasuredValue, Measurement, MockMeterState, MockScriptStep, MockTransport, Mode,
    Transport, UsbTransport, Ut61eClient, format_ohms, format_volts, list_usb_devices,
};
use ut61e_core::i18n::{Language, tr};
use ut61e_core::probe_fsm::{FsmPhase, ProbeEvent, ProbeFsm, ProbeFsmConfig, SoundOutput, TargetPass};
use ut61e_core::storage::{
    AppConfig, compare_sessions, default_session_path, list_sessions, load_app_config,
    load_session_json, render_session_csv_lang, render_session_markdown_lang, save_app_config,
    save_session_json,
};

#[derive(Parser)]
#[command(
    name = "ut61e-cli",
    version,
    about = "UNI-T UT61E+ IC pin batch prober & comparator CLI (zh-CN / en-US / AI --json)"
)]
struct Cli {
    /// 指定 USB HID 设备序列号 / Target USB HID serial number (optional)
    #[arg(long, global = true)]
    serial: Option<String>,

    /// 界面与输出语言 / Output language (zh or en; defaults to saved config)
    #[arg(long, global = true, value_enum)]
    lang: Option<LangArg>,

    /// 以结构化 JSON 输出（适合 AI 调用） / Structured JSON output
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 列出已连接的 UT61E+ USB 设备（支持 CP2110 / CH9329 / CH9325）
    Devices {
        /// 显示系统所有 USB HID 设备以便排查线材型号
        #[arg(long)]
        all: bool,
    },

    /// 读取万用表实时测量值（默认自动应用已保存的表笔短接校准）
    Read {
        /// 连续读取次数
        #[arg(long, default_value_t = 1)]
        count: usize,
        /// 多次读取间隔（毫秒）
        #[arg(long, default_value_t = 250)]
        interval_ms: u64,
        /// 输出原始值，不扣除表笔校准阻值
        #[arg(long)]
        raw: bool,
        /// 使用模拟万用表模式
        #[arg(long)]
        mock: bool,
        /// 模拟阻值读数 (Ω)
        #[arg(long)]
        mock_ohm: Option<f64>,
        /// 模拟直流电压读数 (V)
        #[arg(long)]
        mock_volt: Option<f64>,
    },

    /// 表笔短接校准（两支表笔碰在一起自动采稳或手动设置偏移）
    Calibrate {
        /// 自动采稳采样点数
        #[arg(long, default_value_t = 5)]
        samples: usize,
        /// 手动直接设置表笔阻值 (Ω)
        #[arg(long)]
        set_ohms: Option<f64>,
        /// 清除已保存的校准偏移
        #[arg(long)]
        clear: bool,
        /// 仅查看当前校准状态
        #[arg(long)]
        show: bool,
        /// 使用模拟表笔短接数据 (0.31 Ω)
        #[arg(long)]
        mock: bool,
    },

    /// 向 UT61E+ 发送远程按键指令 (hold/rel/range/auto/select/select2/light/minmax/...)
    Command {
        /// 指令名称
        name: String,
    },

    /// 批量点测芯片引脚（自动识别稳定读数与抬笔换脚）
    Probe {
        /// 芯片型号名称，例如 24C02、STM32F103
        #[arg(long)]
        chip: Option<String>,
        /// 电路板位号，例如 U1
        #[arg(long, default_value = "U1")]
        designator: String,
        /// 封装类型
        #[arg(long, value_enum, default_value_t = PackageArg::DipSop)]
        package: PackageArg,
        /// 引脚总数
        #[arg(long)]
        pins: Option<u32>,
        /// 起始测量脚号
        #[arg(long, default_value_t = 1)]
        start_pin: u32,
        /// 测量顺序方向
        #[arg(long, value_enum, default_value_t = DirectionArg::Ascending)]
        direction: DirectionArg,
        /// 到达末脚后不回绕覆盖前面引脚
        #[arg(long)]
        no_wrap: bool,
        /// 测量轮次模式
        #[arg(long, value_enum, default_value_t = PassArg::Auto)]
        mode: PassArg,
        /// 已有记录文件路径（用于分两轮先测阻值、再上电测电压追加写入）
        #[arg(long)]
        load: Option<PathBuf>,
        /// 输出 JSON 记录文件路径（默认写入 records/ 目录）
        #[arg(long)]
        out: Option<PathBuf>,
        /// 采样周期（毫秒）
        #[arg(long, default_value_t = 220)]
        interval_ms: u64,
        /// 关闭提示音（等价于 --sound off）
        #[arg(long)]
        no_beep: bool,
        /// 提示音输出方式（computer=电脑, meter=万用表, both=同时, off=关闭）
        #[arg(long, value_enum)]
        sound: Option<SoundArg>,
        /// 使用内置模拟点测序列测试全流程
        #[arg(long)]
        mock: bool,
    },

    /// 管理与导出已保存的芯片测量记录
    Records {
        #[command(subcommand)]
        action: RecordsCmd,
    },
}

#[derive(Subcommand)]
enum RecordsCmd {
    /// 列出已保存的芯片记录文件
    List {
        /// 记录目录（默认读取配置中的目录）
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// 查看或导出指定芯片记录
    Show {
        /// JSON 记录文件路径
        file: PathBuf,
        /// 仅筛选特定脚号（方便 AI 查询单脚）
        #[arg(long)]
        pin: Option<u32>,
        /// 输出格式
        #[arg(long, value_enum, default_value_t = ShowFormat::Table)]
        format: ShowFormat,
    },
    /// 对比正常参考芯片与待测芯片每脚阻值/电压差异
    Compare {
        /// 参考好板芯片 JSON 文件
        good: PathBuf,
        /// 待测板芯片 JSON 文件
        test: PathBuf,
        /// 阻值允许偏差百分比 (%)
        #[arg(long, default_value_t = 20.0)]
        ohm_tol_pct: f64,
        /// 电压允许偏差百分比 (%)
        #[arg(long, default_value_t = 10.0)]
        volt_tol_pct: f64,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum PackageArg {
    DipSop,
    QfpQfn,
    SotTo,
    SingleRow,
}

impl From<PackageArg> for PackageType {
    fn from(value: PackageArg) -> Self {
        match value {
            PackageArg::DipSop => PackageType::DipSop,
            PackageArg::QfpQfn => PackageType::QfpQfn,
            PackageArg::SotTo => PackageType::SotTo,
            PackageArg::SingleRow => PackageType::SingleRow,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum DirectionArg {
    Ascending,
    Descending,
}

impl From<DirectionArg> for ProbeDirection {
    fn from(value: DirectionArg) -> Self {
        match value {
            DirectionArg::Ascending => ProbeDirection::Ascending,
            DirectionArg::Descending => ProbeDirection::Descending,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum PassArg {
    Auto,
    Resistance,
    Voltage,
}

impl From<PassArg> for TargetPass {
    fn from(value: PassArg) -> Self {
        match value {
            PassArg::Auto => TargetPass::Auto,
            PassArg::Resistance => TargetPass::ResistanceOnly,
            PassArg::Voltage => TargetPass::VoltageOnly,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum SoundArg {
    Computer,
    Meter,
    Both,
    Off,
}

impl From<SoundArg> for SoundOutput {
    fn from(value: SoundArg) -> Self {
        match value {
            SoundArg::Computer => SoundOutput::Computer,
            SoundArg::Meter => SoundOutput::Meter,
            SoundArg::Both => SoundOutput::Both,
            SoundArg::Off => SoundOutput::Off,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum LangArg {
    Zh,
    En,
}

impl From<LangArg> for Language {
    fn from(value: LangArg) -> Self {
        match value {
            LangArg::Zh => Language::ZhCn,
            LangArg::En => Language::EnUs,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ShowFormat {
    Table,
    Json,
    Csv,
    Markdown,
}

#[derive(Serialize)]
struct ReadOutput {
    index: usize,
    mode: String,
    mode_en: String,
    range: String,
    unit: String,
    raw_display: String,
    is_overload: bool,
    raw_ohms: Option<f64>,
    calibrated_ohms: Option<f64>,
    calibrated_display: String,
    lead_offset_ohms: f64,
    calibration_applied: bool,
    volts: Option<f64>,
    flags: ut61e_core::dmm::StatusFlags,
}

fn open_real_client(serial: Option<&str>) -> ut61e_core::Result<Ut61eClient<UsbTransport>> {
    let transport = match serial {
        Some(s) => UsbTransport::open_by_serial(s)?,
        None => UsbTransport::open_first()?,
    };
    let mut client = Ut61eClient::new(transport);
    let _ = client.discard_input();
    Ok(client)
}

fn build_read_output(
    index: usize,
    m: &Measurement,
    cal: &ProbeCalibration,
    apply_cal: bool,
) -> ReadOutput {
    let raw_ohms = m.resistance_ohms();
    let calibrated_ohms = raw_ohms.map(|v| if apply_cal { cal.apply_to_ohms(v) } else { v });
    let volts = m.voltage_volts();
    let calibrated_display = if m.is_overload() {
        "OL".to_string()
    } else if let Some(ohms) = calibrated_ohms {
        format_ohms(ohms)
    } else if let Some(v) = volts {
        format_volts(v)
    } else {
        match &m.value {
            MeasuredValue::Normal(v) => format!("{v} {}", m.unit),
            MeasuredValue::Blank => "----".to_string(),
            MeasuredValue::NcvLevel(lvl) => format!("NCV等级 {lvl}"),
            MeasuredValue::Overload => "OL".to_string(),
        }
    };

    ReadOutput {
        index,
        mode: m.mode_zh.clone(),
        mode_en: m.mode_name.clone(),
        range: m.range_label.clone(),
        unit: m.unit.clone(),
        raw_display: m.display_raw.trim().to_string(),
        is_overload: m.is_overload(),
        raw_ohms,
        calibrated_ohms,
        calibrated_display,
        lead_offset_ohms: if apply_cal && cal.enabled {
            cal.lead_resistance_ohms
        } else {
            0.0
        },
        calibration_applied: apply_cal && cal.enabled && raw_ohms.is_some(),
        volts,
        flags: m.flags,
    }
}

fn run(lang_out: &mut Language) -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let mut cfg: AppConfig = load_app_config();
    let lang = cli.lang.map(Language::from).unwrap_or(cfg.language);
    *lang_out = lang;

    match cli.command {
        Commands::Devices { all } => {
            let devs = list_usb_devices(all)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&devs)?);
            } else if devs.is_empty() {
                if all {
                    println!(
                        "{}",
                        tr(lang, "未检测到任何 USB HID 设备。", "No USB HID devices found.")
                    );
                } else {
                    println!(
                        "{}",
                        tr(
                            lang,
                            "未检测到 UT61E+ USB 桥接设备 (CP2110 / CH9329 / CH9325)。",
                            "No UT61E+ USB bridge found (CP2110 / CH9329 / CH9325)."
                        )
                    );
                    println!(
                        "{}",
                        tr(
                            lang,
                            "可运行 `ut61e-cli devices --all` 查看全部 HID 设备，并确认已长按万用表 [USB] 键。",
                            "Run `ut61e-cli devices --all` to inspect all HID devices and make sure [USB] is enabled on the meter."
                        )
                    );
                }
            } else {
                println!(
                    "{}",
                    match lang {
                        Language::ZhCn => format!("已发现 {} 个 HID 设备:", devs.len()),
                        Language::EnUs => format!("Found {} HID device(s):", devs.len()),
                    }
                );
                for (i, d) in devs.iter().enumerate() {
                    let unknown = tr(lang, "未知", "Unknown");
                    println!(
                        "  [{}] {}: {} | VID:PID={:04X}:{:04X} | {}: {} | {}: {} | {}: {}",
                        i + 1,
                        tr(lang, "桥接", "Bridge"),
                        d.bridge.as_deref().unwrap_or(unknown),
                        d.vid,
                        d.pid,
                        tr(lang, "序列号", "Serial"),
                        d.serial.as_deref().unwrap_or("-"),
                        tr(lang, "产品", "Product"),
                        d.product.as_deref().unwrap_or("-"),
                        tr(lang, "路径", "Path"),
                        d.path
                    );
                }
            }
        }

        Commands::Read {
            count,
            interval_ms,
            raw,
            mock,
            mock_ohm,
            mock_volt,
        } => {
            let apply_cal = !raw;
            if mock || mock_ohm.is_some() || mock_volt.is_some() {
                let state = MockMeterState::new();
                if let Some(v) = mock_volt {
                    state.set_dc_volt(v);
                } else if let Some(o) = mock_ohm {
                    state.set_ohm(o);
                } else {
                    state.set_ohm(1000.32);
                }
                let mut client = Ut61eClient::new(MockTransport::new(state));
                read_loop(
                    &mut client,
                    count,
                    interval_ms,
                    &cfg.calibration,
                    apply_cal,
                    cli.json,
                    lang,
                )?;
            } else {
                let mut client = open_real_client(cli.serial.as_deref())?;
                read_loop(
                    &mut client,
                    count,
                    interval_ms,
                    &cfg.calibration,
                    apply_cal,
                    cli.json,
                    lang,
                )?;
            }
        }

        Commands::Calibrate {
            samples,
            set_ohms,
            clear,
            show,
            mock,
        } => {
            if show {
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&cfg.calibration)?);
                } else {
                    print_calibration(&cfg.calibration, lang);
                }
                return Ok(());
            }
            if clear {
                cfg.calibration.clear();
                save_app_config(&cfg)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&cfg.calibration)?);
                } else {
                    println!(
                        "{}",
                        tr(
                            lang,
                            "已清除表笔校准偏移 (0.000 Ω)。",
                            "Probe lead calibration cleared (0.000 Ω)."
                        )
                    );
                }
                return Ok(());
            }
            if let Some(ohms) = set_ohms {
                cfg.calibration.set_manual(ohms, 1);
                save_app_config(&cfg)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&cfg.calibration)?);
                } else {
                    match lang {
                        Language::ZhCn => println!(
                            "已手动设置表笔校准偏移为 {:.3} Ω。",
                            cfg.calibration.lead_resistance_ohms
                        ),
                        Language::EnUs => println!(
                            "Manual probe lead offset set to {:.3} Ω.",
                            cfg.calibration.lead_resistance_ohms
                        ),
                    }
                }
                return Ok(());
            }

            // 自动采稳校准
            if mock {
                let state = MockMeterState::new();
                state.set_script(vec![
                    MockScriptStep {
                        mode: Mode::Ohm,
                        reading: MockReadingKind::Overload,
                        repeat: 1,
                    },
                    MockScriptStep {
                        mode: Mode::Ohm,
                        reading: MockReadingKind::Normal(0.31),
                        repeat: samples.max(3) + 1,
                    },
                ]);
                let mut client = Ut61eClient::new(MockTransport::new(state));
                run_auto_calibration(&mut client, samples, &mut cfg, cli.json, lang)?;
            } else {
                let mut client = open_real_client(cli.serial.as_deref())?;
                run_auto_calibration(&mut client, samples, &mut cfg, cli.json, lang)?;
            }
        }

        Commands::Command { name } => {
            let cmd = Command::from_cli_name(&name)?;
            let mut client = open_real_client(cli.serial.as_deref())?;
            client.send_command(cmd)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({ "ok": true, "command": name })
                );
            } else {
                println!("{}: {name}", tr(lang, "已发送按键指令", "Command sent"));
            }
        }

        Commands::Probe {
            chip,
            designator,
            package,
            pins,
            start_pin,
            direction,
            no_wrap,
            mode,
            load,
            out,
            interval_ms,
            no_beep,
            sound,
            mock,
        } => {
            let pkg: PackageType = package.into();
            let pin_count = pins.unwrap_or_else(|| pkg.default_pin_count());
            pkg.validate_pin_count_lang(pin_count, lang)?;

            let chip_name = chip.unwrap_or_else(|| tr(lang, "未命名芯片", "Unnamed IC").to_string());
            let mut session = if let Some(ref existing) = load {
                load_session_json(existing)?
            } else {
                let chip_cfg = ChipConfig {
                    name: chip_name,
                    designator,
                    notes: String::new(),
                    package: pkg,
                    pin_count,
                    start_pin: start_pin.clamp(1, pin_count),
                    direction: direction.into(),
                    wrap_around: !no_wrap,
                };
                ChipSession::new(chip_cfg, cfg.calibration.clone())
            };

            let out_path = out
                .or(load)
                .unwrap_or_else(|| default_session_path(&cfg.records_dir, &session));

            let mut fsm_cfg: ProbeFsmConfig = cfg.fsm_config.clone();
            if no_beep {
                fsm_cfg.beep_enabled = false;
                fsm_cfg.sound_output = SoundOutput::Off;
            } else if let Some(s) = sound {
                let out_mode: SoundOutput = s.into();
                fsm_cfg.sound_output = out_mode;
                fsm_cfg.beep_enabled = out_mode != SoundOutput::Off;
            }
            let mut fsm = ProbeFsm::new(&session.chip, fsm_cfg, mode.into());
            fsm.language = lang;
            fsm.start();

            if mock {
                let state = MockMeterState::new();
                let mut steps = Vec::new();
                let target_mode = if matches!(mode, PassArg::Voltage) {
                    Mode::DcV
                } else {
                    Mode::Ohm
                };
                for (idx, _pin) in fsm.order().iter().enumerate() {
                    let reading = if target_mode == Mode::DcV {
                        MockReadingKind::Normal(1.2 + idx as f64 * 0.5)
                    } else {
                        MockReadingKind::Normal(220.0 + idx as f64 * 150.0 + cfg.calibration.lead_resistance_ohms)
                    };
                    steps.push(MockScriptStep {
                        mode: target_mode,
                        reading,
                        repeat: fsm.config.stable_samples,
                    });
                    steps.push(MockScriptStep {
                        mode: target_mode,
                        reading: if target_mode == Mode::DcV {
                            MockReadingKind::Normal(0.0)
                        } else {
                            MockReadingKind::Overload
                        },
                        repeat: fsm.config.lift_samples,
                    });
                }
                state.set_script(steps);
                let mut client = Ut61eClient::new(MockTransport::new(state));
                run_probe_loop(
                    &mut client,
                    &mut fsm,
                    &cfg.calibration,
                    &mut session,
                    &out_path,
                    if interval_ms == 220 { 10 } else { interval_ms },
                    cli.json,
                    lang,
                )?;
            } else {
                let mut client = open_real_client(cli.serial.as_deref())?;
                run_probe_loop(
                    &mut client,
                    &mut fsm,
                    &cfg.calibration,
                    &mut session,
                    &out_path,
                    interval_ms,
                    cli.json,
                    lang,
                )?;
            }
        }

        Commands::Records { action } => match action {
            RecordsCmd::List { dir } => {
                let target_dir = dir.unwrap_or(cfg.records_dir);
                let list = list_sessions(&target_dir)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&list)?);
                } else if list.is_empty() {
                    match lang {
                        Language::ZhCn => {
                            println!("目录 `{}` 下暂无芯片测量记录。", target_dir.display())
                        }
                        Language::EnUs => {
                            println!("No IC records found in `{}`.", target_dir.display())
                        }
                    }
                } else {
                    match lang {
                        Language::ZhCn => println!("共找到 {} 条芯片记录:", list.len()),
                        Language::EnUs => println!("Found {} IC record(s):", list.len()),
                    }
                    for item in list {
                        println!(
                            "  - {} ({}) [{} {}{}] {} {}/{} | {} {}/{} | {} | {}",
                            item.chip_name,
                            item.designator,
                            item.package,
                            item.pin_count,
                            tr(lang, "脚", "P"),
                            tr(lang, "阻值", "Ω"),
                            item.resistance_measured,
                            item.pin_count,
                            tr(lang, "电压", "V"),
                            item.voltage_measured,
                            item.pin_count,
                            item.updated_at,
                            item.path
                        );
                    }
                }
            }
            RecordsCmd::Show { file, pin, format } => {
                let mut session = load_session_json(&file)?;
                if let Some(p) = pin {
                    session.pins.retain(|rec| rec.pin == p);
                }
                if cli.json || matches!(format, ShowFormat::Json) {
                    println!("{}", serde_json::to_string_pretty(&session)?);
                } else {
                    match format {
                        ShowFormat::Table => print_session_table(&session, lang),
                        ShowFormat::Csv => print!("{}", render_session_csv_lang(&session, lang)?),
                        ShowFormat::Markdown => {
                            print!("{}", render_session_markdown_lang(&session, lang))
                        }
                        ShowFormat::Json => unreachable!(),
                    }
                }
            }
            RecordsCmd::Compare {
                good,
                test,
                ohm_tol_pct,
                volt_tol_pct,
            } => {
                let good_s = load_session_json(&good)?;
                let test_s = load_session_json(&test)?;
                let report = compare_sessions(&good_s, &test_s, ohm_tol_pct, volt_tol_pct);
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    println!("{}", tr(lang, "=== 芯片对比报告 ===", "=== IC Comparison Report ==="));
                    println!("{}: {}", tr(lang, "参考好板", "Reference Good"), report.good_chip);
                    println!("{}: {}", tr(lang, "待测芯片", "Test IC"), report.test_chip);
                    match lang {
                        Language::ZhCn => println!(
                            "允许偏差: 阻值 ±{:.1}% | 电压 ±{:.1}% | 异常引脚数: {}",
                            report.ohm_tol_pct, report.volt_tol_pct, report.abnormal_count
                        ),
                        Language::EnUs => println!(
                            "Tolerances: Ω ±{:.1}% | V ±{:.1}% | Mismatches: {}",
                            report.ohm_tol_pct, report.volt_tol_pct, report.abnormal_count
                        ),
                    }
                    println!(
                        "{:<6} {:<14} {:<14} {:<12} {:<12} {}",
                        tr(lang, "脚号", "Pin"),
                        tr(lang, "好板阻值", "Ref Ω"),
                        tr(lang, "待测阻值", "Test Ω"),
                        tr(lang, "好板电压", "Ref V"),
                        tr(lang, "待测电压", "Test V"),
                        tr(lang, "状态", "Status")
                    );
                    for row in &report.rows {
                        println!(
                            "{:<6} {:<14} {:<14} {:<12} {:<12} {}",
                            row.pin,
                            row.good_ohm,
                            row.test_ohm,
                            row.good_volt,
                            row.test_volt,
                            row.status.label(lang)
                        );
                    }
                }
            }
        },
    }

    Ok(())
}

fn read_loop<T: Transport>(
    client: &mut Ut61eClient<T>,
    count: usize,
    interval_ms: u64,
    cal: &ProbeCalibration,
    apply_cal: bool,
    json_mode: bool,
    lang: Language,
) -> ut61e_core::Result<()> {
    let mut outputs = Vec::with_capacity(count);
    for i in 0..count {
        let m = client.poll_measurement()?;
        let out = build_read_output(i + 1, &m, cal, apply_cal);
        if !json_mode {
            let mode_disp = match lang {
                Language::ZhCn => &out.mode,
                Language::EnUs => &out.mode_en,
            };
            let cal_tag = if out.calibration_applied {
                match lang {
                    Language::ZhCn => format!(
                        " (原始 {} Ω, 已扣表笔 {:.3} Ω)",
                        out.raw_ohms.unwrap_or(0.0),
                        out.lead_offset_ohms
                    ),
                    Language::EnUs => format!(
                        " (raw {} Ω, -lead {:.3} Ω)",
                        out.raw_ohms.unwrap_or(0.0),
                        out.lead_offset_ohms
                    ),
                }
            } else {
                String::new()
            };
            println!(
                "[#{}] {} | {} | {}: {}{}",
                out.index,
                mode_disp,
                out.calibrated_display,
                tr(lang, "量程", "Range"),
                out.range,
                cal_tag
            );
        }
        outputs.push(out);
        if i + 1 < count {
            std::thread::sleep(Duration::from_millis(interval_ms));
        }
    }
    if json_mode {
        if count == 1 {
            println!("{}", serde_json::to_string_pretty(&outputs[0]).unwrap());
        } else {
            println!("{}", serde_json::to_string_pretty(&outputs).unwrap());
        }
    }
    Ok(())
}

fn run_auto_calibration<T: Transport>(
    client: &mut Ut61eClient<T>,
    samples: usize,
    cfg: &mut AppConfig,
    json_mode: bool,
    lang: Language,
) -> Result<(), Box<dyn std::error::Error>> {
    eprintln!(
        "{}",
        tr(
            lang,
            "请将红黑表笔金属尖端紧碰在一起（万用表需处于电阻 Ω 或通断档）...",
            "Press red & black probe tips firmly together (meter in Resistance Ω or Continuity mode)..."
        )
    );
    let mut collector = CalibrationCollector::new(samples);
    for _ in 0..80 {
        let m = client.poll_measurement()?;
        let step = collector.feed(&m);
        match step {
            CalibrationStep::WrongMode { .. }
            | CalibrationStep::WaitingForShort { .. }
            | CalibrationStep::Collecting { .. } => {
                eprintln!("{}", step.status_text(lang));
            }
            CalibrationStep::Completed {
                calibration,
                rel_warning,
            } => {
                cfg.calibration = calibration;
                save_app_config(cfg)?;
                if rel_warning {
                    eprintln!(
                        "{}",
                        tr(
                            lang,
                            "警告：校准期间检测到万用表开启了硬件 REL 模式，建议关闭万用表 REL 后重新校准。",
                            "Warning: Hardware REL was active during calibration; disable REL on meter and recalibrate."
                        )
                    );
                }
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&cfg.calibration)?);
                } else {
                    match lang {
                        Language::ZhCn => println!(
                            "表笔校准完成！已保存偏移: {:.3} Ω",
                            cfg.calibration.lead_resistance_ohms
                        ),
                        Language::EnUs => println!(
                            "Probe calibration complete! Saved offset: {:.3} Ω",
                            cfg.calibration.lead_resistance_ohms
                        ),
                    }
                }
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(tr(
        lang,
        "表笔校准超时：未在规定时间内采集到稳定的短接低阻读数",
        "Calibration timeout: did not capture stable shorted lead reading",
    )
    .into())
}

fn cli_trigger_sound<T: Transport>(
    client: &mut Ut61eClient<T>,
    cfg: &ProbeFsmConfig,
    kind: BeepKind,
    is_real_meter: bool,
) {
    if cfg.computer_sound_enabled() {
        play_beep(true, kind);
    }
    if is_real_meter && cfg.meter_sound_enabled() {
        let (count, gap_ms) = match kind {
            BeepKind::Captured | BeepKind::NextPin => (1, 0),
            BeepKind::CapturedUnstable => (2, 110),
            BeepKind::Finished => (3, 110),
            BeepKind::Error => (2, 180),
        };
        for i in 0..count {
            let _ = client.get_name();
            if i + 1 < count && gap_ms > 0 {
                std::thread::sleep(Duration::from_millis(gap_ms));
            }
        }
    }
}

fn run_probe_loop<T: Transport>(
    client: &mut Ut61eClient<T>,
    fsm: &mut ProbeFsm,
    cal: &ProbeCalibration,
    session: &mut ChipSession,
    out_path: &PathBuf,
    interval_ms: u64,
    json_mode: bool,
    lang: Language,
) -> Result<(), Box<dyn std::error::Error>> {
    let is_real_meter = !client.transport_name().contains("MOCK");
    match lang {
        Language::ZhCn => eprintln!(
            "开始批量点测：{} ({}) | 封装: {} | 起始脚: {} | 保存至: {}",
            session.chip.name,
            session.chip.designator,
            session.chip.package.short_label(lang),
            fsm.current_pin().unwrap_or(1),
            out_path.display()
        ),
        Language::EnUs => eprintln!(
            "Starting batch probe: {} ({}) | Pkg: {} | Start pin: {} | Save to: {}",
            session.chip.name,
            session.chip.designator,
            session.chip.package.short_label(lang),
            fsm.current_pin().unwrap_or(1),
            out_path.display()
        ),
    }
    if let Some(pin) = fsm.current_pin() {
        match lang {
            Language::ZhCn => eprintln!("--> 当前待测第 {pin} 脚，请落笔接触..."),
            Language::EnUs => eprintln!("--> Touch Pin {pin} with probe..."),
        }
    }

    while fsm.is_running() {
        let m = client.poll_measurement()?;
        let events = fsm.feed(&m, cal, session);
        for ev in events {
            match &ev {
                ProbeEvent::ModeMismatch { actual_mode, .. } => {
                    cli_trigger_sound(client, &fsm.config, BeepKind::Error, is_real_meter);
                    match lang {
                        Language::ZhCn => eprintln!(
                            "提示：当前万用表档位为 `{actual_mode}`，请切换到电阻或电压档。"
                        ),
                        Language::EnUs => eprintln!(
                            "Hint: meter is in `{actual_mode}`, switch to Resistance or Voltage."
                        ),
                    }
                }
                ProbeEvent::PinCaptured {
                    pin,
                    kind,
                    summary,
                    unstable,
                } => {
                    let beep_kind = if *unstable {
                        BeepKind::CapturedUnstable
                    } else {
                        BeepKind::Captured
                    };
                    cli_trigger_sound(client, &fsm.config, beep_kind, is_real_meter);
                    save_session_json(out_path, session)?;
                    if !json_mode {
                        match (lang, *unstable) {
                            (Language::ZhCn, true) => println!(
                                "✓ 第 {pin} 脚 {} 已记录: {summary}（充电/波动兜底锁定）（请抬笔切下一脚）",
                                kind.label(lang)
                            ),
                            (Language::ZhCn, false) => println!(
                                "✓ 第 {pin} 脚 {} 已记录: {summary}（请抬笔切下一脚）",
                                kind.label(lang)
                            ),
                            (Language::EnUs, true) => println!(
                                "✓ Pin {pin} {} recorded: {summary} (unstable auto-lock; lift probe)",
                                kind.label(lang)
                            ),
                            (Language::EnUs, false) => println!(
                                "✓ Pin {pin} {} recorded: {summary} (lift probe to advance)",
                                kind.label(lang)
                            ),
                        }
                    }
                }
                ProbeEvent::AdvancedToPin { from_pin, to_pin } => {
                    if !json_mode {
                        match lang {
                            Language::ZhCn => {
                                println!("→ 第 {from_pin} 脚抬笔完成，自动切换到第 {to_pin} 脚")
                            }
                            Language::EnUs => {
                                println!("→ Pin {from_pin} lifted, advancing to Pin {to_pin}")
                            }
                        }
                    }
                }
                ProbeEvent::SessionFinished { last_pin } => {
                    cli_trigger_sound(client, &fsm.config, BeepKind::Finished, is_real_meter);
                    save_session_json(out_path, session)?;
                    if !json_mode {
                        match lang {
                            Language::ZhCn => println!(
                                "★ 第 {last_pin} 脚抬笔完成，本轮全部引脚测量完毕！已保存至 {}",
                                out_path.display()
                            ),
                            Language::EnUs => println!(
                                "★ Pin {last_pin} done — all pins completed! Saved to {}",
                                out_path.display()
                            ),
                        }
                    }
                }
            }
            if json_mode {
                println!("{}", serde_json::to_string(&ev)?);
            }
        }
        if matches!(fsm.phase(), FsmPhase::Finished) {
            break;
        }
        std::thread::sleep(Duration::from_millis(interval_ms));
    }

    save_session_json(out_path, session)?;
    if json_mode {
        println!(
            "{}",
            serde_json::json!({
                "event": "Saved",
                "data": { "path": out_path.to_string_lossy(), "session": session }
            })
        );
    }
    Ok(())
}

fn print_calibration(cal: &ProbeCalibration, lang: Language) {
    println!("{}:", tr(lang, "表笔短接校准状态", "Probe Lead Calibration"));
    println!(
        "  {}: {}",
        tr(lang, "是否启用自动扣减", "Auto Subtract Enabled"),
        if cal.enabled {
            tr(lang, "是", "Yes")
        } else {
            tr(lang, "否", "No")
        }
    );
    println!(
        "  {}: {:.3} Ω",
        tr(lang, "当前表笔阻值偏移", "Saved Lead Offset"),
        cal.lead_resistance_ohms
    );
    println!(
        "  {}: {}",
        tr(lang, "校准时间", "Calibrated At"),
        cal.calibrated_at
            .as_deref()
            .unwrap_or_else(|| tr(lang, "尚未校准", "Not calibrated"))
    );
}

fn print_session_table(session: &ChipSession, lang: Language) {
    match lang {
        Language::ZhCn => println!(
            "芯片: {} ({}) | 封装: {} | {} 脚 | 表笔偏移: {:.3} Ω",
            session.chip.name,
            session.chip.designator,
            session.chip.package.short_label(lang),
            session.chip.pin_count,
            session.calibration_snapshot.lead_resistance_ohms
        ),
        Language::EnUs => println!(
            "IC: {} ({}) | Pkg: {} | {} pins | Lead Offset: {:.3} Ω",
            session.chip.name,
            session.chip.designator,
            session.chip.package.short_label(lang),
            session.chip.pin_count,
            session.calibration_snapshot.lead_resistance_ohms
        ),
    }
    println!(
        "{:<6} {:<8} {:<18} {:<16} {}",
        tr(lang, "脚号", "Pin"),
        tr(lang, "名称", "Name"),
        tr(lang, "对地阻值(校准后)", "Resistance (Cal)"),
        tr(lang, "上电电压", "Voltage"),
        tr(lang, "备注", "Notes")
    );
    for p in &session.pins {
        let r_txt = p
            .resistance
            .as_ref()
            .map(|r| r.display_text_lang(lang))
            .unwrap_or_else(|| "-".to_string());
        let v_txt = p
            .voltage
            .as_ref()
            .map(|v| v.display_text())
            .unwrap_or_else(|| "-".to_string());
        let note = if p.note.is_empty() && p.is_likely_gnd() {
            tr(lang, "疑似GND", "Likely GND")
        } else {
            &p.note
        };
        println!("{:<6} {:<8} {:<18} {:<16} {}", p.pin, p.label, r_txt, v_txt, note);
    }
}

fn main() {
    let mut lang = Language::ZhCn;
    if let Err(err) = run(&mut lang) {
        if let Some(ut_err) = err.downcast_ref::<ut61e_core::Ut61Error>() {
            eprintln!("{}: {}", tr(lang, "错误", "Error"), ut_err.message(lang));
        } else {
            eprintln!("{}: {err}", tr(lang, "错误", "Error"));
        }
        std::process::exit(1);
    }
}
