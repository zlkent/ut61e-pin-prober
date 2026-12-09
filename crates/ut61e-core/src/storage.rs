use crate::calibration::ProbeCalibration;
use crate::chip::ChipSession;
use crate::dmm::protocol::{format_ohms, format_volts};
use crate::error::Result;
use crate::i18n::{Language, tr};
use crate::probe_fsm::ProbeFsmConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub calibration: ProbeCalibration,
    pub fsm_config: ProbeFsmConfig,
    pub records_dir: PathBuf,
    #[serde(default)]
    pub language: Language,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            calibration: ProbeCalibration::default(),
            fsm_config: ProbeFsmConfig::default(),
            records_dir: PathBuf::from("records"),
            language: Language::default(),
        }
    }
}

pub fn config_file_path() -> PathBuf {
    if let Ok(p) = std::env::var("UT61E_CONFIG") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    PathBuf::from("ut61e_config.json")
}

pub fn load_app_config() -> AppConfig {
    let path = config_file_path();
    if let Ok(bytes) = fs::read(&path) {
        if let Ok(cfg) = serde_json::from_slice::<AppConfig>(&bytes) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn save_app_config(cfg: &AppConfig) -> Result<()> {
    let path = config_file_path();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(cfg)?;
    fs::write(path, json)?;
    Ok(())
}

pub fn default_session_path(records_dir: &Path, session: &ChipSession) -> PathBuf {
    let safe_name: String = session
        .chip
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let safe_des: String = session
        .chip
        .designator
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let prefix = if safe_des.is_empty() {
        safe_name
    } else {
        format!("{safe_name}_{safe_des}")
    };
    records_dir.join(format!("{prefix}_{ts}.json"))
}

pub fn save_session_json(path: &Path, session: &ChipSession) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(session)?;
    fs::write(path, json)?;
    Ok(())
}

pub fn load_session_json(path: &Path) -> Result<ChipSession> {
    let content = fs::read_to_string(path)?;
    let session = serde_json::from_str::<ChipSession>(&content)?;
    Ok(session)
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub path: String,
    pub chip_name: String,
    pub designator: String,
    pub package: String,
    pub pin_count: u32,
    pub resistance_measured: usize,
    pub voltage_measured: usize,
    pub updated_at: String,
}

pub fn list_sessions(dir: &Path) -> Result<Vec<SessionSummary>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut list = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            if let Ok(s) = load_session_json(&path) {
                list.push(SessionSummary {
                    path: path.to_string_lossy().into_owned(),
                    chip_name: s.chip.name.clone(),
                    designator: s.chip.designator.clone(),
                    package: s.chip.package.short_name().to_string(),
                    pin_count: s.chip.pin_count,
                    resistance_measured: s.measured_resistance_count(),
                    voltage_measured: s.measured_voltage_count(),
                    updated_at: s.updated_at.clone(),
                });
            }
        }
    }
    list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(list)
}

/// 生成带 UTF-8 BOM 的 CSV 字符串（Excel 打开中文不乱码）
pub fn render_session_csv(session: &ChipSession) -> Result<String> {
    render_session_csv_lang(session, Language::ZhCn)
}

/// 生成指定语言的带 UTF-8 BOM CSV 字符串
pub fn render_session_csv_lang(session: &ChipSession, lang: Language) -> Result<String> {
    let mut wtr = csv::Writer::from_writer(Vec::new());
    match lang {
        Language::ZhCn => wtr.write_record([
            "脚号",
            "引脚名称",
            "对地阻值(校准后)",
            "阻值数值(Ω)",
            "原始阻值(Ω)",
            "表笔偏移(Ω)",
            "阻值量程",
            "上电电压",
            "电压数值(V)",
            "电压量程",
            "备注",
        ])?,
        Language::EnUs => wtr.write_record([
            "Pin",
            "Name",
            "Resistance_Calibrated",
            "Resistance_Ohms",
            "Raw_Resistance_Ohms",
            "Lead_Offset_Ohms",
            "Resistance_Range",
            "Voltage",
            "Voltage_V",
            "Voltage_Range",
            "Notes",
        ])?,
    }
    for p in &session.pins {
        let (r_disp, r_cal, r_raw, r_off, r_rng) = match &p.resistance {
            Some(r) => (
                r.display_text_lang(lang),
                r.calibrated_ohms.map(|v| format!("{v:.4}")).unwrap_or_default(),
                r.raw_ohms.map(|v| format!("{v:.4}")).unwrap_or_default(),
                format!("{:.4}", r.lead_offset_ohms),
                r.range_label.clone(),
            ),
            None => (String::new(), String::new(), String::new(), String::new(), String::new()),
        };
        let (v_disp, v_num, v_rng) = match &p.voltage {
            Some(v) => (
                v.display_text(),
                v.volts.map(|val| format!("{val:.5}")).unwrap_or_default(),
                v.range_label.clone(),
            ),
            None => (String::new(), String::new(), String::new()),
        };
        wtr.write_record([
            p.pin.to_string(),
            p.label.clone(),
            r_disp,
            r_cal,
            r_raw,
            r_off,
            r_rng,
            v_disp,
            v_num,
            v_rng,
            p.note.clone(),
        ])?;
    }
    let bytes = wtr.into_inner().map_err(|e| std::io::Error::other(e.to_string()))?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(format!("\u{FEFF}{body}"))
}

pub fn export_session_csv(path: &Path, session: &ChipSession) -> Result<()> {
    export_session_csv_lang(path, session, Language::ZhCn)
}

pub fn export_session_csv_lang(path: &Path, session: &ChipSession, lang: Language) -> Result<()> {
    let content = render_session_csv_lang(session, lang)?;
    fs::write(path, content)?;
    Ok(())
}

/// 生成中文 Markdown 报告（同时方便人类阅读与 AI 分析）
pub fn render_session_markdown(session: &ChipSession) -> String {
    render_session_markdown_lang(session, Language::ZhCn)
}

/// 生成指定语言的 Markdown 报告（同时方便人类阅读与 AI 分析）
pub fn render_session_markdown_lang(session: &ChipSession, lang: Language) -> String {
    let mut out = String::new();
    match lang {
        Language::ZhCn => {
            out.push_str(&format!("# 芯片引脚测量记录：{}\n\n", session.chip.name));
            out.push_str(&format!("- **位号**: {}\n", session.chip.designator));
            out.push_str(&format!("- **封装**: {}\n", session.chip.package.label(lang)));
            out.push_str(&format!(
                "- **引脚总数**: {}（起始脚: {}）\n",
                session.chip.pin_count, session.chip.start_pin
            ));
            out.push_str(&format!(
                "- **表笔校零偏移**: {:.3} Ω（{}）\n",
                session.calibration_snapshot.lead_resistance_ohms,
                if session.calibration_snapshot.enabled { "已启用" } else { "未启用" }
            ));
            out.push_str(&format!("- **更新时间**: {}\n", session.updated_at));
            if !session.chip.notes.trim().is_empty() {
                out.push_str(&format!("- **芯片备注**: {}\n", session.chip.notes));
            }
            out.push_str("\n| 脚号 | 引脚名 | 对地阻值(校准后) | 原始阻值 | 上电电压 | 备注 |\n");
        }
        Language::EnUs => {
            out.push_str(&format!("# IC Pin Measurement Record: {}\n\n", session.chip.name));
            out.push_str(&format!("- **Designator**: {}\n", session.chip.designator));
            out.push_str(&format!("- **Package**: {}\n", session.chip.package.label(lang)));
            out.push_str(&format!(
                "- **Pin Count**: {} (Start Pin: {})\n",
                session.chip.pin_count, session.chip.start_pin
            ));
            out.push_str(&format!(
                "- **Probe Lead Offset**: {:.3} Ω ({})\n",
                session.calibration_snapshot.lead_resistance_ohms,
                if session.calibration_snapshot.enabled { "Enabled" } else { "Disabled" }
            ));
            out.push_str(&format!("- **Updated**: {}\n", session.updated_at));
            if !session.chip.notes.trim().is_empty() {
                out.push_str(&format!("- **IC Notes**: {}\n", session.chip.notes));
            }
            out.push_str("\n| Pin | Name | Resistance (Cal) | Raw Resistance | Voltage | Notes |\n");
        }
    }
    out.push_str("|---:|:---|---:|---:|---:|:---|\n");
    for p in &session.pins {
        let r_cal = p
            .resistance
            .as_ref()
            .map(|r| r.display_text_lang(lang))
            .unwrap_or_else(|| "-".to_string());
        let r_raw = p
            .resistance
            .as_ref()
            .and_then(|r| r.raw_ohms.map(format_ohms))
            .unwrap_or_else(|| "-".to_string());
        let v_disp = p
            .voltage
            .as_ref()
            .map(|v| v.display_text())
            .unwrap_or_else(|| "-".to_string());
        let mut note = p.note.clone();
        if p.is_likely_gnd() && note.is_empty() {
            note = tr(lang, "疑似接地(GND)", "Likely GND").to_string();
        }
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            p.pin, p.label, r_cal, r_raw, v_disp, note
        ));
    }
    out
}

pub fn export_session_markdown(path: &Path, session: &ChipSession) -> Result<()> {
    export_session_markdown_lang(path, session, Language::ZhCn)
}

pub fn export_session_markdown_lang(
    path: &Path,
    session: &ChipSession,
    lang: Language,
) -> Result<()> {
    let md = render_session_markdown_lang(session, lang);
    fs::write(path, md)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PinDiffStatus {
    Normal,
    ResistanceLow,
    ResistanceHighOrOpen,
    VoltageAbnormal,
    BothAbnormal,
    MissingData,
}

impl PinDiffStatus {
    pub fn zh_name(self) -> &'static str {
        self.label(Language::ZhCn)
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, PinDiffStatus::Normal) => "正常",
            (Language::ZhCn, PinDiffStatus::ResistanceLow) => "阻值偏低(疑似短路/漏电)",
            (Language::ZhCn, PinDiffStatus::ResistanceHighOrOpen) => "阻值偏高/开路",
            (Language::ZhCn, PinDiffStatus::VoltageAbnormal) => "电压异常",
            (Language::ZhCn, PinDiffStatus::BothAbnormal) => "阻值与电压均异常",
            (Language::ZhCn, PinDiffStatus::MissingData) => "数据不完整",
            (Language::EnUs, PinDiffStatus::Normal) => "OK",
            (Language::EnUs, PinDiffStatus::ResistanceLow) => "Low Ω (Short/Leak)",
            (Language::EnUs, PinDiffStatus::ResistanceHighOrOpen) => "High Ω / Open",
            (Language::EnUs, PinDiffStatus::VoltageAbnormal) => "Voltage Abnormal",
            (Language::EnUs, PinDiffStatus::BothAbnormal) => "Ω & V Abnormal",
            (Language::EnUs, PinDiffStatus::MissingData) => "Incomplete Data",
        }
    }

    pub fn is_abnormal(self) -> bool {
        !matches!(self, PinDiffStatus::Normal | PinDiffStatus::MissingData)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinCompareRow {
    pub pin: u32,
    pub good_ohm: String,
    pub test_ohm: String,
    pub ohm_diff_pct: Option<f64>,
    pub good_volt: String,
    pub test_volt: String,
    pub volt_diff_v: Option<f64>,
    pub status: PinDiffStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompareReport {
    pub good_chip: String,
    pub test_chip: String,
    pub ohm_tol_pct: f64,
    pub volt_tol_pct: f64,
    pub abnormal_count: usize,
    pub rows: Vec<PinCompareRow>,
}

/// 逐脚对比参考好板与待测板芯片数据
pub fn compare_sessions(
    good: &ChipSession,
    test: &ChipSession,
    ohm_tol_pct: f64,
    volt_tol_pct: f64,
) -> CompareReport {
    let max_pin = good.chip.pin_count.max(test.chip.pin_count);
    let mut rows = Vec::with_capacity(max_pin as usize);
    let mut abnormal_count = 0;

    for pin in 1..=max_pin {
        let gp = good.pin(pin);
        let tp = test.pin(pin);

        let g_r = gp.and_then(|p| p.resistance.as_ref());
        let t_r = tp.and_then(|p| p.resistance.as_ref());
        let g_v = gp.and_then(|p| p.voltage.as_ref());
        let t_v = tp.and_then(|p| p.voltage.as_ref());

        let mut r_low = false;
        let mut r_high = false;
        let mut missing = false;
        let mut ohm_diff_pct = None;

        match (g_r, t_r) {
            (Some(gr), Some(tr)) => {
                if gr.is_overload && tr.is_overload {
                    ohm_diff_pct = Some(0.0);
                } else if gr.is_overload && !tr.is_overload {
                    r_low = true;
                } else if !gr.is_overload && tr.is_overload {
                    r_high = true;
                } else if let (Some(gv), Some(tv)) = (gr.calibrated_ohms, tr.calibrated_ohms) {
                    let denom = gv.abs().max(2.0);
                    let diff_pct = ((tv - gv) / denom) * 100.0;
                    ohm_diff_pct = Some(diff_pct);
                    if (tv - gv).abs() > 2.0 && diff_pct.abs() > ohm_tol_pct {
                        if tv < gv {
                            r_low = true;
                        } else {
                            r_high = true;
                        }
                    }
                }
            }
            (None, None) => {}
            _ => missing = true,
        }

        let mut v_abn = false;
        let mut volt_diff_v = None;
        match (g_v, t_v) {
            (Some(gv), Some(tv)) => {
                if let (Some(gval), Some(tval)) = (gv.volts, tv.volts) {
                    let dv = tval - gval;
                    volt_diff_v = Some(dv);
                    let tol = (gval.abs() * volt_tol_pct / 100.0).max(0.08);
                    if dv.abs() > tol {
                        v_abn = true;
                    }
                }
            }
            (None, None) => {}
            _ => missing = true,
        }

        let status = match (r_low || r_high, v_abn) {
            (true, true) => PinDiffStatus::BothAbnormal,
            (true, false) if r_low => PinDiffStatus::ResistanceLow,
            (true, false) => PinDiffStatus::ResistanceHighOrOpen,
            (false, true) => PinDiffStatus::VoltageAbnormal,
            (false, false) if missing && (g_r.is_none() && g_v.is_none() || t_r.is_none() && t_v.is_none()) => {
                PinDiffStatus::MissingData
            }
            (false, false) => PinDiffStatus::Normal,
        };
        if status.is_abnormal() {
            abnormal_count += 1;
        }

        rows.push(PinCompareRow {
            pin,
            good_ohm: g_r.map(|r| r.display_text()).unwrap_or_else(|| "-".into()),
            test_ohm: t_r.map(|r| r.display_text()).unwrap_or_else(|| "-".into()),
            ohm_diff_pct,
            good_volt: g_v.map(|v| v.display_text()).unwrap_or_else(|| "-".into()),
            test_volt: t_v.map(|v| v.display_text()).unwrap_or_else(|| "-".into()),
            volt_diff_v,
            status,
        });
    }

    let _ = format_volts;
    CompareReport {
        good_chip: format!("{} ({})", good.chip.name, good.chip.designator),
        test_chip: format!("{} ({})", test.chip.name, test.chip.designator),
        ohm_tol_pct,
        volt_tol_pct,
        abnormal_count,
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chip::{ChipConfig, PackageType, ResistanceRecord};
    use crate::probe_fsm::{ProbeFsm, ProbeFsmConfig, TargetPass};

    #[test]
    fn session_csv_markdown_and_compare() {
        let chip = ChipConfig {
            name: "LM358".into(),
            designator: "U2".into(),
            package: PackageType::DipSop,
            pin_count: 2,
            ..Default::default()
        };
        let cal = ProbeCalibration::default();
        let mut good = ChipSession::new(chip.clone(), cal.clone());
        let mut fsm = ProbeFsm::new(&chip, ProbeFsmConfig::default(), TargetPass::Auto);
        let mut test = ChipSession::new(chip, cal.clone());

        // 手动写入两脚
        good.pin_mut(1).unwrap().resistance = Some(ResistanceRecord {
            raw_ohms: Some(1000.0),
            calibrated_ohms: Some(1000.0),
            is_overload: false,
            lead_offset_ohms: 0.0,
            range_label: "2.2kΩ".into(),
            mode: "电阻".into(),
            timestamp: "2026-12-08".into(),
        });
        test.pin_mut(1).unwrap().resistance = Some(ResistanceRecord {
            raw_ohms: Some(15.0),
            calibrated_ohms: Some(15.0),
            is_overload: false,
            lead_offset_ohms: 0.0,
            range_label: "220Ω".into(),
            mode: "电阻".into(),
            timestamp: "2026-12-08".into(),
        });
        let _ = &mut fsm;

        let csv = render_session_csv(&good).unwrap();
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("对地阻值(校准后)"));

        let md = render_session_markdown(&good);
        assert!(md.contains("LM358"));

        let csv_en = render_session_csv_lang(&good, Language::EnUs).unwrap();
        assert!(csv_en.contains("Resistance_Calibrated"));
        let md_en = render_session_markdown_lang(&good, Language::EnUs);
        assert!(md_en.contains("# IC Pin Measurement Record: LM358"));

        let report = compare_sessions(&good, &test, 20.0, 10.0);
        assert_eq!(report.abnormal_count, 1);
        assert_eq!(report.rows[0].status, PinDiffStatus::ResistanceLow);
        assert_eq!(report.rows[0].status.label(Language::EnUs), "Low Ω (Short/Leak)");
    }
}
