use crate::chip_view::{
    ChipViewAction, draw_chip_package, draw_chip_preview, draw_package_thumbnail,
};
use crate::worker::{MeterWorker, WorkerCmd, WorkerEvent};
use eframe::egui;
use egui::{Color32, RichText, Rounding, Stroke, Vec2};
use std::path::PathBuf;
use ut61e_core::beep::{BeepKind, play_beep};
use ut61e_core::calibration::{CalibrationCollector, CalibrationStep};
use ut61e_core::chip::{ChipConfig, ChipSession, PackageType, ProbeDirection};
use ut61e_core::dmm::{Command, MeasuredValue, Measurement, format_ohms, format_volts};
use ut61e_core::i18n::{Language, tr};
use ut61e_core::probe_fsm::{
    FsmPhase, ProbeEvent, ProbeFsm, ProbeFsmConfig, SettlingTrend, SoundOutput, TargetPass,
};
use ut61e_core::storage::{
    AppConfig, CompareReport, compare_sessions, default_session_path, export_session_csv_lang,
    export_session_markdown_lang, load_app_config, load_session_json, save_app_config,
    save_session_json,
};

pub struct Ut61eApp {
    worker: MeterWorker,
    connected_label: Option<String>,
    is_mock: bool,
    latest_measurement: Option<Measurement>,
    status_banner: String,
    is_error_banner: bool,

    app_config: AppConfig,
    chip_draft: ChipConfig,
    pin_count_error: Option<String>,
    session: ChipSession,
    session_path: Option<PathBuf>,

    fsm: ProbeFsm,
    cal_collector: Option<CalibrationCollector>,
    cal_progress: Option<(usize, usize)>,
    cal_status_text: String,
    manual_cal_input: String,

    compare_report: Option<CompareReport>,
    good_ref_path: Option<PathBuf>,
    ohm_tol_pct: f64,
    volt_tol_pct: f64,

    // 按需弹窗开关
    show_chip_dialog: bool,
    show_cal_dialog: bool,
    show_settings_dialog: bool,
    show_rename_dialog: bool,
    rename_focus_pending: bool,
    rename_name: String,
    rename_designator: String,

    // 模拟模式输入值
    mock_ohm_val: f64,
    mock_volt_val: f64,

    // 自动截图导出（仅设置 UT61E_SCREENSHOT_BMP 环境变量时启用）
    screenshot_bmp: Option<PathBuf>,
    screenshot_frames: u32,
    screenshot_requested: bool,
    expect_mock_reading: bool,
}

impl Ut61eApp {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: crate::LaunchOptions) -> Self {
        let mut app_config = load_app_config();
        if let Some(lang) = launch.lang_override {
            app_config.language = lang;
        }
        let mut chip_draft = ChipConfig::default_for_lang(app_config.language);
        let mut session = ChipSession::new(chip_draft.clone(), app_config.calibration.clone());
        let mut session_path = None;
        if let Some(path) = launch.session_path {
            if let Ok(loaded) = load_session_json(&path) {
                chip_draft = loaded.chip.clone();
                session = loaded;
                session_path = Some(path);
            }
        }
        let mut fsm = ProbeFsm::new(&chip_draft, app_config.fsm_config.clone(), TargetPass::Auto);
        fsm.language = app_config.language;
        if session_path.is_some() {
            if let Some(target_pin) = session
                .chip
                .ordered_pins()
                .into_iter()
                .find(|&p| {
                    session
                        .pin(p)
                        .is_some_and(|r| r.resistance.is_none() || r.voltage.is_none())
                })
            {
                fsm.jump_to_pin(target_pin);
            }
        }
        let manual_cal_input = format!("{:.3}", app_config.calibration.lead_resistance_ohms);
        let worker = MeterWorker::spawn(cc.egui_ctx.clone());
        if launch.auto_mock {
            worker.send(WorkerCmd::ConnectMock);
            if let Some(ohms) = launch.mock_ohm {
                worker.send(WorkerCmd::SetMockOhm(ohms));
            }
        }
        let show_chip_dialog = launch.open_dialog.as_deref() == Some("package");

        Self {
            worker,
            connected_label: None,
            is_mock: false,
            latest_measurement: None,
            status_banner: String::new(),
            is_error_banner: false,
            app_config,
            chip_draft,
            pin_count_error: None,
            session,
            session_path,
            fsm,
            cal_collector: None,
            cal_progress: None,
            cal_status_text: String::new(),
            manual_cal_input,
            compare_report: None,
            good_ref_path: None,
            ohm_tol_pct: 20.0,
            volt_tol_pct: 10.0,
            show_chip_dialog,
            show_cal_dialog: false,
            show_settings_dialog: false,
            show_rename_dialog: false,
            rename_focus_pending: false,
            rename_name: String::new(),
            rename_designator: String::new(),
            mock_ohm_val: launch.mock_ohm.unwrap_or(1200.32),
            mock_volt_val: 3.302,
            screenshot_bmp: launch.screenshot_bmp,
            screenshot_frames: 0,
            screenshot_requested: false,
            expect_mock_reading: launch.auto_mock,
        }
    }

    #[inline]
    fn lang(&self) -> Language {
        self.app_config.language
    }

    fn set_language(&mut self, ctx: &egui::Context, lang: Language) {
        if self.app_config.language == lang {
            return;
        }
        let prev_default = tr(self.app_config.language, "未命名芯片", "Unnamed IC");
        let next_default = tr(lang, "未命名芯片", "Unnamed IC");
        if self.session.chip.name == prev_default {
            self.session.chip.name = next_default.to_string();
        }
        if self.chip_draft.name == prev_default {
            self.chip_draft.name = next_default.to_string();
        }
        self.app_config.language = lang;
        self.fsm.language = lang;
        self.save_config_quiet();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(
            crate::window_title_for_lang(lang).to_string(),
        ));
    }

    fn any_dialog_open(&self) -> bool {
        self.show_chip_dialog
            || self.show_cal_dialog
            || self.show_settings_dialog
            || self.show_rename_dialog
    }

    fn save_config_quiet(&self) {
        let _ = save_app_config(&self.app_config);
    }

    fn auto_save_session_if_needed(&mut self) {
        let path = self
            .session_path
            .clone()
            .unwrap_or_else(|| default_session_path(&self.app_config.records_dir, &self.session));
        if save_session_json(&path, &self.session).is_ok() {
            self.session_path = Some(path);
        }
    }

    fn apply_chip_draft(&mut self, reset_data: bool) -> bool {
        let lang = self.lang();
        if let Err(err) = self
            .chip_draft
            .package
            .validate_pin_count_lang(self.chip_draft.pin_count, lang)
        {
            self.pin_count_error = Some(err);
            return false;
        }
        self.pin_count_error = None;
        self.chip_draft.start_pin = self
            .chip_draft
            .start_pin
            .clamp(1, self.chip_draft.pin_count.max(1));

        if reset_data {
            self.session = ChipSession::new(
                self.chip_draft.clone(),
                self.app_config.calibration.clone(),
            );
            self.session_path = None;
        } else {
            self.session.sync_with_chip_config(self.chip_draft.clone());
        }
        self.fsm.update_chip_order(&self.session.chip);
        if reset_data {
            self.fsm.reset_to_start();
            self.fsm.pause();
        }
        self.recompute_compare();
        true
    }

    fn recompute_compare(&mut self) {
        if let Some(ref good_path) = self.good_ref_path {
            if let Ok(good) = load_session_json(good_path) {
                self.compare_report = Some(compare_sessions(
                    &good,
                    &self.session,
                    self.ohm_tol_pct,
                    self.volt_tol_pct,
                ));
            }
        }
    }

    fn open_record_dialog(&mut self) {
        let lang = self.lang();
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(tr(lang, "芯片记录 JSON", "IC Record JSON"), &["json"])
            .pick_file()
        {
            match load_session_json(&path) {
                Ok(loaded) => {
                    self.chip_draft = loaded.chip.clone();
                    self.session = loaded;
                    self.session_path = Some(path);
                    self.fsm.update_chip_order(&self.session.chip);
                    self.fsm.reset_to_start();
                    self.fsm.pause();
                    self.recompute_compare();
                    self.status_banner = tr(
                        lang,
                        "已加载历史芯片记录（可直接追加电压或点击引脚重测）",
                        "Loaded saved record (ready to append voltage or click any pin to re-probe)",
                    )
                    .into();
                    self.is_error_banner = false;
                }
                Err(e) => {
                    self.status_banner = format!(
                        "{}: {}",
                        tr(lang, "读取失败", "Load failed"),
                        e.message(lang)
                    );
                    self.is_error_banner = true;
                }
            }
        }
    }

    fn save_record_dialog(&mut self) {
        let lang = self.lang();
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(tr(lang, "芯片记录 JSON", "IC Record JSON"), &["json"])
            .set_file_name(format!(
                "{}_{}.json",
                self.session.chip.name, self.session.chip.designator
            ))
            .save_file()
        {
            match save_session_json(&path, &self.session) {
                Ok(()) => {
                    self.session_path = Some(path);
                    self.status_banner = tr(lang, "已保存 JSON 记录", "Saved JSON record").into();
                    self.is_error_banner = false;
                }
                Err(e) => {
                    self.status_banner = format!(
                        "{}: {}",
                        tr(lang, "保存失败", "Save failed"),
                        e.message(lang)
                    );
                    self.is_error_banner = true;
                }
            }
        }
    }

    fn export_csv_dialog(&mut self) {
        let lang = self.lang();
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Excel CSV", &["csv"])
            .set_file_name(format!(
                "{}_{}.csv",
                self.session.chip.name, self.session.chip.designator
            ))
            .save_file()
        {
            if let Err(e) = export_session_csv_lang(&path, &self.session, lang) {
                self.status_banner = format!(
                    "{}: {}",
                    tr(lang, "导出 CSV 失败", "CSV export failed"),
                    e.message(lang)
                );
                self.is_error_banner = true;
            } else {
                self.status_banner = tr(
                    lang,
                    "已导出 CSV（带 UTF-8 BOM）",
                    "Exported CSV (UTF-8 BOM)",
                )
                .into();
                self.is_error_banner = false;
            }
        }
    }

    fn export_markdown_dialog(&mut self) {
        let lang = self.lang();
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Markdown", &["md"])
            .set_file_name(format!(
                "{}_{}.md",
                self.session.chip.name, self.session.chip.designator
            ))
            .save_file()
        {
            if let Err(e) = export_session_markdown_lang(&path, &self.session, lang) {
                self.status_banner = format!(
                    "{}: {}",
                    tr(lang, "导出 Markdown 失败", "Markdown export failed"),
                    e.message(lang)
                );
                self.is_error_banner = true;
            } else {
                self.status_banner = tr(
                    lang,
                    "已导出 Markdown 报告",
                    "Exported Markdown report",
                )
                .into();
                self.is_error_banner = false;
            }
        }
    }

    fn load_compare_dialog(&mut self) {
        let lang = self.lang();
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                tr(lang, "参考好板 JSON", "Reference Board JSON"),
                &["json"],
            )
            .pick_file()
        {
            self.good_ref_path = Some(path);
            self.recompute_compare();
            self.status_banner = tr(
                lang,
                "已载入好板参考对比",
                "Loaded reference board comparison",
            )
            .into();
            self.is_error_banner = false;
        }
    }

    fn process_worker_events(&mut self) {
        let lang = self.lang();
        for ev in self.worker.drain_events() {
            match ev {
                WorkerEvent::Connected { is_mock, label } => {
                    self.connected_label = Some(label.clone());
                    self.is_mock = is_mock;
                    self.is_error_banner = false;
                    self.status_banner = format!("{}{label}", tr(lang, "已连接：", "Connected: "));
                }
                WorkerEvent::Disconnected => {
                    self.connected_label = None;
                    self.is_mock = false;
                    self.latest_measurement = None;
                    self.fsm.pause();
                    self.cal_collector = None;
                    self.cal_progress = None;
                    self.status_banner = tr(lang, "已断开万用表连接", "Meter disconnected").into();
                    self.is_error_banner = false;
                }
                WorkerEvent::CommandSent => {
                    self.status_banner = tr(lang, "已向万用表发送按键命令", "Command sent to meter").into();
                    self.is_error_banner = false;
                }
                WorkerEvent::CommandFailed(err) => {
                    self.status_banner = format!(
                        "{}: {}",
                        tr(lang, "发送命令失败", "Command failed"),
                        err.message(lang)
                    );
                    self.is_error_banner = true;
                }
                WorkerEvent::Reconnecting(err) => {
                    self.status_banner = match lang {
                        Language::ZhCn => format!("通信中断({})，正在尝试自动重连...", err.message(lang)),
                        Language::EnUs => format!("Link interrupted ({}), reconnecting...", err.message(lang)),
                    };
                    self.is_error_banner = false;
                }
                WorkerEvent::ReconnectFailed(err) => {
                    self.status_banner = format!(
                        "{}: {}",
                        tr(lang, "自动重连失败", "Auto-reconnect failed"),
                        err.message(lang)
                    );
                    self.is_error_banner = true;
                }
                WorkerEvent::ConnectFailed(err) => {
                    self.status_banner = err.message(lang);
                    self.is_error_banner = true;
                }
                WorkerEvent::Measurement(m) => {
                    self.handle_measurement(m);
                }
            }
        }
    }

    fn handle_measurement(&mut self, m: Measurement) {
        let lang = self.lang();
        if self.is_error_banner {
            self.is_error_banner = false;
            self.status_banner.clear();
        }
        if let Some(collector) = &mut self.cal_collector {
            let step = collector.feed(&m);
            self.cal_status_text = step.status_text(lang);
            match step {
                CalibrationStep::WrongMode { .. } | CalibrationStep::WaitingForShort { .. } => {
                    self.cal_progress = None;
                }
                CalibrationStep::Collecting {
                    count,
                    required,
                    ..
                } => {
                    self.cal_progress = Some((count, required));
                }
                CalibrationStep::Completed { calibration, .. } => {
                    self.app_config.calibration = calibration;
                    self.session.calibration_snapshot = self.app_config.calibration.clone();
                    self.manual_cal_input =
                        format!("{:.3}", self.app_config.calibration.lead_resistance_ohms);
                    self.save_config_quiet();
                    self.cal_collector = None;
                    self.cal_progress = Some((1, 1));
                    self.trigger_sound(BeepKind::Captured);
                }
            }
        }

        let events = self
            .fsm
            .feed(&m, &self.app_config.calibration, &mut self.session);
        self.handle_probe_events(events);

        self.latest_measurement = Some(m);
    }

    fn trigger_sound(&self, kind: BeepKind) {
        if self.fsm.config.computer_sound_enabled() {
            play_beep(true, kind);
        }
        if self.fsm.config.meter_sound_enabled() {
            let (count, gap_ms) = match kind {
                BeepKind::Captured | BeepKind::NextPin => (1, 0),
                BeepKind::CapturedUnstable => (2, 110),
                BeepKind::Finished => (3, 110),
                BeepKind::Error => (2, 180),
            };
            self.worker.send(WorkerCmd::MeterBeep { count, gap_ms });
        }
    }

    fn handle_probe_events(&mut self, events: Vec<ProbeEvent>) {
        let lang = self.lang();
        for ev in events {
            match ev {
                ProbeEvent::ModeMismatch { actual_mode, .. } => {
                    self.trigger_sound(BeepKind::Error);
                    self.status_banner = match lang {
                        Language::ZhCn => {
                            format!("档位不匹配：万用表当前为 [{actual_mode}]，请切换至电阻或电压档")
                        }
                        Language::EnUs => {
                            format!("Mode mismatch: meter is in [{actual_mode}], switch to Resistance or Voltage")
                        }
                    };
                    self.is_error_banner = true;
                }
                ProbeEvent::PinCaptured {
                    pin,
                    kind,
                    summary,
                    unstable,
                } => {
                    let beep_kind = if unstable {
                        BeepKind::CapturedUnstable
                    } else {
                        BeepKind::Captured
                    };
                    self.trigger_sound(beep_kind);
                    self.auto_save_session_if_needed();
                    self.recompute_compare();
                    self.status_banner = match (lang, unstable) {
                        (Language::ZhCn, true) => {
                            format!("第 {pin} 脚{}已兜底锁定: {summary}（请抬笔）", kind.label(lang))
                        }
                        (Language::ZhCn, false) => {
                            format!("第 {pin} 脚{}已记录: {summary}（请抬笔）", kind.label(lang))
                        }
                        (Language::EnUs, true) => {
                            format!("Pin {pin} {} auto-locked: {summary} (lift probe)", kind.label(lang))
                        }
                        (Language::EnUs, false) => {
                            format!("Pin {pin} {} recorded: {summary} (lift probe)", kind.label(lang))
                        }
                    };
                    self.is_error_banner = false;
                }
                ProbeEvent::AdvancedToPin { from_pin, to_pin } => {
                    self.status_banner = match lang {
                        Language::ZhCn => {
                            format!("第 {from_pin} 脚已抬笔，自动切至第 {to_pin} 脚")
                        }
                        Language::EnUs => {
                            format!("Pin {from_pin} lifted, advancing to Pin {to_pin}")
                        }
                    };
                    self.is_error_banner = false;
                }
                ProbeEvent::SessionFinished { last_pin } => {
                    self.trigger_sound(BeepKind::Finished);
                    self.auto_save_session_if_needed();
                    self.recompute_compare();
                    self.status_banner = match lang {
                        Language::ZhCn => format!("第 {last_pin} 脚完成，本轮全部引脚测量完毕！"),
                        Language::EnUs => {
                            format!("Pin {last_pin} done — all pins completed for this pass!")
                        }
                    };
                    self.is_error_banner = false;
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.any_dialog_open() || ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) {
                let latest = self.latest_measurement.clone();
                let evs = self.fsm.manual_capture_current(
                    latest.as_ref(),
                    &self.app_config.calibration,
                    &mut self.session,
                );
                self.handle_probe_events(evs);
            } else if i.key_pressed(egui::Key::ArrowLeft) {
                self.fsm.step_prev();
            } else if i.key_pressed(egui::Key::ArrowRight) {
                self.fsm.step_next();
            } else if i.key_pressed(egui::Key::Backspace) {
                if let Some(pin) = self.fsm.current_pin() {
                    if let Some(rec) = self.session.pin_mut(pin) {
                        match self.fsm.target_pass {
                            TargetPass::ResistanceOnly => rec.resistance = None,
                            TargetPass::VoltageOnly => rec.voltage = None,
                            TargetPass::Auto => {
                                if rec.voltage.is_some() {
                                    rec.voltage = None;
                                } else {
                                    rec.resistance = None;
                                }
                            }
                        }
                        self.session.touch();
                        self.recompute_compare();
                    }
                }
            }
        });
    }

    /// 顶部单行精简工具栏
    fn draw_top_bar(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let lang = self.lang();
        ui.horizontal(|ui| {
            // 1. 设备连接胶囊
            if let Some(label) = &self.connected_label {
                let (dot_col, text) = if self.is_mock {
                    (
                        Color32::from_rgb(245, 190, 65),
                        format!("● {}: {label}", tr(lang, "模拟", "Mock")),
                    )
                } else {
                    (Color32::from_rgb(90, 220, 130), format!("● {label}"))
                };
                ui.label(RichText::new(text).color(dot_col).strong());
                if ui.button(tr(lang, "断开", "Disconnect")).clicked() {
                    self.worker.send(WorkerCmd::Disconnect);
                }
            } else {
                let connect_btn = egui::Button::new(
                    RichText::new(tr(lang, "连接 UT61E+", "Connect UT61E+"))
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(Color32::from_rgb(36, 98, 178));
                if ui.add(connect_btn).clicked() {
                    self.worker.send(WorkerCmd::ConnectUsb);
                }
                if ui.button(tr(lang, "模拟模式", "Mock Mode")).clicked() {
                    self.worker.send(WorkerCmd::ConnectMock);
                }
            }

            ui.separator();

            // 2. 当前芯片与封装胶囊（点击弹出配置窗口）
            let chip_label = match lang {
                Language::ZhCn => format!(
                    "芯片: {} ({}) · {} {}脚  [配置封装]",
                    self.session.chip.name,
                    self.session.chip.designator,
                    self.session.chip.package.short_label(lang),
                    self.session.chip.pin_count
                ),
                Language::EnUs => format!(
                    "IC: {} ({}) · {} {}P  [Package]",
                    self.session.chip.name,
                    self.session.chip.designator,
                    self.session.chip.package.short_label(lang),
                    self.session.chip.pin_count
                ),
            };
            if ui
                .button(RichText::new(chip_label).color(Color32::from_rgb(235, 240, 250)))
                .clicked()
            {
                self.chip_draft = self.session.chip.clone();
                self.pin_count_error = None;
                self.show_chip_dialog = true;
            }

            // 右侧工具按钮
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr(lang, "EN", "中文"))
                    .on_hover_text(tr(lang, "Switch to English", "切换为简体中文"))
                    .clicked()
                {
                    let next = lang.toggle();
                    self.set_language(ctx, next);
                }

                if ui.button(tr(lang, "⚙ 设置", "⚙ Settings")).clicked() {
                    self.show_settings_dialog = true;
                }

                let active_sound = if !self.fsm.config.beep_enabled {
                    SoundOutput::Off
                } else {
                    self.fsm.config.sound_output
                };
                let sound_menu_lbl = match active_sound {
                    SoundOutput::Off => {
                        RichText::new(tr(lang, "声音: 关闭 ▼", "Sound: Off ▼")).color(Color32::GRAY)
                    }
                    _ => RichText::new(format!(
                        "{}: {} ▼",
                        tr(lang, "声音", "Sound"),
                        active_sound.short_label(lang)
                    ))
                    .color(Color32::from_rgb(115, 225, 160)),
                };
                egui::menu::menu_button(ui, sound_menu_lbl, |ui| {
                    for &opt in SoundOutput::ALL {
                        let selected = active_sound == opt;
                        if ui.selectable_label(selected, opt.label(lang)).clicked() {
                            self.fsm.config.beep_enabled = opt != SoundOutput::Off;
                            self.fsm.config.sound_output = opt;
                            self.app_config.fsm_config = self.fsm.config.clone();
                            self.save_config_quiet();
                            self.trigger_sound(BeepKind::Captured);
                            ui.close_menu();
                        }
                    }
                });

                egui::menu::menu_button(ui, tr(lang, "文件 ▼", "File ▼"), |ui| {
                    if ui.button(tr(lang, "新建空白芯片记录", "New Blank IC Record")).clicked() {
                        self.chip_draft = self.session.chip.clone();
                        self.apply_chip_draft(true);
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "打开记录 (JSON)...", "Open Record (JSON)...")).clicked() {
                        self.open_record_dialog();
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "保存记录 (JSON)...", "Save Record (JSON)...")).clicked() {
                        self.save_record_dialog();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(tr(lang, "导出 Excel CSV...", "Export Excel CSV...")).clicked() {
                        self.export_csv_dialog();
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "导出 Markdown 报告...", "Export Markdown Report...")).clicked() {
                        self.export_markdown_dialog();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(tr(lang, "加载好板参考对比...", "Load Reference Board...")).clicked() {
                        self.load_compare_dialog();
                        ui.close_menu();
                    }
                    if self.compare_report.is_some()
                        && ui.button(tr(lang, "清除好板对比", "Clear Comparison")).clicked()
                    {
                        self.good_ref_path = None;
                        self.compare_report = None;
                        ui.close_menu();
                    }
                });

                // 表笔校零胶囊按钮
                let cal_text = if self.app_config.calibration.enabled
                    && self.app_config.calibration.lead_resistance_ohms > 0.0
                {
                    RichText::new(format!(
                        "{}: -{:.3} Ω",
                        tr(lang, "表笔校零", "Lead Zero"),
                        self.app_config.calibration.lead_resistance_ohms
                    ))
                    .color(Color32::from_rgb(125, 220, 255))
                } else if !self.app_config.calibration.enabled {
                    RichText::new(tr(lang, "表笔扣减: 已停用", "Lead Comp: Off")).color(Color32::GRAY)
                } else {
                    RichText::new(tr(lang, "表笔校零 (0.000 Ω)", "Lead Zero (0.000 Ω)"))
                        .color(Color32::from_rgb(220, 225, 235))
                };
                if ui.button(cal_text).clicked() {
                    self.show_cal_dialog = true;
                }
            });
        });
    }

    /// 中央核心主控卡片：左侧读数 + 中间目标脚/进度 + 右侧操作按钮
    fn draw_meter_control_bar(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        egui::Frame::none()
            .fill(Color32::from_rgb(25, 30, 40))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(48, 56, 74)))
            .rounding(Rounding::same(8.0))
            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
            .show(ui, |ui| {
                ui.columns(3, |cols| {
                    // --- 列 1：实时读数仪表 ---
                    cols[0].vertical(|ui| {
                        if let Some(m) = &self.latest_measurement {
                            let mode_txt = m.mode_label(lang);
                            let range_lbl = tr(lang, "量程", "Range");
                            let (big_val, sub_val) = if m.is_overload() {
                                (
                                    tr(lang, "OL (开路)", "OL (Open)").to_string(),
                                    format!("{mode_txt} · {range_lbl} {}", m.range_label),
                                )
                            } else if let Some(raw_ohms) = m.resistance_ohms() {
                                let cal_ohms = self.app_config.calibration.apply_to_ohms(raw_ohms);
                                let sub = if self.app_config.calibration.enabled
                                    && self.app_config.calibration.lead_resistance_ohms > 0.0
                                {
                                    match lang {
                                        Language::ZhCn => format!(
                                            "{mode_txt} · {} · 原 {} (扣{:.2}Ω)",
                                            m.range_label,
                                            format_ohms(raw_ohms),
                                            self.app_config.calibration.lead_resistance_ohms
                                        ),
                                        Language::EnUs => format!(
                                            "{mode_txt} · {} · Raw {} (-{:.2}Ω)",
                                            m.range_label,
                                            format_ohms(raw_ohms),
                                            self.app_config.calibration.lead_resistance_ohms
                                        ),
                                    }
                                } else {
                                    format!("{mode_txt} · {range_lbl} {}", m.range_label)
                                };
                                (format_ohms(cal_ohms), sub)
                            } else if let Some(v) = m.voltage_volts() {
                                (
                                    format_volts(v),
                                    format!("{mode_txt} · {range_lbl} {}", m.range_label),
                                )
                            } else {
                                let txt = match &m.value {
                                    MeasuredValue::Normal(v) => format!("{v} {}", m.unit),
                                    MeasuredValue::Blank => "----".into(),
                                    MeasuredValue::NcvLevel(l) => format!("NCV {l}"),
                                    MeasuredValue::Overload => "OL".into(),
                                };
                                (txt, format!("{mode_txt} · {range_lbl} {}", m.range_label))
                            };

                            ui.label(
                                RichText::new(big_val)
                                    .size(28.0)
                                    .monospace()
                                    .strong()
                                    .color(Color32::from_rgb(95, 228, 160)),
                            );
                            ui.label(RichText::new(sub_val).small().color(Color32::from_rgb(172, 182, 200)));
                            ui.horizontal(|ui| {
                                if m.flags.auto_range {
                                    ui.label(RichText::new("AUTO").small().color(Color32::LIGHT_BLUE));
                                } else {
                                    ui.label(
                                        RichText::new(tr(lang, "手动量程", "MANUAL"))
                                            .small()
                                            .color(Color32::YELLOW),
                                    );
                                }
                                if m.flags.hold {
                                    ui.label(RichText::new("HOLD").small().color(Color32::from_rgb(255, 175, 70)));
                                }
                                if m.flags.rel {
                                    ui.label(
                                        RichText::new(tr(lang, "⚠ REL已开", "⚠ REL ON"))
                                            .small()
                                            .color(Color32::from_rgb(255, 110, 110)),
                                    );
                                }
                                if m.flags.low_battery {
                                    ui.label(
                                        RichText::new(tr(lang, "低电量", "LOW BAT"))
                                            .small()
                                            .color(Color32::RED),
                                    );
                                }
                            });
                        } else {
                            ui.label(
                                RichText::new("---.---")
                                    .size(28.0)
                                    .monospace()
                                    .color(Color32::from_rgb(100, 110, 128)),
                            );
                            ui.label(
                                RichText::new(tr(lang, "等待连接万用表...", "Waiting for meter..."))
                                    .small()
                                    .color(Color32::GRAY),
                            );
                        }
                    });

                    // --- 列 2：当前目标脚 & 识别进度 ---
                    cols[1].vertical(|ui| {
                        let pin_txt = self
                            .fsm
                            .current_pin()
                            .map(|p| match lang {
                                Language::ZhCn => format!("第 {p} 脚"),
                                Language::EnUs => format!("Pin {p}"),
                            })
                            .unwrap_or_else(|| tr(lang, "全部完成", "Done").into());
                        let (phase_col, prog) = match self.fsm.phase() {
                            FsmPhase::Idle => (Color32::from_rgb(160, 170, 188), 0.0_f32),
                            FsmPhase::WaitingForContact => (Color32::from_rgb(120, 198, 255), 0.0_f32),
                            FsmPhase::Settling {
                                count,
                                required,
                                trend,
                                timeout_progress,
                                ..
                            } => {
                                let p = if !matches!(trend, SettlingTrend::None) {
                                    timeout_progress.unwrap_or(0.0)
                                } else {
                                    (*count as f32 / (*required).max(1) as f32).clamp(0.0, 1.0)
                                };
                                (Color32::from_rgb(245, 195, 70), p)
                            }
                            FsmPhase::WaitingForLift {
                                lift_count,
                                lift_required,
                                ..
                            } => (
                                Color32::from_rgb(95, 225, 140),
                                (*lift_count as f32 / (*lift_required).max(1) as f32).clamp(0.0, 1.0),
                            ),
                            FsmPhase::Finished => (Color32::from_rgb(110, 240, 170), 1.0_f32),
                        };

                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(lang, "当前目标", "Target")).small().color(Color32::GRAY));
                            ui.label(
                                RichText::new(pin_txt)
                                    .size(22.0)
                                    .strong()
                                    .color(Color32::from_rgb(255, 210, 110)),
                            );
                        });
                        ui.label(RichText::new(self.fsm.phase().status_text(lang)).color(phase_col));
                        ui.add(
                            egui::ProgressBar::new(prog)
                                .desired_height(6.0)
                                .fill(phase_col),
                        );
                    });

                    // --- 列 3：核心点测操作区 ---
                    cols[2].vertical(|ui| {
                        ui.horizontal(|ui| {
                            if self.fsm.is_running() {
                                let pause_btn = egui::Button::new(
                                    RichText::new(tr(lang, "⏸ 暂停点测", "⏸ Pause"))
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(185, 115, 34))
                                .min_size(Vec2::new(124.0, 30.0));
                                if ui.add(pause_btn).clicked() {
                                    self.fsm.pause();
                                }
                            } else {
                                let connected = self.connected_label.is_some();
                                let (btn_fill, txt_col) = if connected {
                                    (Color32::from_rgb(38, 134, 82), Color32::WHITE)
                                } else {
                                    (Color32::from_rgb(44, 52, 66), Color32::from_rgb(155, 165, 182))
                                };
                                let start_btn = egui::Button::new(
                                    RichText::new(tr(lang, "▶ 开始自动点测", "▶ Start Auto Probe"))
                                        .strong()
                                        .color(txt_col),
                                )
                                .fill(btn_fill)
                                .min_size(Vec2::new(124.0, 30.0));
                                if ui.add_enabled(connected, start_btn).clicked() {
                                    self.fsm.start();
                                }
                            }

                            if ui
                                .button(tr(lang, "↺ 重置", "↺ Reset"))
                                .on_hover_text(tr(lang, "回到起始脚重新开始", "Reset to start pin"))
                                .clicked()
                            {
                                self.fsm.reset_to_start();
                            }
                        });

                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            for pass in [
                                TargetPass::Auto,
                                TargetPass::ResistanceOnly,
                                TargetPass::VoltageOnly,
                            ] {
                                ui.selectable_value(&mut self.fsm.target_pass, pass, pass.short_label(lang));
                            }
                            ui.separator();
                            if ui
                                .button("◀")
                                .on_hover_text(tr(lang, "上一脚 (←)", "Previous Pin (←)"))
                                .clicked()
                            {
                                self.fsm.step_prev();
                            }
                            if ui
                                .button("▶")
                                .on_hover_text(tr(lang, "下一脚 (→)", "Next Pin (→)"))
                                .clicked()
                            {
                                self.fsm.step_next();
                            }
                            if ui
                                .button(tr(lang, "记此脚", "Capture"))
                                .on_hover_text(tr(
                                    lang,
                                    "强制记录当前读数并切下一脚 (空格键)",
                                    "Force capture current reading & advance (Space)",
                                ))
                                .clicked()
                            {
                                let latest = self.latest_measurement.clone();
                                let evs = self.fsm.manual_capture_current(
                                    latest.as_ref(),
                                    &self.app_config.calibration,
                                    &mut self.session,
                                );
                                self.handle_probe_events(evs);
                            }
                        });
                    });
                });
            });
    }

    /// 模拟模式下才显示的底部紧凑交互条
    fn draw_mock_strip(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        egui::Frame::none()
            .fill(Color32::from_rgb(28, 32, 42))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(70, 62, 42)))
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(tr(lang, "模拟交互:", "Mock Controls:"))
                            .strong()
                            .color(Color32::from_rgb(245, 190, 65)),
                    );
                    if ui.button(tr(lang, "短接表笔 0.32Ω", "Short Probes 0.32Ω")).clicked() {
                        self.worker.send(WorkerCmd::SetMockOhm(0.32));
                    }
                    ui.separator();
                    ui.add(
                        egui::DragValue::new(&mut self.mock_ohm_val)
                            .speed(10.0)
                            .range(0.0..=10_000_000.0)
                            .suffix(" Ω"),
                    );
                    if ui.button(tr(lang, "点触电阻", "Touch Ω")).clicked() {
                        self.worker.send(WorkerCmd::SetMockOhm(self.mock_ohm_val));
                    }
                    if ui.button(tr(lang, "抬笔(OL)", "Lift (OL)")).clicked() {
                        self.worker.send(WorkerCmd::SetMockOhmOverload);
                    }
                    ui.separator();
                    ui.add(
                        egui::DragValue::new(&mut self.mock_volt_val)
                            .speed(0.1)
                            .range(-20.0..=30.0)
                            .suffix(" V"),
                    );
                    if ui.button(tr(lang, "点触电压", "Touch V")).clicked() {
                        self.worker.send(WorkerCmd::SetMockVolt(self.mock_volt_val));
                    }
                    if ui.button(tr(lang, "抬笔(0V)", "Lift (0V)")).clicked() {
                        self.worker.send(WorkerCmd::SetMockVolt(0.0));
                    }
                });
            });
    }

    /// 精简后的右侧引脚记录明细表
    fn draw_right_panel(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let total = self.session.chip.pin_count.max(1) as f32;
        let r_cnt = self.session.measured_resistance_count();
        let v_cnt = self.session.measured_voltage_count();

        ui.horizontal(|ui| {
            ui.heading(tr(lang, "引脚记录明细", "Pin Records"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(rep) = &self.compare_report {
                    let col = if rep.abnormal_count > 0 {
                        Color32::from_rgb(255, 115, 115)
                    } else {
                        Color32::from_rgb(100, 225, 140)
                    };
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            tr(lang, "对比异常", "Mismatches"),
                            rep.abnormal_count
                        ))
                        .strong()
                        .color(col),
                    );
                }
            });
        });

        ui.horizontal(|ui| {
            ui.label(format!("{} {r_cnt}/{}", tr(lang, "阻值", "Ω"), self.session.chip.pin_count));
            ui.add(
                egui::ProgressBar::new(r_cnt as f32 / total)
                    .desired_width(82.0)
                    .desired_height(6.0),
            );
            ui.label(format!("{} {v_cnt}/{}", tr(lang, "电压", "V"), self.session.chip.pin_count));
            ui.add(
                egui::ProgressBar::new(v_cnt as f32 / total)
                    .desired_width(82.0)
                    .desired_height(6.0),
            );
        });

        ui.separator();

        let current_pin = self.fsm.current_pin();
        let mut jump_target = None;

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("pin_table_grid")
                .striped(true)
                .spacing(Vec2::new(8.0, 5.0))
                .min_col_width(32.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(tr(lang, "脚", "Pin")).strong());
                    ui.label(RichText::new(tr(lang, "名称", "Name")).strong());
                    ui.label(RichText::new(tr(lang, "对地阻值", "Resistance")).strong());
                    ui.label(RichText::new(tr(lang, "上电电压", "Voltage")).strong());
                    ui.label(
                        RichText::new(if self.compare_report.is_some() {
                            tr(lang, "对比状态", "Diff")
                        } else {
                            tr(lang, "备注", "Notes")
                        })
                        .strong(),
                    );
                    ui.end_row();

                    for idx in 0..self.session.pins.len() {
                        let pin = self.session.pins[idx].pin;
                        let is_cur = current_pin == Some(pin);
                        let pin_txt = if is_cur {
                            RichText::new(format!("▶ {pin}"))
                                .strong()
                                .color(Color32::from_rgb(255, 200, 90))
                        } else {
                            RichText::new(format!("{pin}"))
                        };
                        if ui.selectable_label(is_cur, pin_txt).clicked() {
                            jump_target = Some(pin);
                        }

                        ui.add(
                            egui::TextEdit::singleline(&mut self.session.pins[idx].label)
                                .desired_width(58.0),
                        );

                        let r_txt = self.session.pins[idx]
                            .resistance
                            .as_ref()
                            .map(|r| r.display_text_lang(lang))
                            .unwrap_or_else(|| "-".into());
                        ui.label(RichText::new(r_txt).monospace());

                        let v_txt = self.session.pins[idx]
                            .voltage
                            .as_ref()
                            .map(|v| v.display_text())
                            .unwrap_or_else(|| "-".into());
                        ui.label(RichText::new(v_txt).monospace());

                        if let Some(rep) = &self.compare_report {
                            if let Some(row) = rep.rows.iter().find(|r| r.pin == pin) {
                                let c = if row.status.is_abnormal() {
                                    Color32::from_rgb(255, 115, 115)
                                } else {
                                    Color32::from_rgb(130, 210, 150)
                                };
                                ui.label(RichText::new(row.status.label(lang)).small().color(c));
                            }
                        } else {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.session.pins[idx].note)
                                    .desired_width(92.0),
                            );
                        }
                        ui.end_row();
                    }
                });
        });

        if let Some(pin) = jump_target {
            self.fsm.jump_to_pin(pin);
        }
    }

    /// 弹窗 A：芯片与封装配置（含 4 种封装矢量示例图 + 表单 + 实时预览）
    fn draw_chip_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_chip_dialog {
            return;
        }
        let lang = self.lang();
        let mut open = self.show_chip_dialog;
        let mut close_now = false;

        egui::Window::new(tr(lang, "芯片信息与封装设置", "IC Info & Package Setup"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "选择芯片封装（点击示例图切换）：",
                        "Select IC package (click diagram):",
                    ))
                    .strong(),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for &pkg in PackageType::ALL {
                        let selected = self.chip_draft.package == pkg;
                        if draw_package_thumbnail(ui, pkg, selected, lang).clicked() {
                            self.chip_draft.package = pkg;
                            self.chip_draft.pin_count = pkg.default_pin_count();
                            self.chip_draft.start_pin = 1;
                            self.pin_count_error = None;
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    // 左侧对齐表单
                    ui.vertical(|ui| {
                        egui::Grid::new("chip_form_grid")
                            .num_columns(2)
                            .spacing(Vec2::new(10.0, 8.0))
                            .show(ui, |ui| {
                                ui.label(tr(lang, "芯片型号:", "IC Model:"));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.chip_draft.name)
                                        .desired_width(210.0),
                                );
                                ui.end_row();

                                ui.label(tr(lang, "电路位号:", "Designator:"));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.chip_draft.designator)
                                        .desired_width(100.0),
                                );
                                ui.end_row();

                                ui.label(tr(lang, "备注说明:", "Notes:"));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.chip_draft.notes)
                                        .desired_width(210.0),
                                );
                                ui.end_row();

                                ui.label(tr(lang, "引脚总数:", "Pin Count:"));
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add(egui::DragValue::new(&mut self.chip_draft.pin_count).range(1..=256))
                                        .changed()
                                    {
                                        self.pin_count_error = None;
                                    }
                                    for &preset in self.chip_draft.package.preset_pin_counts() {
                                        if ui.small_button(format!("{preset}")).clicked() {
                                            self.chip_draft.pin_count = preset;
                                            self.pin_count_error = None;
                                        }
                                    }
                                });
                                ui.end_row();

                                ui.label(tr(lang, "起始脚号:", "Start Pin:"));
                                let max_pin = self.chip_draft.pin_count.max(1);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.chip_draft.start_pin)
                                            .range(1..=max_pin),
                                    );
                                    ui.checkbox(
                                        &mut self.chip_draft.wrap_around,
                                        tr(lang, "自动回绕全测", "Wrap Around"),
                                    );
                                });
                                ui.end_row();

                                ui.label(tr(lang, "测量方向:", "Direction:"));
                                egui::ComboBox::from_id_salt("dialog_dir_combo")
                                    .selected_text(self.chip_draft.direction.label(lang))
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.chip_draft.direction,
                                            ProbeDirection::Ascending,
                                            ProbeDirection::Ascending.label(lang),
                                        );
                                        ui.selectable_value(
                                            &mut self.chip_draft.direction,
                                            ProbeDirection::Descending,
                                            ProbeDirection::Descending.label(lang),
                                        );
                                    });
                                ui.end_row();
                            });

                        if let Some(err) = &self.pin_count_error {
                            ui.add_space(4.0);
                            ui.colored_label(Color32::from_rgb(255, 115, 115), err);
                        }
                    });

                    ui.separator();

                    // 右侧实时排列与起点预览
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(tr(
                                lang,
                                "起始脚与点测顺序预览",
                                "Start Pin & Order Preview",
                            ))
                            .strong(),
                        );
                        draw_chip_preview(ui, &self.chip_draft, lang);
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "取消", "Cancel")).clicked() {
                        close_now = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let new_btn = egui::Button::new(
                            RichText::new(tr(lang, "新建空白芯片", "New Blank IC"))
                                .color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(38, 128, 82));
                        if ui.add(new_btn).clicked() && self.apply_chip_draft(true) {
                            close_now = true;
                        }
                        if ui
                            .button(tr(lang, "应用修改（保留数据）", "Apply (Keep Data)"))
                            .clicked()
                            && self.apply_chip_draft(false)
                        {
                            close_now = true;
                        }
                    });
                });
            });

        self.show_chip_dialog = open && !close_now;
    }

    /// 弹窗 B：表笔短接校零
    fn draw_calibration_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_cal_dialog {
            return;
        }
        let lang = self.lang();
        let mut open = self.show_cal_dialog;

        egui::Window::new(tr(
            lang,
            "表笔短接校零（全量程扣减）",
            "Probe Lead Zero Calibration",
        ))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(390.0)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.label(tr(
                lang,
                "将红黑表笔金属尖端紧碰在一起，万用表拨到电阻(Ω)档即可自动采稳扣减，后续所有电阻量程会自动减去该表笔阻值。",
                "Switch meter to Resistance (Ω) and press red & black tips firmly together. Once stabilized, lead resistance is subtracted across all Ω ranges.",
            ));
            ui.add_space(6.0);

            // 当前万用表实时阻值读数展示
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "当前读数:", "Live Reading:"));
                    if let Some(m) = &self.latest_measurement {
                        let val_str = if m.is_overload() {
                            tr(lang, "OL (开路)", "OL (Open)").into()
                        } else if let Some(ohms) = m.resistance_ohms() {
                            format!("{ohms:.3} Ω ({})", m.range_label)
                        } else {
                            format!("{}: {}", tr(lang, "非电阻档", "Non-Ω Mode"), m.mode_label(lang))
                        };
                        ui.label(
                            RichText::new(val_str)
                                .monospace()
                                .strong()
                                .color(Color32::from_rgb(110, 225, 165)),
                        );
                    } else {
                        ui.label(
                            RichText::new(tr(lang, "未连接万用表", "Not connected"))
                                .color(Color32::GRAY),
                        );
                    }
                });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let mut en = self.app_config.calibration.enabled;
                if ui
                    .checkbox(
                        &mut en,
                        tr(
                            lang,
                            "启用软件全量程自动扣减",
                            "Subtract lead offset across all Ω ranges",
                        ),
                    )
                    .changed()
                {
                    self.app_config.calibration.enabled = en;
                    self.session.calibration_snapshot.enabled = en;
                    self.save_config_quiet();
                }
            });
            ui.label(
                RichText::new(format!(
                    "{}: {:.3} Ω",
                    tr(lang, "当前已保存偏移", "Saved Lead Offset"),
                    self.app_config.calibration.lead_resistance_ohms
                ))
                .strong()
                .color(Color32::from_rgb(125, 220, 255)),
            );

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.cal_collector.is_some() {
                    if ui.button(tr(lang, "取消采稳", "Cancel")).clicked() {
                        self.cal_collector = None;
                        self.cal_progress = None;
                        self.cal_status_text = tr(lang, "已取消自动校准", "Calibration cancelled").into();
                    }
                } else {
                    let start_btn = egui::Button::new(
                        RichText::new(tr(lang, "开始自动短接采稳", "Auto Calibrate"))
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(36, 98, 178));
                    if ui
                        .add_enabled(self.connected_label.is_some(), start_btn)
                        .clicked()
                    {
                        self.cal_collector = Some(CalibrationCollector::new(5));
                        self.cal_progress = Some((0, 5));
                        self.cal_status_text = tr(
                            lang,
                            "请将红黑表笔紧碰在一起，保持稳定...",
                            "Hold red & black probe tips firmly together...",
                        )
                        .into();
                    }
                }
                if ui.button(tr(lang, "清零偏移", "Clear Zero")).clicked() {
                    self.app_config.calibration.clear();
                    self.session.calibration_snapshot.clear();
                    self.manual_cal_input = "0.000".into();
                    self.cal_progress = None;
                    self.cal_status_text = tr(lang, "已清零表笔偏移", "Lead offset cleared").into();
                    self.save_config_quiet();
                }
            });

            if let Some((cnt, req)) = self.cal_progress {
                ui.add(egui::ProgressBar::new(cnt as f32 / req.max(1) as f32).show_percentage());
            }
            if !self.cal_status_text.is_empty() {
                ui.label(RichText::new(&self.cal_status_text).small().color(Color32::LIGHT_YELLOW));
            }

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(tr(lang, "手动微调偏移 (Ω):", "Manual Offset (Ω):"));
                ui.add(egui::TextEdit::singleline(&mut self.manual_cal_input).desired_width(72.0));
                if ui.button(tr(lang, "应用", "Apply")).clicked() {
                    if let Ok(v) = self.manual_cal_input.trim().parse::<f64>() {
                        self.app_config.calibration.set_manual(v, 1);
                        self.session.calibration_snapshot = self.app_config.calibration.clone();
                        self.cal_status_text = format!("{}{v:.3} Ω", tr(lang, "已手动设为 ", "Offset set to "));
                        self.save_config_quiet();
                    }
                }
            });
        });

        self.show_cal_dialog = open;
    }

    /// 弹窗 C：设置（语言、识别参数、声音、对比容差、万用表远程按键）
    fn draw_settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_settings_dialog {
            return;
        }
        let lang = self.lang();
        let mut open = self.show_settings_dialog;

        egui::Window::new(tr(lang, "软件设置与仪表控制", "Settings & Meter Control"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(lang, "界面语言:", "Language:")).strong());
                    for &l in Language::ALL {
                        if ui.selectable_label(lang == l, l.display_name()).clicked() {
                            self.set_language(ctx, l);
                        }
                    }
                });
                ui.separator();

                let lang = self.lang();
                ui.label(RichText::new(tr(lang, "自动点测与抬笔识别", "Auto Probe & Lift Detection")).strong());
                ui.add_space(4.0);
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(lang, "发声方式:", "Sound Output:"));
                    let mut cur_out = if !self.fsm.config.beep_enabled {
                        SoundOutput::Off
                    } else {
                        self.fsm.config.sound_output
                    };
                    for &opt in SoundOutput::ALL {
                        if ui
                            .selectable_value(&mut cur_out, opt, opt.short_label(lang))
                            .on_hover_text(opt.label(lang))
                            .changed()
                        {
                            self.fsm.config.beep_enabled = opt != SoundOutput::Off;
                            self.fsm.config.sound_output = opt;
                            changed = true;
                        }
                    }
                    ui.separator();
                    if ui.small_button(tr(lang, "试听锁定", "Test Lock")).clicked() {
                        self.trigger_sound(BeepKind::Captured);
                    }
                    if ui.small_button(tr(lang, "试听波动", "Test Unstable")).clicked() {
                        self.trigger_sound(BeepKind::CapturedUnstable);
                    }
                });
                ui.label(
                    RichText::new(tr(
                        lang,
                        "说明：万用表发声通过无副作用的 GetName(0x5F) 指令触发硬件蜂鸣器，不影响当前档位与量程。",
                        "Note: Meter buzzer uses side-effect-free GetName (0x5F), preserving range and mode.",
                    ))
                    .small()
                    .color(Color32::from_rgb(150, 164, 188)),
                );
                ui.add_space(4.0);

                egui::Grid::new("fsm_settings_grid")
                    .num_columns(2)
                    .spacing(Vec2::new(12.0, 6.0))
                    .show(ui, |ui| {
                        ui.label(tr(lang, "接触采稳采样数:", "Stable samples to lock:"));
                        changed |= ui
                            .add(egui::DragValue::new(&mut self.fsm.config.stable_samples).range(2..=10))
                            .changed();
                        ui.end_row();

                        ui.label(tr(lang, "抬笔确认采样数:", "Lift samples to advance:"));
                        changed |= ui
                            .add(egui::DragValue::new(&mut self.fsm.config.lift_samples).range(1..=6))
                            .changed();
                        ui.end_row();

                        ui.label(tr(lang, "稳值相对容差 (%):", "Relative tolerance (%):"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut self.fsm.config.rel_tolerance_pct)
                                    .speed(0.2)
                                    .range(0.5..=15.0),
                            )
                            .changed();
                        ui.end_row();

                        ui.label(tr(
                            lang,
                            "充电/波动超时自动锁定(秒):",
                            "Unstable timeout lock (s):",
                        ));
                        let mut timeout_sec = self.fsm.config.unstable_timeout_ms as f64 / 1000.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut timeout_sec)
                                    .speed(0.1)
                                    .range(0.0..=10.0)
                                    .suffix(tr(lang, " s (0=关闭)", " s (0=Off)")),
                            )
                            .changed()
                        {
                            self.fsm.config.unstable_timeout_ms = (timeout_sec * 1000.0).round() as u64;
                            changed = true;
                        }
                        ui.end_row();

                        ui.label(tr(
                            lang,
                            "自动备注充电/波动范围:",
                            "Auto-note unstable trend:",
                        ));
                        changed |= ui
                            .checkbox(
                                &mut self.fsm.config.auto_annotate_unstable,
                                tr(lang, "写入引脚备注列", "Write to pin Notes column"),
                            )
                            .changed();
                        ui.end_row();

                        ui.label(tr(lang, "电压点中阈值 (V):", "Voltage contact threshold (V):"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut self.fsm.config.volt_contact_threshold)
                                    .speed(0.01)
                                    .range(0.02..=1.0),
                            )
                            .changed();
                        ui.end_row();

                        ui.label(tr(lang, "电压抬笔阈值 (V):", "Voltage lift threshold (V):"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut self.fsm.config.volt_lift_threshold)
                                    .speed(0.01)
                                    .range(0.01..=0.5),
                            )
                            .changed();
                        ui.end_row();
                    });

                ui.label(
                    RichText::new(tr(
                        lang,
                        "小贴士：测在路大电容引脚或阻值乱跳时，可用下面 RANGE 键手动锁定固定量程（如 22kΩ），速度更快更稳。",
                        "Tip: For large capacitors or drifting rails, press RANGE below to lock a fixed range (e.g. 22kΩ) for faster locking.",
                    ))
                    .small()
                    .color(Color32::from_rgb(160, 175, 200)),
                );

                if ui.small_button(tr(lang, "恢复默认识别参数", "Restore Defaults")).clicked() {
                    self.fsm.config = ProbeFsmConfig::default();
                    changed = true;
                }
                if changed {
                    self.app_config.fsm_config = self.fsm.config.clone();
                    self.save_config_quiet();
                }

                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new(tr(lang, "好板对比偏差阈值", "Comparison Tolerances")).strong());
                ui.horizontal(|ui| {
                    ui.label(tr(lang, "阻值容差(%):", "Ω Tol (%):"));
                    let mut c = ui
                        .add(egui::DragValue::new(&mut self.ohm_tol_pct).range(1.0..=100.0))
                        .changed();
                    ui.label(tr(lang, "电压容差(%):", "V Tol (%):"));
                    c |= ui
                        .add(egui::DragValue::new(&mut self.volt_tol_pct).range(1.0..=100.0))
                        .changed();
                    if c {
                        self.recompute_compare();
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new(tr(lang, "UT61E+ 远程按键", "UT61E+ Remote Keys")).strong());
                let enabled = self.connected_label.is_some();
                ui.add_enabled_ui(enabled, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("HOLD").clicked() {
                            self.worker.send(WorkerCmd::SendCommand(Command::Hold));
                        }
                        if ui.button("REL").clicked() {
                            self.worker.send(WorkerCmd::SendCommand(Command::Rel));
                        }
                        if ui.button("RANGE").clicked() {
                            self.worker.send(WorkerCmd::SendCommand(Command::Range));
                        }
                        if ui.button("AUTO").clicked() {
                            self.worker.send(WorkerCmd::SendCommand(Command::Auto));
                        }
                        if ui.button("SELECT").clicked() {
                            self.worker.send(WorkerCmd::SendCommand(Command::Select));
                        }
                        if ui.button(tr(lang, "背光", "LIGHT")).clicked() {
                            self.worker.send(WorkerCmd::SendCommand(Command::Light));
                        }
                    });
                });
            });

        self.show_settings_dialog = open;
    }

    /// 弹窗 D：点击芯片本体名称后快速修改芯片型号/位号
    fn draw_rename_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_rename_dialog {
            return;
        }
        let lang = self.lang();
        let mut open = self.show_rename_dialog;
        let mut close_now = false;
        let mut commit = false;

        egui::Window::new(tr(lang, "修改芯片名称", "Rename IC"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(320.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Grid::new("rename_chip_grid")
                    .num_columns(2)
                    .spacing(Vec2::new(10.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(tr(lang, "芯片型号:", "IC Model:"));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.rename_name).desired_width(200.0),
                        );
                        if self.rename_focus_pending {
                            resp.request_focus();
                            self.rename_focus_pending = false;
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            commit = true;
                        }
                        ui.end_row();

                        ui.label(tr(lang, "电路位号:", "Designator:"));
                        let resp_des = ui.add(
                            egui::TextEdit::singleline(&mut self.rename_designator)
                                .desired_width(100.0),
                        );
                        if resp_des.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            commit = true;
                        }
                        ui.end_row();
                    });

                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close_now = true;
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "取消", "Cancel")).clicked() {
                        close_now = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ok_btn = egui::Button::new(
                            RichText::new(tr(lang, "确定", "OK")).color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(36, 98, 178));
                        if ui.add(ok_btn).clicked() {
                            commit = true;
                        }
                    });
                });
            });

        if commit {
            let trimmed_name = self.rename_name.trim();
            if !trimmed_name.is_empty() {
                self.session.chip.name = trimmed_name.to_string();
                self.chip_draft.name = trimmed_name.to_string();
            }
            let trimmed_des = self.rename_designator.trim();
            if !trimmed_des.is_empty() {
                self.session.chip.designator = trimmed_des.to_string();
                self.chip_draft.designator = trimmed_des.to_string();
            }
            self.session.touch();
            if let Some(ref path) = self.session_path {
                let _ = save_session_json(path, &self.session);
            }
            self.recompute_compare();
            close_now = true;
        }

        self.show_rename_dialog = open && !close_now;
    }
}

impl eframe::App for Ut61eApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_worker_events();
        self.handle_shortcuts(ctx);
        let lang = self.lang();

        // 1. 顶部精简工具栏
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.add_space(5.0);
            self.draw_top_bar(ctx, ui);
            ui.add_space(5.0);
        });

        // 2. 右侧聚焦引脚数据明细表
        egui::SidePanel::right("right_panel")
            .default_width(420.0)
            .min_width(330.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                self.draw_right_panel(ui);
            });

        // 3. 中央核心工作台
        egui::CentralPanel::default().show(ctx, |ui| {
            self.draw_meter_control_bar(ui);
            ui.add_space(6.0);

            // 按需提示条：仅在报错或电压轮遇 GND 脚时显示
            if self.is_error_banner && !self.status_banner.is_empty() {
                egui::Frame::none()
                    .fill(Color32::from_rgb(95, 34, 34))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(&self.status_banner).color(Color32::WHITE));
                    });
                ui.add_space(4.0);
            } else if let Some(pin) = self.fsm.current_pin() {
                let is_volt_context = matches!(self.fsm.target_pass, TargetPass::VoltageOnly)
                    || self
                        .latest_measurement
                        .as_ref()
                        .and_then(|m| m.mode)
                        .is_some_and(|m| m.is_voltage_mode());
                if is_volt_context && self.session.pin(pin).is_some_and(|p| p.is_likely_gnd()) {
                    let gnd_hint = match lang {
                        Language::ZhCn => format!(
                            "提示：第 {pin} 脚在阻值轮测得极低（疑似 GND），电压为 0V 时请直接按 [空格] 记 0V 并切下一脚。"
                        ),
                        Language::EnUs => format!(
                            "Hint: Pin {pin} measured very low Ω (likely GND). If voltage reads 0V, press [Space] to record 0V and advance."
                        ),
                    };
                    egui::Frame::none()
                        .fill(Color32::from_rgb(28, 66, 114))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.label(RichText::new(gnd_hint).color(Color32::WHITE));
                        });
                    ui.add_space(4.0);
                }
            }

            // 如果处于模拟模式，把底部预留出来给紧凑模拟条
            let reserve_bottom = if self.is_mock { 44.0 } else { 0.0 };
            let avail_h = (ui.available_height() - reserve_bottom).max(260.0);
            ui.allocate_ui(Vec2::new(ui.available_width(), avail_h), |ui| {
                if let Some(action) = draw_chip_package(
                    ui,
                    &self.session,
                    self.fsm.current_pin(),
                    self.compare_report.as_ref(),
                    lang,
                ) {
                    match action {
                        ChipViewAction::JumpToPin(pin) => {
                            self.fsm.jump_to_pin(pin);
                        }
                        ChipViewAction::EditChipName => {
                            self.rename_name = self.session.chip.name.clone();
                            self.rename_designator = self.session.chip.designator.clone();
                            self.rename_focus_pending = true;
                            self.show_rename_dialog = true;
                        }
                    }
                }
            });

            if self.is_mock {
                ui.add_space(6.0);
                self.draw_mock_strip(ui);
            }
        });

        // 4. 按需弹出窗口
        self.draw_chip_dialog(ctx);
        self.draw_calibration_dialog(ctx);
        self.draw_settings_dialog(ctx);
        self.draw_rename_dialog(ctx);

        // 5. 自动截图钩子（仅当 UT61E_SCREENSHOT_BMP 环境变量存在时运行）
        if let Some(bmp_path) = self.screenshot_bmp.clone() {
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|ev| match ev {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = captured {
                let _ = save_color_image_bmp(&bmp_path, &img);
                self.screenshot_bmp = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.screenshot_frames += 1;
                if !self.screenshot_requested
                    && self.screenshot_frames >= 12
                    && (!self.expect_mock_reading || self.latest_measurement.is_some())
                {
                    self.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
                }
                ctx.request_repaint();
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.worker.send(WorkerCmd::Shutdown);
        self.save_config_quiet();
    }
}

fn save_color_image_bmp(path: &std::path::Path, img: &egui::ColorImage) -> std::io::Result<()> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let row_stride = (w * 3 + 3) & !3;
    let pixel_bytes = row_stride * h;
    let file_size = (54 + pixel_bytes) as u32;

    let mut out = Vec::with_capacity(file_size as usize);
    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    let pad = row_stride - w * 3;
    for y in (0..h).rev() {
        let row_start = y * w;
        for x in 0..w {
            let c = img.pixels[row_start + x];
            out.push(c.b());
            out.push(c.g());
            out.push(c.r());
        }
        for _ in 0..pad {
            out.push(0);
        }
    }
    std::fs::write(path, out)
}
