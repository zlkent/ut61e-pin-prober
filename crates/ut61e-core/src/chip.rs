use crate::calibration::ProbeCalibration;
use crate::dmm::protocol::{format_ohms, format_volts};
use crate::i18n::{Language, tr};
use chrono::Local;
use serde::{Deserialize, Serialize};

/// 常见芯片封装类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageType {
    /// 双列直插/贴片：DIP / SOP / SOIC / TSSOP / MSOP
    DipSop,
    /// 四边引脚扁平/无引脚：QFP / LQFP / TQFP / QFN
    QfpQfn,
    /// 小外形晶体管/电源封装：SOT / TO
    SotTo,
    /// 单排排针/自定义线性引脚
    SingleRow,
}

impl PackageType {
    pub const ALL: &'static [PackageType] = &[
        PackageType::DipSop,
        PackageType::QfpQfn,
        PackageType::SotTo,
        PackageType::SingleRow,
    ];

    pub fn zh_name(self) -> &'static str {
        match self {
            PackageType::DipSop => "DIP / SOP / SOIC（双列直插/贴片）",
            PackageType::QfpQfn => "QFP / LQFP / QFN（四边引脚）",
            PackageType::SotTo => "SOT / TO（三端/小功率封装）",
            PackageType::SingleRow => "单排排针 / 自定义顺序",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, _) => self.zh_name(),
            (Language::EnUs, PackageType::DipSop) => "DIP / SOP / SOIC (Dual Row)",
            (Language::EnUs, PackageType::QfpQfn) => "QFP / LQFP / QFN (Quad)",
            (Language::EnUs, PackageType::SotTo) => "SOT / TO (3-16 pin small)",
            (Language::EnUs, PackageType::SingleRow) => "Single Row / Custom Header",
        }
    }

    pub fn short_name(self) -> &'static str {
        self.short_label(Language::ZhCn)
    }

    pub fn short_label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (_, PackageType::DipSop) => "DIP/SOP",
            (_, PackageType::QfpQfn) => "QFP/QFN",
            (_, PackageType::SotTo) => "SOT/TO",
            (Language::ZhCn, PackageType::SingleRow) => "单排/自定义",
            (Language::EnUs, PackageType::SingleRow) => "Single Row",
        }
    }

    pub fn subtitle(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, PackageType::DipSop) => "双列 2~128脚",
            (Language::ZhCn, PackageType::QfpQfn) => "四边 4~256脚",
            (Language::ZhCn, PackageType::SotTo) => "小封装 3~16脚",
            (Language::ZhCn, PackageType::SingleRow) => "排针/线性排列",
            (Language::EnUs, PackageType::DipSop) => "Dual 2-128 pins",
            (Language::EnUs, PackageType::QfpQfn) => "Quad 4-256 pins",
            (Language::EnUs, PackageType::SotTo) => "Small 3-16 pins",
            (Language::EnUs, PackageType::SingleRow) => "Header / Linear",
        }
    }

    pub fn default_pin_count(self) -> u32 {
        match self {
            PackageType::DipSop => 8,
            PackageType::QfpQfn => 48,
            PackageType::SotTo => 3,
            PackageType::SingleRow => 10,
        }
    }

    pub fn preset_pin_counts(self) -> &'static [u32] {
        match self {
            PackageType::DipSop => &[8, 14, 16, 20, 24, 28, 40],
            PackageType::QfpQfn => &[16, 20, 24, 32, 48, 64, 100],
            PackageType::SotTo => &[3, 4, 5, 6, 8],
            PackageType::SingleRow => &[4, 6, 8, 10, 12, 16, 20],
        }
    }

    pub fn validate_pin_count(self, count: u32) -> Result<(), String> {
        self.validate_pin_count_lang(count, Language::ZhCn)
    }

    pub fn validate_pin_count_lang(self, count: u32, lang: Language) -> Result<(), String> {
        match self {
            PackageType::DipSop => {
                if count < 2 || count > 128 || count % 2 != 0 {
                    Err(tr(
                        lang,
                        "双列封装脚数必须为 2~128 之间的偶数",
                        "Dual-row package pin count must be an even number between 2 and 128",
                    )
                    .to_string())
                } else {
                    Ok(())
                }
            }
            PackageType::QfpQfn => {
                if count < 4 || count > 256 || count % 4 != 0 {
                    Err(tr(
                        lang,
                        "四边封装 (QFP/QFN) 脚数必须为 4~256 之间 4 的倍数",
                        "Quad package (QFP/QFN) pin count must be a multiple of 4 between 4 and 256",
                    )
                    .to_string())
                } else {
                    Ok(())
                }
            }
            PackageType::SotTo => {
                if !(3..=16).contains(&count) {
                    Err(tr(
                        lang,
                        "SOT/TO 封装脚数支持 3~16 脚",
                        "SOT/TO package supports 3 to 16 pins",
                    )
                    .to_string())
                } else {
                    Ok(())
                }
            }
            PackageType::SingleRow => {
                if !(1..=256).contains(&count) {
                    Err(tr(
                        lang,
                        "单排/自定义脚数支持 1~256 脚",
                        "Single Row / Custom supports 1 to 256 pins",
                    )
                    .to_string())
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// 引脚点测遍历方向
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProbeDirection {
    /// 引脚号递增（常规逆时针 1 -> 2 -> 3 ...）
    Ascending,
    /// 引脚号递减（顺时针回测）
    Descending,
}

impl ProbeDirection {
    pub fn zh_name(self) -> &'static str {
        match self {
            ProbeDirection::Ascending => "递增 (1 → N)",
            ProbeDirection::Descending => "递减 (N → 1)",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, _) => self.zh_name(),
            (Language::EnUs, ProbeDirection::Ascending) => "Ascending (1 → N)",
            (Language::EnUs, ProbeDirection::Descending) => "Descending (N → 1)",
        }
    }
}

/// 芯片配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChipConfig {
    pub name: String,
    pub designator: String,
    pub notes: String,
    pub package: PackageType,
    pub pin_count: u32,
    pub start_pin: u32,
    pub direction: ProbeDirection,
    pub wrap_around: bool,
}

impl Default for ChipConfig {
    fn default() -> Self {
        Self::default_for_lang(Language::ZhCn)
    }
}

impl ChipConfig {
    pub fn default_for_lang(lang: Language) -> Self {
        Self {
            name: tr(lang, "未命名芯片", "Unnamed IC").to_string(),
            designator: "U1".to_string(),
            notes: String::new(),
            package: PackageType::DipSop,
            pin_count: 8,
            start_pin: 1,
            direction: ProbeDirection::Ascending,
            wrap_around: true,
        }
    }

    /// 规范化起始脚与脚数，生成按点测顺序排列的引脚号列表
    pub fn ordered_pins(&self) -> Vec<u32> {
        let count = self.pin_count.max(1);
        let start = self.start_pin.clamp(1, count);
        let mut pins = Vec::with_capacity(count as usize);

        match self.direction {
            ProbeDirection::Ascending => {
                for p in start..=count {
                    pins.push(p);
                }
                if self.wrap_around {
                    for p in 1..start {
                        pins.push(p);
                    }
                }
            }
            ProbeDirection::Descending => {
                for p in (1..=start).rev() {
                    pins.push(p);
                }
                if self.wrap_around {
                    for p in (start + 1..=count).rev() {
                        pins.push(p);
                    }
                }
            }
        }
        pins
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResistanceRecord {
    pub raw_ohms: Option<f64>,
    pub calibrated_ohms: Option<f64>,
    pub is_overload: bool,
    pub lead_offset_ohms: f64,
    pub range_label: String,
    pub mode: String,
    pub timestamp: String,
}

impl ResistanceRecord {
    pub fn display_text(&self) -> String {
        self.display_text_lang(Language::ZhCn)
    }

    pub fn display_text_lang(&self, lang: Language) -> String {
        if self.is_overload {
            tr(lang, "OL (开路)", "OL (Open)").to_string()
        } else if let Some(ohms) = self.calibrated_ohms {
            format_ohms(ohms)
        } else {
            "-".to_string()
        }
    }

    pub fn short_text(&self) -> String {
        if self.is_overload {
            "OL".to_string()
        } else if let Some(ohms) = self.calibrated_ohms {
            format_ohms(ohms)
        } else {
            "-".to_string()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoltageRecord {
    pub volts: Option<f64>,
    pub is_overload: bool,
    pub range_label: String,
    pub mode: String,
    pub timestamp: String,
}

impl VoltageRecord {
    pub fn display_text(&self) -> String {
        if self.is_overload {
            "OL".to_string()
        } else if let Some(v) = self.volts {
            format_volts(v)
        } else {
            "-".to_string()
        }
    }

    pub fn short_text(&self) -> String {
        self.display_text()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinRecord {
    pub pin: u32,
    pub label: String,
    pub resistance: Option<ResistanceRecord>,
    pub voltage: Option<VoltageRecord>,
    pub note: String,
}

impl PinRecord {
    pub fn is_likely_gnd(&self) -> bool {
        self.resistance
            .as_ref()
            .and_then(|r| r.calibrated_ohms)
            .is_some_and(|v| v < 5.0)
    }
}

/// 单颗芯片的完整测试会话（阻值 + 上电电压）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChipSession {
    pub version: u32,
    pub created_at: String,
    pub updated_at: String,
    pub chip: ChipConfig,
    pub calibration_snapshot: ProbeCalibration,
    pub pins: Vec<PinRecord>,
}

impl ChipSession {
    pub fn new(chip: ChipConfig, calibration: ProbeCalibration) -> Self {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let count = chip.pin_count.max(1);
        let pins = (1..=count)
            .map(|pin| PinRecord {
                pin,
                label: format!("P{pin}"),
                resistance: None,
                voltage: None,
                note: String::new(),
            })
            .collect();
        Self {
            version: 1,
            created_at: now.clone(),
            updated_at: now,
            chip,
            calibration_snapshot: calibration,
            pins,
        }
    }

    /// 按新的芯片配置同步引脚数量（保留已有重叠脚号的数据）
    pub fn sync_with_chip_config(&mut self, chip: ChipConfig) {
        let count = chip.pin_count.max(1);
        let existing = std::mem::take(&mut self.pins);
        let mut by_pin: std::collections::HashMap<u32, PinRecord> =
            existing.into_iter().map(|p| (p.pin, p)).collect();
        let mut next = Vec::with_capacity(count as usize);
        for pin in 1..=count {
            if let Some(rec) = by_pin.remove(&pin) {
                next.push(rec);
            } else {
                next.push(PinRecord {
                    pin,
                    label: format!("P{pin}"),
                    resistance: None,
                    voltage: None,
                    note: String::new(),
                });
            }
        }
        self.chip = chip;
        self.pins = next;
        self.touch();
    }

    pub fn touch(&mut self) {
        self.updated_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    }

    pub fn pin(&self, pin: u32) -> Option<&PinRecord> {
        self.pins.iter().find(|p| p.pin == pin)
    }

    pub fn pin_mut(&mut self, pin: u32) -> Option<&mut PinRecord> {
        self.pins.iter_mut().find(|p| p.pin == pin)
    }

    pub fn measured_resistance_count(&self) -> usize {
        self.pins.iter().filter(|p| p.resistance.is_some()).count()
    }

    pub fn measured_voltage_count(&self) -> usize {
        self.pins.iter().filter(|p| p.voltage.is_some()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_pins_wrap_and_no_wrap() {
        let cfg = ChipConfig {
            pin_count: 8,
            start_pin: 3,
            direction: ProbeDirection::Ascending,
            wrap_around: true,
            ..Default::default()
        };
        assert_eq!(cfg.ordered_pins(), vec![3, 4, 5, 6, 7, 8, 1, 2]);

        let cfg_no_wrap = ChipConfig {
            wrap_around: false,
            ..cfg.clone()
        };
        assert_eq!(cfg_no_wrap.ordered_pins(), vec![3, 4, 5, 6, 7, 8]);

        let cfg_desc = ChipConfig {
            direction: ProbeDirection::Descending,
            wrap_around: true,
            ..cfg
        };
        assert_eq!(cfg_desc.ordered_pins(), vec![3, 2, 1, 8, 7, 6, 5, 4]);
    }

    #[test]
    fn package_pin_validation() {
        assert!(PackageType::DipSop.validate_pin_count(8).is_ok());
        assert!(PackageType::DipSop.validate_pin_count(7).is_err());
        assert!(PackageType::QfpQfn.validate_pin_count(48).is_ok());
        assert!(PackageType::QfpQfn.validate_pin_count(46).is_err());
        assert!(PackageType::SotTo.validate_pin_count(3).is_ok());
    }
}
