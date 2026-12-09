use crate::calibration::ProbeCalibration;
use crate::chip::{ChipConfig, ChipSession, ResistanceRecord, VoltageRecord};
use crate::dmm::protocol::{Measurement, format_ohms, format_volts};
#[cfg(test)]
use crate::dmm::protocol::Mode;
use crate::i18n::{Language, tr};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

fn default_rel_tol() -> f64 {
    3.5
}
fn default_ohm_abs_tol() -> f64 {
    1.0
}
fn default_unstable_timeout_ms() -> u64 {
    2500
}
fn default_true() -> bool {
    true
}
fn default_sound_output() -> SoundOutput {
    SoundOutput::Computer
}

/// 提示音输出方式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundOutput {
    /// 关闭声音提示
    Off,
    /// 电脑扬声器/耳机发声
    Computer,
    /// UT61E+ 万用表自身蜂鸣器发声（通过无副作用 GetName 0x5F 触发）
    Meter,
    /// 电脑与万用表同时发声
    Both,
}

impl SoundOutput {
    pub const ALL: &'static [SoundOutput] = &[
        SoundOutput::Computer,
        SoundOutput::Meter,
        SoundOutput::Both,
        SoundOutput::Off,
    ];

    pub fn zh_name(self) -> &'static str {
        self.label(Language::ZhCn)
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, SoundOutput::Off) => "关闭声音",
            (Language::ZhCn, SoundOutput::Computer) => "电脑发声",
            (Language::ZhCn, SoundOutput::Meter) => "万用表发声",
            (Language::ZhCn, SoundOutput::Both) => "电脑+万用表同时发声",
            (Language::EnUs, SoundOutput::Off) => "Mute",
            (Language::EnUs, SoundOutput::Computer) => "PC Audio",
            (Language::EnUs, SoundOutput::Meter) => "Meter Buzzer",
            (Language::EnUs, SoundOutput::Both) => "PC + Meter",
        }
    }

    pub fn short_name(self) -> &'static str {
        self.short_label(Language::ZhCn)
    }

    pub fn short_label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, SoundOutput::Off) => "关闭",
            (Language::ZhCn, SoundOutput::Computer) => "电脑",
            (Language::ZhCn, SoundOutput::Meter) => "万用表",
            (Language::ZhCn, SoundOutput::Both) => "同时",
            (Language::EnUs, SoundOutput::Off) => "Off",
            (Language::EnUs, SoundOutput::Computer) => "PC",
            (Language::EnUs, SoundOutput::Meter) => "Meter",
            (Language::EnUs, SoundOutput::Both) => "Both",
        }
    }

    pub fn uses_computer(self) -> bool {
        matches!(self, SoundOutput::Computer | SoundOutput::Both)
    }

    pub fn uses_meter(self) -> bool {
        matches!(self, SoundOutput::Meter | SoundOutput::Both)
    }
}

/// 点测轮次模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetPass {
    /// 自动跟随万用表当前档位（电阻/通断 -> 记阻值；电压 -> 记电压）
    Auto,
    /// 仅记录阻值
    ResistanceOnly,
    /// 仅记录电压
    VoltageOnly,
}

impl TargetPass {
    pub fn zh_name(self) -> &'static str {
        self.label(Language::ZhCn)
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, TargetPass::Auto) => "自动识别档位 (阻值/电压)",
            (Language::ZhCn, TargetPass::ResistanceOnly) => "仅测对地阻值",
            (Language::ZhCn, TargetPass::VoltageOnly) => "仅测上电电压",
            (Language::EnUs, TargetPass::Auto) => "Auto Detect (Ω / V)",
            (Language::EnUs, TargetPass::ResistanceOnly) => "Resistance Only (Ω)",
            (Language::EnUs, TargetPass::VoltageOnly) => "Voltage Only (V)",
        }
    }

    pub fn short_label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, TargetPass::Auto) => "自动",
            (Language::ZhCn, TargetPass::ResistanceOnly) => "阻值",
            (Language::ZhCn, TargetPass::VoltageOnly) => "电压",
            (Language::EnUs, TargetPass::Auto) => "Auto",
            (Language::EnUs, TargetPass::ResistanceOnly) => "Ohms",
            (Language::EnUs, TargetPass::VoltageOnly) => "Volts",
        }
    }
}

/// 落笔-稳值-抬笔状态机参数
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeFsmConfig {
    /// 接触后连续稳定多少次采样后锁定记录
    pub stable_samples: usize,
    /// 锁定后连续多少次处于开路/回零状态判定为“已抬笔”并切下一脚
    pub lift_samples: usize,
    /// 稳定窗口相对容差 (%)
    #[serde(default = "default_rel_tol")]
    pub rel_tolerance_pct: f64,
    /// 阻值稳定最小绝对容差 (Ω)
    #[serde(default = "default_ohm_abs_tol")]
    pub ohm_abs_tolerance: f64,
    /// 电压稳定最小绝对容差 (V)
    pub volt_abs_tolerance: f64,
    /// 阻值模式超过此阈值 (Ω) 视为开路/抬笔（OL 始终视为开路；None 表示仅 OL 视为开路）
    pub ohm_open_threshold: Option<f64>,
    /// 电压模式绝对值达到此阈值 (V) 视为已点中引脚
    pub volt_contact_threshold: f64,
    /// 电压模式绝对值回落到此阈值以下 (V) 视为已抬笔
    pub volt_lift_threshold: f64,
    /// 是否开启声音提示
    pub beep_enabled: bool,
    /// 遇到电容充电或阻值持续波动时，持续接触多久自动兜底锁定 (毫秒；0 表示关闭超时自动锁定)
    #[serde(default = "default_unstable_timeout_ms")]
    pub unstable_timeout_ms: u64,
    /// 超时兜底锁定时是否自动在引脚备注写入趋势/波动范围
    #[serde(default = "default_true")]
    pub auto_annotate_unstable: bool,
    /// 发声输出位置（电脑 / 万用表 / 同时 / 关闭）
    #[serde(default = "default_sound_output")]
    pub sound_output: SoundOutput,
}

impl Default for ProbeFsmConfig {
    fn default() -> Self {
        Self {
            stable_samples: 3,
            lift_samples: 2,
            rel_tolerance_pct: default_rel_tol(),
            ohm_abs_tolerance: default_ohm_abs_tol(),
            volt_abs_tolerance: 0.015,
            ohm_open_threshold: Some(50_000_000.0),
            volt_contact_threshold: 0.08,
            volt_lift_threshold: 0.04,
            beep_enabled: true,
            unstable_timeout_ms: default_unstable_timeout_ms(),
            auto_annotate_unstable: true,
            sound_output: SoundOutput::Computer,
        }
    }
}

impl ProbeFsmConfig {
    pub fn computer_sound_enabled(&self) -> bool {
        self.beep_enabled && self.sound_output.uses_computer()
    }

    pub fn meter_sound_enabled(&self) -> bool {
        self.beep_enabled && self.sound_output.uses_meter()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureKind {
    Resistance,
    Voltage,
}

impl CaptureKind {
    pub fn zh_name(self) -> &'static str {
        self.label(Language::ZhCn)
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (lang, self) {
            (Language::ZhCn, CaptureKind::Resistance) => "阻值",
            (Language::ZhCn, CaptureKind::Voltage) => "电压",
            (Language::EnUs, CaptureKind::Resistance) => "Resistance",
            (Language::EnUs, CaptureKind::Voltage) => "Voltage",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContactTrend {
    Settling,
    Rising,
    Fluctuating,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub enum SettlingTrend {
    #[default]
    None,
    Rising {
        first: String,
        current: String,
        elapsed_s: f32,
        total_s: f32,
    },
    Fluctuating {
        min: String,
        max: String,
        elapsed_s: f32,
        total_s: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FsmPhase {
    /// 未启动或已暂停
    Idle,
    /// 等待表笔接触当前引脚
    WaitingForContact,
    /// 已接触当前引脚，等待读数稳定（或充电/波动超时自动锁定）
    Settling {
        count: usize,
        required: usize,
        preview_text: String,
        trend_hint: String,
        #[serde(default)]
        trend: SettlingTrend,
        timeout_progress: Option<f32>,
    },
    /// 当前引脚读数已锁定保存，等待抬笔离开以切换下一脚
    WaitingForLift {
        captured_summary: String,
        lift_count: usize,
        lift_required: usize,
    },
    /// 当前轮次所有预设引脚测量完成
    Finished,
}

impl FsmPhase {
    pub fn zh_status(&self) -> String {
        self.status_text(Language::ZhCn)
    }

    pub fn status_text(&self, lang: Language) -> String {
        match self {
            FsmPhase::Idle => tr(
                lang,
                "待机中（点击“开始自动点测”启动）",
                "Idle (click \"Start Auto Probe\" to begin)",
            )
            .to_string(),
            FsmPhase::WaitingForContact => tr(
                lang,
                "请将红表笔点触当前高亮引脚...",
                "Touch highlighted pin with red probe...",
            )
            .to_string(),
            FsmPhase::Settling {
                count,
                required,
                preview_text,
                trend,
                ..
            } => match (lang, trend) {
                (
                    Language::ZhCn,
                    SettlingTrend::Rising {
                        first,
                        current,
                        elapsed_s,
                        total_s,
                    },
                ) => format!(
                    "电容充电上升 ({first} ↑ {current})，{elapsed_s:.1}s / {total_s:.1}s 后锁定"
                ),
                (
                    Language::EnUs,
                    SettlingTrend::Rising {
                        first,
                        current,
                        elapsed_s,
                        total_s,
                    },
                ) => format!(
                    "Capacitor charging ({first} ↑ {current}), auto-lock in {elapsed_s:.1}s / {total_s:.1}s"
                ),
                (
                    Language::ZhCn,
                    SettlingTrend::Fluctuating {
                        min,
                        max,
                        elapsed_s,
                        total_s,
                    },
                ) => format!(
                    "读数波动 ({min}~{max})，{elapsed_s:.1}s / {total_s:.1}s 后取中值锁定"
                ),
                (
                    Language::EnUs,
                    SettlingTrend::Fluctuating {
                        min,
                        max,
                        elapsed_s,
                        total_s,
                    },
                ) => format!(
                    "Fluctuating ({min}..{max}), median lock at {elapsed_s:.1}s / {total_s:.1}s"
                ),
                (Language::ZhCn, SettlingTrend::None) => {
                    format!("已接触，采稳中 ({count}/{required})：{preview_text}")
                }
                (Language::EnUs, SettlingTrend::None) => {
                    format!("Contacted, settling ({count}/{required}): {preview_text}")
                }
            },
            FsmPhase::WaitingForLift {
                captured_summary,
                lift_count,
                lift_required,
            } => match lang {
                Language::ZhCn => {
                    format!("已锁定 [{captured_summary}]，请抬笔切下一脚 ({lift_count}/{lift_required})")
                }
                Language::EnUs => {
                    format!("Locked [{captured_summary}] — lift probe to advance ({lift_count}/{lift_required})")
                }
            },
            FsmPhase::Finished => tr(
                lang,
                "本轮全部引脚测量完成！",
                "All pins measured for this pass!",
            )
            .to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data")]
pub enum ProbeEvent {
    ModeMismatch {
        expected: TargetPass,
        actual_mode: String,
    },
    PinCaptured {
        pin: u32,
        kind: CaptureKind,
        summary: String,
        unstable: bool,
    },
    AdvancedToPin {
        from_pin: u32,
        to_pin: u32,
    },
    SessionFinished {
        last_pin: u32,
    },
}

/// 自动抬笔检测与切脚状态机
#[derive(Debug, Clone)]
pub struct ProbeFsm {
    pub config: ProbeFsmConfig,
    pub target_pass: TargetPass,
    pub language: Language,
    order: Vec<u32>,
    cursor: usize,
    phase: FsmPhase,
    active_kind: Option<CaptureKind>,
    contact_history: Vec<f64>,
    contact_started: Option<Instant>,
    lift_counter: usize,
    last_mode_warning: Option<String>,
}

impl ProbeFsm {
    pub fn new(chip: &ChipConfig, config: ProbeFsmConfig, target_pass: TargetPass) -> Self {
        let order = chip.ordered_pins();
        Self {
            config,
            target_pass,
            language: Language::ZhCn,
            order,
            cursor: 0,
            phase: FsmPhase::Idle,
            active_kind: None,
            contact_history: Vec::new(),
            contact_started: None,
            lift_counter: 0,
            last_mode_warning: None,
        }
    }

    pub fn update_chip_order(&mut self, chip: &ChipConfig) {
        let prev_pin = self.current_pin();
        self.order = chip.ordered_pins();
        if let Some(pin) = prev_pin {
            if let Some(idx) = self.order.iter().position(|&p| p == pin) {
                self.cursor = idx;
                return;
            }
        }
        self.cursor = 0;
        self.clear_contact_state();
    }

    fn clear_contact_state(&mut self) {
        self.contact_history.clear();
        self.contact_started = None;
        self.lift_counter = 0;
        self.active_kind = None;
    }

    pub fn order(&self) -> &[u32] {
        &self.order
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn current_pin(&self) -> Option<u32> {
        self.order.get(self.cursor).copied()
    }

    pub fn phase(&self) -> &FsmPhase {
        &self.phase
    }

    pub fn is_running(&self) -> bool {
        !matches!(self.phase, FsmPhase::Idle | FsmPhase::Finished)
    }

    pub fn start(&mut self) {
        if self.order.is_empty() {
            self.phase = FsmPhase::Finished;
            return;
        }
        if matches!(self.phase, FsmPhase::Finished) {
            self.cursor = 0;
        }
        self.clear_contact_state();
        self.last_mode_warning = None;
        self.phase = FsmPhase::WaitingForContact;
    }

    pub fn pause(&mut self) {
        self.clear_contact_state();
        self.phase = FsmPhase::Idle;
    }

    pub fn reset_to_start(&mut self) {
        self.cursor = 0;
        self.clear_contact_state();
        self.last_mode_warning = None;
        self.phase = if self.order.is_empty() {
            FsmPhase::Finished
        } else {
            FsmPhase::WaitingForContact
        };
    }

    pub fn jump_to_pin(&mut self, pin: u32) -> bool {
        let Some(idx) = self.order.iter().position(|&p| p == pin) else {
            return false;
        };
        self.cursor = idx;
        self.clear_contact_state();
        if matches!(
            self.phase,
            FsmPhase::Finished | FsmPhase::WaitingForLift { .. } | FsmPhase::Settling { .. }
        ) {
            self.phase = FsmPhase::WaitingForContact;
        }
        true
    }

    pub fn step_prev(&mut self) -> Option<u32> {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.clear_contact_state();
            if !matches!(self.phase, FsmPhase::Idle) {
                self.phase = FsmPhase::WaitingForContact;
            }
        }
        self.current_pin()
    }

    pub fn step_next(&mut self) -> Option<u32> {
        if self.cursor + 1 < self.order.len() {
            self.cursor += 1;
            self.clear_contact_state();
            if !matches!(self.phase, FsmPhase::Idle) {
                self.phase = FsmPhase::WaitingForContact;
            }
            self.current_pin()
        } else {
            self.phase = FsmPhase::Finished;
            None
        }
    }

    fn detect_kind(&self, m: &Measurement) -> Option<CaptureKind> {
        let mode = m.mode?;
        match self.target_pass {
            TargetPass::Auto => {
                if mode.is_resistance_mode() {
                    Some(CaptureKind::Resistance)
                } else if mode.is_voltage_mode() {
                    Some(CaptureKind::Voltage)
                } else {
                    None
                }
            }
            TargetPass::ResistanceOnly => mode.is_resistance_mode().then_some(CaptureKind::Resistance),
            TargetPass::VoltageOnly => mode.is_voltage_mode().then_some(CaptureKind::Voltage),
        }
    }

    fn is_lifted_reading(&self, kind: CaptureKind, m: &Measurement) -> bool {
        match kind {
            CaptureKind::Resistance => {
                if m.is_overload() {
                    return true;
                }
                if let (Some(thr), Some(ohms)) = (self.config.ohm_open_threshold, m.resistance_ohms()) {
                    ohms >= thr
                } else {
                    false
                }
            }
            CaptureKind::Voltage => match m.voltage_volts() {
                Some(v) => v.abs() < self.config.volt_lift_threshold,
                None => false,
            },
        }
    }

    fn contact_value(&self, kind: CaptureKind, m: &Measurement) -> Option<f64> {
        match kind {
            CaptureKind::Resistance => {
                if m.is_overload() {
                    return None;
                }
                let ohms = m.resistance_ohms()?;
                if let Some(thr) = self.config.ohm_open_threshold {
                    if ohms >= thr {
                        return None;
                    }
                }
                Some(ohms)
            }
            CaptureKind::Voltage => {
                let v = m.voltage_volts()?;
                if v.abs() >= self.config.volt_contact_threshold {
                    Some(v)
                } else {
                    None
                }
            }
        }
    }

    fn is_window_stable(&self, kind: CaptureKind, values: &[f64]) -> bool {
        if values.is_empty() {
            return false;
        }
        let min_v = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max_v = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let med = median(values);
        let abs_tol = match kind {
            CaptureKind::Resistance => self.config.ohm_abs_tolerance,
            CaptureKind::Voltage => self.config.volt_abs_tolerance,
        };
        let allowed = (med.abs() * (self.config.rel_tolerance_pct / 100.0)).max(abs_tol);
        (max_v - min_v) <= allowed
    }

    fn analyze_trend(&self, kind: CaptureKind) -> ContactTrend {
        let len = self.contact_history.len();
        if len < 3 {
            return ContactTrend::Settling;
        }
        let first = self.contact_history[0];
        let last = self.contact_history[len - 1];
        let min_v = self.contact_history.iter().copied().fold(f64::INFINITY, f64::min);
        let max_v = self.contact_history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let med = median(&self.contact_history);

        if len >= 4 && last > first {
            let rise_min = match kind {
                CaptureKind::Resistance => (first.abs() * 0.15).max(5.0),
                CaptureKind::Voltage => 0.08,
            };
            let non_decreasing = self
                .contact_history
                .windows(2)
                .filter(|w| w[1] >= w[0] - 0.5)
                .count();
            if (last - first) >= rise_min && non_decreasing * 3 >= (len - 1) * 2 {
                return ContactTrend::Rising;
            }
        }

        let abs_tol = match kind {
            CaptureKind::Resistance => self.config.ohm_abs_tolerance,
            CaptureKind::Voltage => self.config.volt_abs_tolerance,
        };
        if (max_v - min_v) > (med.abs() * 0.12).max(abs_tol * 2.0) {
            return ContactTrend::Fluctuating;
        }

        ContactTrend::Settling
    }

    fn format_val(&self, kind: CaptureKind, raw: f64, cal: &ProbeCalibration) -> String {
        match kind {
            CaptureKind::Resistance => format_ohms(cal.apply_to_ohms(raw)),
            CaptureKind::Voltage => format_volts(raw),
        }
    }

    fn append_note(session: &mut ChipSession, pin: u32, tag: &str) {
        if let Some(rec) = session.pin_mut(pin) {
            if rec.note.is_empty() {
                rec.note = tag.to_string();
            } else if !rec.note.contains(tag) {
                rec.note = format!("{} | {tag}", rec.note);
            }
        }
    }

    fn write_pin_capture(
        &self,
        pin: u32,
        kind: CaptureKind,
        raw_val: Option<f64>,
        is_overload: bool,
        m_meta: Option<&Measurement>,
        cal: &ProbeCalibration,
        session: &mut ChipSession,
    ) -> String {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let range_label = m_meta.map(|m| m.range_label.clone()).unwrap_or_default();
        let mode_str = m_meta
            .map(|m| m.mode_zh.clone())
            .unwrap_or_else(|| kind.zh_name().to_string());

        let summary = match kind {
            CaptureKind::Resistance => {
                let (cal_val, summary) = if is_overload {
                    (None, "OL (开路)".to_string())
                } else if let Some(raw) = raw_val {
                    let c = cal.apply_to_ohms(raw);
                    (Some(c), format_ohms(c))
                } else {
                    (None, "-".to_string())
                };
                if let Some(rec) = session.pin_mut(pin) {
                    rec.resistance = Some(ResistanceRecord {
                        raw_ohms: raw_val,
                        calibrated_ohms: cal_val,
                        is_overload,
                        lead_offset_ohms: if cal.enabled { cal.lead_resistance_ohms } else { 0.0 },
                        range_label,
                        mode: mode_str,
                        timestamp: now,
                    });
                }
                summary
            }
            CaptureKind::Voltage => {
                let summary = if is_overload {
                    "OL".to_string()
                } else if let Some(v) = raw_val {
                    format_volts(v)
                } else {
                    "-".to_string()
                };
                if let Some(rec) = session.pin_mut(pin) {
                    rec.voltage = Some(VoltageRecord {
                        volts: raw_val,
                        is_overload,
                        range_label,
                        mode: mode_str,
                        timestamp: now,
                    });
                }
                summary
            }
        };
        session.touch();
        summary
    }

    /// 馈入一次万用表读数，驱动状态机并返回产生的事件列表
    pub fn feed(
        &mut self,
        m: &Measurement,
        cal: &ProbeCalibration,
        session: &mut ChipSession,
    ) -> Vec<ProbeEvent> {
        self.feed_at(m, cal, session, Instant::now())
    }

    pub(crate) fn feed_at(
        &mut self,
        m: &Measurement,
        cal: &ProbeCalibration,
        session: &mut ChipSession,
        now: Instant,
    ) -> Vec<ProbeEvent> {
        let mut events = Vec::new();
        if !self.is_running() {
            return events;
        }
        let Some(cur_pin) = self.current_pin() else {
            self.phase = FsmPhase::Finished;
            return events;
        };

        let Some(kind) = self.detect_kind(m) else {
            let mode_str = m.mode_label(self.language);
            if self.last_mode_warning.as_deref() != Some(mode_str) {
                self.last_mode_warning = Some(mode_str.to_string());
                events.push(ProbeEvent::ModeMismatch {
                    expected: self.target_pass,
                    actual_mode: mode_str.to_string(),
                });
            }
            return events;
        };
        self.last_mode_warning = None;

        match self.phase.clone() {
            FsmPhase::WaitingForContact | FsmPhase::Settling { .. } => {
                if self.active_kind.is_some() && self.active_kind != Some(kind) {
                    self.clear_contact_state();
                }
                if let Some(val) = self.contact_value(kind, m) {
                    self.active_kind = Some(kind);
                    if self.contact_started.is_none() {
                        self.contact_started = Some(now);
                    }
                    self.contact_history.push(val);

                    let req = self.config.stable_samples.max(1);
                    let tail_start = self.contact_history.len().saturating_sub(req);
                    let tail = &self.contact_history[tail_start..];
                    let stable_count = if self.is_window_stable(kind, tail) {
                        tail.len()
                    } else {
                        // 从尾部寻找最长稳定连续段
                        let mut k = 1;
                        while k < self.contact_history.len() {
                            let s = &self.contact_history[self.contact_history.len() - k - 1..];
                            if self.is_window_stable(kind, s) {
                                k += 1;
                            } else {
                                break;
                            }
                        }
                        k
                    };

                    if stable_count >= req {
                        let med = median(&self.contact_history[self.contact_history.len() - req..]);
                        let summary = self.write_pin_capture(
                            cur_pin,
                            kind,
                            Some(med),
                            false,
                            Some(m),
                            cal,
                            session,
                        );
                        events.push(ProbeEvent::PinCaptured {
                            pin: cur_pin,
                            kind,
                            summary: summary.clone(),
                            unstable: false,
                        });
                        self.contact_history.clear();
                        self.contact_started = None;
                        self.lift_counter = 0;
                        self.phase = FsmPhase::WaitingForLift {
                            captured_summary: summary,
                            lift_count: 0,
                            lift_required: self.config.lift_samples.max(1),
                        };
                        return events;
                    }

                    // 若未能严格稳定，检查是否到达波动/电容充电超时兜底线
                    let elapsed = self
                        .contact_started
                        .map(|t| now.saturating_duration_since(t))
                        .unwrap_or_default();
                    let trend = self.analyze_trend(kind);

                    if self.config.unstable_timeout_ms > 0
                        && self.contact_history.len() >= 2
                        && elapsed >= Duration::from_millis(self.config.unstable_timeout_ms)
                    {
                        let min_v = self
                            .contact_history
                            .iter()
                            .copied()
                            .fold(f64::INFINITY, f64::min);
                        let max_v = self
                            .contact_history
                            .iter()
                            .copied()
                            .fold(f64::NEG_INFINITY, f64::max);
                        let first_v = self.contact_history[0];

                        let (chosen_raw, note_tag) = match trend {
                            ContactTrend::Rising => {
                                let tail2 = &self.contact_history[self.contact_history.len() - 2..];
                                let avg = (tail2[0] + tail2[1]) / 2.0;
                                let first_s = self.format_val(kind, first_v, cal);
                                let avg_s = self.format_val(kind, avg, cal);
                                let tag = match self.language {
                                    Language::ZhCn => format!("[充电上升: {first_s}→{avg_s}]"),
                                    Language::EnUs => format!("[Charging: {first_s}→{avg_s}]"),
                                };
                                (avg, tag)
                            }
                            ContactTrend::Fluctuating | ContactTrend::Settling => {
                                let slice = if self.contact_history.len() >= 3 {
                                    &self.contact_history[1..]
                                } else {
                                    &self.contact_history[..]
                                };
                                let med = median(slice);
                                let min_s = self.format_val(kind, min_v, cal);
                                let max_s = self.format_val(kind, max_v, cal);
                                let tag = match self.language {
                                    Language::ZhCn => format!("[波动取中值: {min_s}~{max_s}]"),
                                    Language::EnUs => format!("[Fluctuating median: {min_s}..{max_s}]"),
                                };
                                (med, tag)
                            }
                        };

                        if self.config.auto_annotate_unstable {
                            Self::append_note(session, cur_pin, &note_tag);
                        }
                        let summary = self.write_pin_capture(
                            cur_pin,
                            kind,
                            Some(chosen_raw),
                            false,
                            Some(m),
                            cal,
                            session,
                        );
                        events.push(ProbeEvent::PinCaptured {
                            pin: cur_pin,
                            kind,
                            summary: summary.clone(),
                            unstable: true,
                        });
                        self.contact_history.clear();
                        self.contact_started = None;
                        self.lift_counter = 0;
                        self.phase = FsmPhase::WaitingForLift {
                            captured_summary: format!("{summary} ⚠"),
                            lift_count: 0,
                            lift_required: self.config.lift_samples.max(1),
                        };
                        return events;
                    }

                    // 还在等待稳定/超时中，生成趋势提示与进度条
                    let preview_text = self.format_val(kind, val, cal);
                    let timeout_total_s = self.config.unstable_timeout_ms as f32 / 1000.0;
                    let timeout_progress = if self.config.unstable_timeout_ms > 0 {
                        Some(
                            (elapsed.as_secs_f32() / timeout_total_s.max(0.1)).clamp(0.0, 1.0),
                        )
                    } else {
                        None
                    };
                    let (trend_data, trend_hint) = match trend {
                        ContactTrend::Rising if self.config.unstable_timeout_ms > 0 => {
                            let first_txt = self.format_val(kind, self.contact_history[0], cal);
                            let el = elapsed.as_secs_f32();
                            let td = SettlingTrend::Rising {
                                first: first_txt.clone(),
                                current: preview_text.clone(),
                                elapsed_s: el,
                                total_s: timeout_total_s,
                            };
                            let hint = format!(
                                "电容充电上升 ({first_txt} ↑ {preview_text})，{el:.1}s / {timeout_total_s:.1}s 后锁定"
                            );
                            (td, hint)
                        }
                        ContactTrend::Fluctuating if self.config.unstable_timeout_ms > 0 => {
                            let min_v = self.contact_history.iter().copied().fold(f64::INFINITY, f64::min);
                            let max_v = self.contact_history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                            let min_s = self.format_val(kind, min_v, cal);
                            let max_s = self.format_val(kind, max_v, cal);
                            let el = elapsed.as_secs_f32();
                            let td = SettlingTrend::Fluctuating {
                                min: min_s.clone(),
                                max: max_s.clone(),
                                elapsed_s: el,
                                total_s: timeout_total_s,
                            };
                            let hint = format!(
                                "读数波动 ({min_s}~{max_s})，{el:.1}s / {timeout_total_s:.1}s 后取中值锁定"
                            );
                            (td, hint)
                        }
                        _ => (SettlingTrend::None, String::new()),
                    };

                    self.phase = FsmPhase::Settling {
                        count: stable_count,
                        required: req,
                        preview_text,
                        trend_hint,
                        trend: trend_data,
                        timeout_progress,
                    };
                } else {
                    self.clear_contact_state();
                    self.phase = FsmPhase::WaitingForContact;
                }
            }
            FsmPhase::WaitingForLift {
                captured_summary,
                lift_required,
                ..
            } => {
                let check_kind = self.active_kind.unwrap_or(kind);
                if self.is_lifted_reading(check_kind, m) {
                    self.lift_counter += 1;
                    if self.lift_counter >= lift_required {
                        self.clear_contact_state();
                        if self.cursor + 1 < self.order.len() {
                            self.cursor += 1;
                            let next_pin = self.order[self.cursor];
                            self.phase = FsmPhase::WaitingForContact;
                            events.push(ProbeEvent::AdvancedToPin {
                                from_pin: cur_pin,
                                to_pin: next_pin,
                            });
                        } else {
                            self.phase = FsmPhase::Finished;
                            events.push(ProbeEvent::SessionFinished { last_pin: cur_pin });
                        }
                    } else {
                        self.phase = FsmPhase::WaitingForLift {
                            captured_summary,
                            lift_count: self.lift_counter,
                            lift_required,
                        };
                    }
                } else {
                    self.lift_counter = 0;
                    self.phase = FsmPhase::WaitingForLift {
                        captured_summary,
                        lift_count: 0,
                        lift_required,
                    };
                }
            }
            FsmPhase::Idle | FsmPhase::Finished => {}
        }

        events
    }

    /// 手动按键强制记录当前脚（适用于空脚 OL、0V GND 脚或想立即锁定当前波动读数）并切换到下一脚
    pub fn manual_capture_current(
        &mut self,
        latest: Option<&Measurement>,
        cal: &ProbeCalibration,
        session: &mut ChipSession,
    ) -> Vec<ProbeEvent> {
        let mut events = Vec::new();
        let Some(cur_pin) = self.current_pin() else {
            self.phase = FsmPhase::Finished;
            return events;
        };

        let (kind, raw_val, is_ol) = if let Some(m) = latest {
            let detected = self.detect_kind(m).unwrap_or(match self.target_pass {
                TargetPass::VoltageOnly => CaptureKind::Voltage,
                _ => CaptureKind::Resistance,
            });
            match detected {
                CaptureKind::Resistance => {
                    if m.is_overload() {
                        (CaptureKind::Resistance, None, true)
                    } else if let Some(ohms) = m.resistance_ohms() {
                        (CaptureKind::Resistance, Some(ohms), false)
                    } else {
                        (CaptureKind::Resistance, None, true)
                    }
                }
                CaptureKind::Voltage => {
                    if m.is_overload() {
                        (CaptureKind::Voltage, None, true)
                    } else {
                        (CaptureKind::Voltage, m.voltage_volts().or(Some(0.0)), false)
                    }
                }
            }
        } else {
            match self.target_pass {
                TargetPass::VoltageOnly => (CaptureKind::Voltage, Some(0.0), false),
                _ => (CaptureKind::Resistance, None, true),
            }
        };

        let summary = self.write_pin_capture(cur_pin, kind, raw_val, is_ol, latest, cal, session);
        events.push(ProbeEvent::PinCaptured {
            pin: cur_pin,
            kind,
            summary,
            unstable: false,
        });

        self.clear_contact_state();

        if self.cursor + 1 < self.order.len() {
            self.cursor += 1;
            let next_pin = self.order[self.cursor];
            if !matches!(self.phase, FsmPhase::Idle) {
                self.phase = FsmPhase::WaitingForContact;
            }
            events.push(ProbeEvent::AdvancedToPin {
                from_pin: cur_pin,
                to_pin: next_pin,
            });
        } else {
            self.phase = FsmPhase::Finished;
            events.push(ProbeEvent::SessionFinished { last_pin: cur_pin });
        }

        events
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chip::PackageType;
    use crate::dmm::mock::{MockReadingKind, encode_mock_measurement};
    use crate::dmm::protocol::{extract_frame_abcd_be16, parse_measurement_payload};

    fn make_ohm(ohms: f64) -> Measurement {
        let frame = encode_mock_measurement(Mode::Ohm, &MockReadingKind::Normal(ohms), false, false);
        let (payload, _) = extract_frame_abcd_be16(&frame).unwrap().unwrap();
        parse_measurement_payload(&payload).unwrap()
    }

    fn make_ohm_ol() -> Measurement {
        let frame = encode_mock_measurement(Mode::Ohm, &MockReadingKind::Overload, false, false);
        let (payload, _) = extract_frame_abcd_be16(&frame).unwrap().unwrap();
        parse_measurement_payload(&payload).unwrap()
    }

    fn make_dcv(v: f64) -> Measurement {
        let frame = encode_mock_measurement(Mode::DcV, &MockReadingKind::Normal(v), false, false);
        let (payload, _) = extract_frame_abcd_be16(&frame).unwrap().unwrap();
        parse_measurement_payload(&payload).unwrap()
    }

    #[test]
    fn resistance_lift_detection_auto_advances() {
        let chip = ChipConfig {
            name: "24C02".into(),
            package: PackageType::DipSop,
            pin_count: 2,
            start_pin: 1,
            ..Default::default()
        };
        let mut cal = ProbeCalibration::default();
        cal.set_manual(0.30, 5);
        let mut session = ChipSession::new(chip.clone(), cal.clone());
        let mut fsm = ProbeFsm::new(&chip, ProbeFsmConfig::default(), TargetPass::Auto);
        fsm.start();

        assert_eq!(fsm.current_pin(), Some(1));
        assert!(fsm.feed(&make_ohm_ol(), &cal, &mut session).is_empty());

        fsm.feed(&make_ohm(1500.0), &cal, &mut session);
        fsm.feed(&make_ohm(1000.30), &cal, &mut session);
        fsm.feed(&make_ohm(1000.30), &cal, &mut session);
        let evs = fsm.feed(&make_ohm(1000.30), &cal, &mut session);
        assert!(matches!(
            evs.as_slice(),
            [ProbeEvent::PinCaptured { pin: 1, unstable: false, .. }]
        ));
        assert!(matches!(fsm.phase(), FsmPhase::WaitingForLift { .. }));

        assert!(fsm.feed(&make_ohm(1000.30), &cal, &mut session).is_empty());
        assert_eq!(fsm.current_pin(), Some(1));

        assert!(fsm.feed(&make_ohm_ol(), &cal, &mut session).is_empty());
        let evs2 = fsm.feed(&make_ohm_ol(), &cal, &mut session);
        assert!(matches!(
            evs2.as_slice(),
            [ProbeEvent::AdvancedToPin { from_pin: 1, to_pin: 2 }]
        ));
        assert_eq!(fsm.current_pin(), Some(2));

        fsm.feed(&make_ohm(0.32), &cal, &mut session);
        fsm.feed(&make_ohm(0.32), &cal, &mut session);
        fsm.feed(&make_ohm(0.32), &cal, &mut session);
        fsm.feed(&make_ohm_ol(), &cal, &mut session);
        let end_evs = fsm.feed(&make_ohm_ol(), &cal, &mut session);
        assert!(matches!(
            end_evs.as_slice(),
            [ProbeEvent::SessionFinished { last_pin: 2 }]
        ));
        assert!(matches!(fsm.phase(), FsmPhase::Finished));

        let p1 = session.pin(1).unwrap().resistance.as_ref().unwrap();
        assert!((p1.calibrated_ohms.unwrap() - 1000.0).abs() < 1.5);
        let p2 = session.pin(2).unwrap().resistance.as_ref().unwrap();
        assert!((p2.calibrated_ohms.unwrap() - 0.02).abs() < 0.05);
    }

    #[test]
    fn voltage_lift_detection_and_manual_gnd_capture() {
        let chip = ChipConfig {
            name: "AMS1117".into(),
            package: PackageType::SotTo,
            pin_count: 3,
            start_pin: 1,
            ..Default::default()
        };
        let cal = ProbeCalibration::default();
        let mut session = ChipSession::new(chip.clone(), cal.clone());
        let mut fsm = ProbeFsm::new(&chip, ProbeFsmConfig::default(), TargetPass::VoltageOnly);
        fsm.start();

        let m_gnd = make_dcv(0.001);
        let evs = fsm.manual_capture_current(Some(&m_gnd), &cal, &mut session);
        assert_eq!(evs.len(), 2);
        assert_eq!(fsm.current_pin(), Some(2));

        fsm.feed(&make_dcv(3.30), &cal, &mut session);
        fsm.feed(&make_dcv(3.30), &cal, &mut session);
        fsm.feed(&make_dcv(3.30), &cal, &mut session);
        fsm.feed(&make_dcv(0.01), &cal, &mut session);
        let adv = fsm.feed(&make_dcv(0.00), &cal, &mut session);
        assert!(matches!(
            adv.as_slice(),
            [ProbeEvent::AdvancedToPin { from_pin: 2, to_pin: 3 }]
        ));
        assert_eq!(fsm.current_pin(), Some(3));
    }

    #[test]
    fn capacitor_rising_and_fluctuating_auto_lock_on_timeout() {
        let chip = ChipConfig {
            name: "PWR_IC".into(),
            package: PackageType::DipSop,
            pin_count: 2,
            start_pin: 1,
            ..Default::default()
        };
        let cal = ProbeCalibration::default();
        let mut session = ChipSession::new(chip.clone(), cal.clone());
        let mut fsm = ProbeFsm::new(&chip, ProbeFsmConfig::default(), TargetPass::Auto);
        fsm.start();

        let t0 = Instant::now();
        // Pin 1: 电容充电持续上升（220 -> 650 -> 1200 -> 1950 -> 2400 Ω），到 2.5s 自动锁定
        for (i, ohm) in [220.0, 650.0, 1200.0, 1950.0].iter().enumerate() {
            let evs = fsm.feed_at(
                &make_ohm(*ohm),
                &cal,
                &mut session,
                t0 + Duration::from_millis(i as u64 * 500),
            );
            assert!(evs.is_empty());
        }
        let evs_lock = fsm.feed_at(
            &make_ohm(2400.0),
            &cal,
            &mut session,
            t0 + Duration::from_millis(2600),
        );
        assert!(matches!(
            evs_lock.as_slice(),
            [ProbeEvent::PinCaptured { pin: 1, unstable: true, .. }]
        ));
        let p1 = session.pin(1).unwrap();
        assert!(p1.note.contains("充电上升"));
        let r1 = p1.resistance.as_ref().unwrap().calibrated_ohms.unwrap();
        assert!((r1 - 2175.0).abs() < 20.0);

        // 抬笔切 Pin 2
        fsm.feed_at(&make_ohm_ol(), &cal, &mut session, t0 + Duration::from_millis(2800));
        let adv = fsm.feed_at(&make_ohm_ol(), &cal, &mut session, t0 + Duration::from_millis(3000));
        assert!(matches!(
            adv.as_slice(),
            [ProbeEvent::AdvancedToPin { from_pin: 1, to_pin: 2 }]
        ));

        // Pin 2: 在几百欧与几千欧之间来回波动，到 2.5s 自动取中值锁定
        let t1 = t0 + Duration::from_millis(3200);
        for (i, ohm) in [450.0, 2200.0, 800.0, 2600.0].iter().enumerate() {
            let evs = fsm.feed_at(
                &make_ohm(*ohm),
                &cal,
                &mut session,
                t1 + Duration::from_millis(i as u64 * 500),
            );
            assert!(evs.is_empty());
        }
        let evs_fluct = fsm.feed_at(
            &make_ohm(900.0),
            &cal,
            &mut session,
            t1 + Duration::from_millis(2600),
        );
        assert!(matches!(
            evs_fluct.as_slice(),
            [ProbeEvent::PinCaptured { pin: 2, unstable: true, .. }]
        ));
        let p2 = session.pin(2).unwrap();
        assert!(p2.note.contains("波动取中值"));
    }
}
