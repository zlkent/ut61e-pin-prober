use crate::dmm::protocol::Measurement;
use crate::i18n::{Language, tr};
use chrono::Local;
use serde::{Deserialize, Serialize};

/// 表笔短接校零配置（软件全量程自动扣减）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeCalibration {
    pub enabled: bool,
    pub lead_resistance_ohms: f64,
    pub calibrated_at: Option<String>,
    pub sample_count: usize,
}

impl Default for ProbeCalibration {
    fn default() -> Self {
        Self {
            enabled: true,
            lead_resistance_ohms: 0.0,
            calibrated_at: None,
            sample_count: 0,
        }
    }
}

impl ProbeCalibration {
    pub fn set_manual(&mut self, ohms: f64, sample_count: usize) {
        self.enabled = true;
        self.lead_resistance_ohms = ohms.max(0.0);
        self.calibrated_at = Some(Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
        self.sample_count = sample_count;
    }

    pub fn clear(&mut self) {
        self.lead_resistance_ohms = 0.0;
        self.calibrated_at = None;
        self.sample_count = 0;
    }

    /// 对任意电阻量程读数（已换算为 Ω）减去表笔电阻
    pub fn apply_to_ohms(&self, raw_ohms: f64) -> f64 {
        if self.enabled {
            (raw_ohms - self.lead_resistance_ohms).max(0.0)
        } else {
            raw_ohms
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaitingShortReason {
    Overload,
    InvalidReading,
    TooHigh { ohms: f64, max_ohms: f64 },
}

#[derive(Debug, Clone)]
pub enum CalibrationStep {
    /// 需要切换到电阻/通断档
    WrongMode {
        current_mode: String,
        current_mode_en: String,
    },
    /// 当前为 OL 或阻值过大 (> 50 Ω)，等待两支表笔短接碰紧
    WaitingForShort {
        detail: String,
        reason: WaitingShortReason,
    },
    /// 正在采样稳定中
    Collecting {
        count: usize,
        required: usize,
        latest_ohms: f64,
        rel_warning: bool,
    },
    /// 校准完成
    Completed {
        calibration: ProbeCalibration,
        rel_warning: bool,
    },
}

impl CalibrationStep {
    pub fn status_text(&self, lang: Language) -> String {
        match self {
            CalibrationStep::WrongMode {
                current_mode,
                current_mode_en,
            } => {
                let m = match lang {
                    Language::ZhCn => current_mode,
                    Language::EnUs => current_mode_en,
                };
                match lang {
                    Language::ZhCn => format!("请将万用表拨到电阻(Ω)档（当前：{m}）"),
                    Language::EnUs => format!("Switch meter to Resistance (Ω) mode (current: {m})"),
                }
            }
            CalibrationStep::WaitingForShort { reason, .. } => match (lang, reason) {
                (Language::ZhCn, WaitingShortReason::Overload) => {
                    "当前读数为 OL（开路），请将红黑表笔金属尖端紧碰在一起".to_string()
                }
                (Language::EnUs, WaitingShortReason::Overload) => {
                    "Reading is OL (open); press red & black probe tips firmly together".to_string()
                }
                (Language::ZhCn, WaitingShortReason::InvalidReading) => {
                    "未能获取有效阻值，请将两支表笔短接".to_string()
                }
                (Language::EnUs, WaitingShortReason::InvalidReading) => {
                    "No valid resistance reading; short both probe tips together".to_string()
                }
                (Language::ZhCn, WaitingShortReason::TooHigh { ohms, max_ohms }) => {
                    format!("当前阻值 {ohms:.2} Ω 过高（> {max_ohms:.0} Ω），请检查表笔是否短接紧实")
                }
                (Language::EnUs, WaitingShortReason::TooHigh { ohms, max_ohms }) => {
                    format!("Resistance {ohms:.2} Ω is too high (> {max_ohms:.0} Ω); press tips firmly")
                }
            },
            CalibrationStep::Collecting {
                count,
                required,
                latest_ohms,
                rel_warning,
            } => {
                let warn = if *rel_warning {
                    tr(lang, "（警告：表上开启了 REL）", " (Warning: REL is active on meter)")
                } else {
                    ""
                };
                match lang {
                    Language::ZhCn => {
                        format!("表笔已短接，采稳中 ({count}/{required}): {latest_ohms:.3} Ω{warn}")
                    }
                    Language::EnUs => {
                        format!("Probes shorted, stabilizing ({count}/{required}): {latest_ohms:.3} Ω{warn}")
                    }
                }
            }
            CalibrationStep::Completed {
                calibration,
                rel_warning,
            } => match (lang, *rel_warning) {
                (Language::ZhCn, true) => format!(
                    "校准完成（{:.3} Ω），检测到硬件 REL 已开，建议关闭后重校",
                    calibration.lead_resistance_ohms
                ),
                (Language::EnUs, true) => format!(
                    "Calibrated ({:.3} Ω). Hardware REL was active; disable REL and recalibrate.",
                    calibration.lead_resistance_ohms
                ),
                (Language::ZhCn, false) => format!(
                    "校准完成！已保存表笔偏移 {:.3} Ω",
                    calibration.lead_resistance_ohms
                ),
                (Language::EnUs, false) => format!(
                    "Calibration complete! Saved lead offset {:.3} Ω",
                    calibration.lead_resistance_ohms
                ),
            },
        }
    }
}

/// 表笔短接校准采集器：等待表笔短接并连续采稳后取中位数
#[derive(Debug, Clone)]
pub struct CalibrationCollector {
    target_samples: usize,
    max_short_ohms: f64,
    max_spread_ohms: f64,
    samples: Vec<f64>,
    saw_rel: bool,
}

impl CalibrationCollector {
    pub fn new(target_samples: usize) -> Self {
        Self {
            target_samples: target_samples.max(3),
            max_short_ohms: 50.0,
            max_spread_ohms: 0.15,
            samples: Vec::new(),
            saw_rel: false,
        }
    }

    pub fn reset(&mut self) {
        self.samples.clear();
        self.saw_rel = false;
    }

    pub fn feed(&mut self, m: &Measurement) -> CalibrationStep {
        let Some(mode) = m.mode else {
            self.samples.clear();
            return CalibrationStep::WrongMode {
                current_mode: m.mode_zh.clone(),
                current_mode_en: m.mode_name.clone(),
            };
        };
        if !mode.is_resistance_mode() {
            self.samples.clear();
            return CalibrationStep::WrongMode {
                current_mode: m.mode_zh.clone(),
                current_mode_en: m.mode_name.clone(),
            };
        }
        if m.is_overload() {
            self.samples.clear();
            return CalibrationStep::WaitingForShort {
                detail: "当前读数为 OL（开路），请将红黑表笔金属尖端紧碰在一起".to_string(),
                reason: WaitingShortReason::Overload,
            };
        }
        let Some(ohms) = m.resistance_ohms() else {
            self.samples.clear();
            return CalibrationStep::WaitingForShort {
                detail: "未能获取有效阻值，请将两支表笔短接".to_string(),
                reason: WaitingShortReason::InvalidReading,
            };
        };
        if ohms > self.max_short_ohms {
            self.samples.clear();
            return CalibrationStep::WaitingForShort {
                detail: format!("当前阻值 {ohms:.2} Ω 过高（> {:.0} Ω），请检查表笔是否短接紧实", self.max_short_ohms),
                reason: WaitingShortReason::TooHigh {
                    ohms,
                    max_ohms: self.max_short_ohms,
                },
            };
        }

        if m.flags.rel {
            self.saw_rel = true;
        }
        self.samples.push(ohms);

        // 检查窗口稳定性，如果不稳则只保留最新一个点重新攒稳
        let min_v = self.samples.iter().copied().fold(f64::INFINITY, f64::min);
        let max_v = self.samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if max_v - min_v > self.max_spread_ohms {
            self.samples.clear();
            self.samples.push(ohms);
        }

        if self.samples.len() >= self.target_samples {
            let mut sorted = self.samples.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));
            let mid = sorted.len() / 2;
            let median = if sorted.len() % 2 == 1 {
                sorted[mid]
            } else {
                (sorted[mid - 1] + sorted[mid]) / 2.0
            };
            let mut cal = ProbeCalibration::default();
            cal.set_manual(median, self.samples.len());
            let rel_warning = self.saw_rel;
            self.samples.clear();
            return CalibrationStep::Completed {
                calibration: cal,
                rel_warning,
            };
        }

        CalibrationStep::Collecting {
            count: self.samples.len(),
            required: self.target_samples,
            latest_ohms: ohms,
            rel_warning: self.saw_rel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dmm::mock::{MockReadingKind, encode_mock_measurement};
    use crate::dmm::protocol::{Mode, extract_frame_abcd_be16, parse_measurement_payload};

    fn make_ohm(ohms: f64) -> Measurement {
        let frame = encode_mock_measurement(Mode::Ohm, &MockReadingKind::Normal(ohms), false, false);
        let (payload, _) = extract_frame_abcd_be16(&frame).unwrap().unwrap();
        parse_measurement_payload(&payload).unwrap()
    }

    fn make_ol() -> Measurement {
        let frame = encode_mock_measurement(Mode::Ohm, &MockReadingKind::Overload, false, false);
        let (payload, _) = extract_frame_abcd_be16(&frame).unwrap().unwrap();
        parse_measurement_payload(&payload).unwrap()
    }

    #[test]
    fn collector_ignores_ol_and_high_ohm_then_averages_median() {
        let mut col = CalibrationCollector::new(5);
        assert!(matches!(col.feed(&make_ol()), CalibrationStep::WaitingForShort { .. }));
        assert!(matches!(col.feed(&make_ohm(120.0)), CalibrationStep::WaitingForShort { .. }));

        for v in [0.35, 0.31, 0.32, 0.33] {
            assert!(matches!(col.feed(&make_ohm(v)), CalibrationStep::Collecting { .. }));
        }
        match col.feed(&make_ohm(0.32)) {
            CalibrationStep::Completed { calibration, .. } => {
                assert!((calibration.lead_resistance_ohms - 0.32).abs() < 0.02);
                assert!((calibration.apply_to_ohms(100.32) - 100.0).abs() < 0.02);
                assert_eq!(calibration.apply_to_ohms(0.10), 0.0);
            }
            other => panic!("期望完成校准，实际为 {other:?}"),
        }
    }
}
