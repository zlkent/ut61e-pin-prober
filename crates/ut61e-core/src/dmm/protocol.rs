use crate::dmm::cp2110::Transport;
use crate::error::{Result, Ut61Error};
use crate::i18n::Language;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const FRAME_HEADER: [u8; 2] = [0xAB, 0xCD];
pub const MEASUREMENT_PAYLOAD_LEN: usize = 14;
const ACK_FRAME: [u8; 7] = build_abcd_be16(0xFF, &[0x00]);
const READ_TIMEOUT: Duration = Duration::from_millis(2000);
const PRESS_ACK_TIMEOUT: Duration = Duration::from_millis(1000);
const MAX_EMPTY_READS: usize = 256;
const MAX_FRAMES_EXAMINED: usize = 64;
const MAX_RX_BUF: usize = 4096;

/// UT61E+ 测量模式枚举（原始 mode 字节，无 0x30 前缀）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Mode {
    AcV = 0x00,
    AcMv = 0x01,
    DcV = 0x02,
    DcMv = 0x03,
    Hz = 0x04,
    DutyCycle = 0x05,
    Ohm = 0x06,
    Continuity = 0x07,
    Diode = 0x08,
    Capacitance = 0x09,
    TempC = 0x0A,
    TempF = 0x0B,
    DcUa = 0x0C,
    AcUa = 0x0D,
    DcMa = 0x0E,
    AcMa = 0x0F,
    DcA = 0x10,
    AcA = 0x11,
    Hfe = 0x12,
    Live = 0x13,
    Ncv = 0x14,
    LozV = 0x15,
    ClampAcA = 0x16,
    ClampDcA = 0x17,
    LpfV = 0x18,
    AcDcV = 0x19,
    LpfA = 0x1A,
    AcDcA = 0x1B,
    ClampLpfA = 0x1C,
    ClampAcDcA = 0x1D,
    Inrush = 0x1E,
}

impl Mode {
    pub const ALL: &'static [Mode] = &[
        Mode::AcV,
        Mode::AcMv,
        Mode::DcV,
        Mode::DcMv,
        Mode::Hz,
        Mode::DutyCycle,
        Mode::Ohm,
        Mode::Continuity,
        Mode::Diode,
        Mode::Capacitance,
        Mode::TempC,
        Mode::TempF,
        Mode::DcUa,
        Mode::AcUa,
        Mode::DcMa,
        Mode::AcMa,
        Mode::DcA,
        Mode::AcA,
        Mode::Hfe,
        Mode::Live,
        Mode::Ncv,
        Mode::LozV,
        Mode::ClampAcA,
        Mode::ClampDcA,
        Mode::LpfV,
        Mode::AcDcV,
        Mode::LpfA,
        Mode::AcDcA,
        Mode::ClampLpfA,
        Mode::ClampAcDcA,
        Mode::Inrush,
    ];

    pub fn from_byte(b: u8) -> Option<Self> {
        Self::ALL.get(usize::from(b)).copied()
    }

    pub fn en_name(self) -> &'static str {
        match self {
            Mode::AcV => "AC V",
            Mode::AcMv => "AC mV",
            Mode::DcV => "DC V",
            Mode::DcMv => "DC mV",
            Mode::Hz => "Hz",
            Mode::DutyCycle => "Duty %",
            Mode::Ohm => "Ω",
            Mode::Continuity => "Continuity",
            Mode::Diode => "Diode",
            Mode::Capacitance => "Capacitance",
            Mode::TempC => "°C",
            Mode::TempF => "°F",
            Mode::DcUa => "DC µA",
            Mode::AcUa => "AC µA",
            Mode::DcMa => "DC mA",
            Mode::AcMa => "AC mA",
            Mode::DcA => "DC A",
            Mode::AcA => "AC A",
            Mode::Hfe => "hFE",
            Mode::Live => "Live",
            Mode::Ncv => "NCV",
            Mode::LozV => "LoZ V",
            Mode::ClampAcA => "Clamp AC A",
            Mode::ClampDcA => "Clamp DC A",
            Mode::LpfV => "LPF V",
            Mode::AcDcV => "AC+DC V",
            Mode::LpfA => "LPF A",
            Mode::AcDcA => "AC+DC A",
            Mode::ClampLpfA => "Clamp LPF A",
            Mode::ClampAcDcA => "Clamp AC+DC A",
            Mode::Inrush => "Inrush",
        }
    }

    pub fn zh_name(self) -> &'static str {
        match self {
            Mode::AcV => "交流电压",
            Mode::AcMv => "交流毫伏",
            Mode::DcV => "直流电压",
            Mode::DcMv => "直流毫伏",
            Mode::Hz => "频率",
            Mode::DutyCycle => "占空比",
            Mode::Ohm => "电阻",
            Mode::Continuity => "通断蜂鸣",
            Mode::Diode => "二极管",
            Mode::Capacitance => "电容",
            Mode::TempC => "摄氏温度",
            Mode::TempF => "华氏温度",
            Mode::DcUa => "直流微安",
            Mode::AcUa => "交流微安",
            Mode::DcMa => "直流毫安",
            Mode::AcMa => "交流毫安",
            Mode::DcA => "直流电流",
            Mode::AcA => "交流电流",
            Mode::Hfe => "三极管 hFE",
            Mode::Live => "火线识别",
            Mode::Ncv => "非接触验电",
            Mode::LozV => "低阻抗电压",
            Mode::ClampAcA => "钳形交流电流",
            Mode::ClampDcA => "钳形直流电流",
            Mode::LpfV => "低通滤波电压",
            Mode::AcDcV => "交直流叠加电压",
            Mode::LpfA => "低通滤波电流",
            Mode::AcDcA => "交直流叠加电流",
            Mode::ClampLpfA => "钳形低通电流",
            Mode::ClampAcDcA => "钳形交直流电流",
            Mode::Inrush => "浪涌电流",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match lang {
            Language::ZhCn => self.zh_name(),
            Language::EnUs => self.en_name(),
        }
    }

    pub fn is_resistance_mode(self) -> bool {
        matches!(self, Mode::Ohm | Mode::Continuity)
    }

    pub fn is_voltage_mode(self) -> bool {
        matches!(
            self,
            Mode::DcV | Mode::DcMv | Mode::AcV | Mode::AcMv | Mode::AcDcV | Mode::LpfV | Mode::LozV
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RangeInfo {
    pub label: &'static str,
    pub unit: &'static str,
}

const fn r(label: &'static str, unit: &'static str) -> RangeInfo {
    RangeInfo { label, unit }
}

static DC_V_RANGES: [RangeInfo; 4] = [
    r("2.2V", "V"),
    r("22V", "V"),
    r("220V", "V"),
    r("1000V", "V"),
];
static AC_V_RANGES: [RangeInfo; 4] = [
    r("2.2V", "V"),
    r("22V", "V"),
    r("220V", "V"),
    r("1000V", "V"),
];
static DC_MV_RANGES: [RangeInfo; 1] = [r("220mV", "mV")];
static AC_MV_RANGES: [RangeInfo; 1] = [r("220mV", "mV")];
static OHM_RANGES: [RangeInfo; 7] = [
    r("220Ω", "Ω"),
    r("2.2kΩ", "kΩ"),
    r("22kΩ", "kΩ"),
    r("220kΩ", "kΩ"),
    r("2.2MΩ", "MΩ"),
    r("22MΩ", "MΩ"),
    r("220MΩ", "MΩ"),
];
static CAPACITANCE_RANGES: [RangeInfo; 8] = [
    r("22nF", "nF"),
    r("220nF", "nF"),
    r("2.2µF", "µF"),
    r("22µF", "µF"),
    r("220µF", "µF"),
    r("2.2mF", "mF"),
    r("22mF", "mF"),
    r("220mF", "mF"),
];
static HZ_RANGES: [RangeInfo; 8] = [
    r("22Hz", "Hz"),
    r("220Hz", "Hz"),
    r("2.2kHz", "kHz"),
    r("22kHz", "kHz"),
    r("220kHz", "kHz"),
    r("2.2MHz", "MHz"),
    r("22MHz", "MHz"),
    r("220MHz", "MHz"),
];
static DUTY_RANGES: [RangeInfo; 1] = [r("Duty", "%")];
static TEMP_C_RANGES: [RangeInfo; 1] = [r("Temp", "°C")];
static TEMP_F_RANGES: [RangeInfo; 1] = [r("Temp", "°F")];
static DIODE_RANGES: [RangeInfo; 1] = [r("Diode", "V")];
static CONTINUITY_RANGES: [RangeInfo; 1] = [r("Cont", "Ω")];
static DC_UA_RANGES: [RangeInfo; 2] = [r("220µA", "µA"), r("2200µA", "µA")];
static AC_UA_RANGES: [RangeInfo; 2] = [r("220µA", "µA"), r("2200µA", "µA")];
static DC_MA_RANGES: [RangeInfo; 2] = [r("22mA", "mA"), r("220mA", "mA")];
static AC_MA_RANGES: [RangeInfo; 2] = [r("22mA", "mA"), r("220mA", "mA")];
static DC_A_RANGES: [RangeInfo; 2] = [r("20A", "A"), r("20A", "A")];
static AC_A_RANGES: [RangeInfo; 2] = [r("20A", "A"), r("20A", "A")];
static HFE_RANGES: [RangeInfo; 1] = [r("1000β", "β")];

pub fn lookup_range(mode: Mode, range_idx: u8) -> Option<RangeInfo> {
    let table: &[RangeInfo] = match mode {
        Mode::DcV | Mode::AcDcV | Mode::LpfV | Mode::LozV => &DC_V_RANGES,
        Mode::AcV => &AC_V_RANGES,
        Mode::DcMv => &DC_MV_RANGES,
        Mode::AcMv => &AC_MV_RANGES,
        Mode::Ohm => &OHM_RANGES,
        Mode::Capacitance => &CAPACITANCE_RANGES,
        Mode::Hz => &HZ_RANGES,
        Mode::DutyCycle => &DUTY_RANGES,
        Mode::TempC => &TEMP_C_RANGES,
        Mode::TempF => &TEMP_F_RANGES,
        Mode::Diode => &DIODE_RANGES,
        Mode::Continuity => &CONTINUITY_RANGES,
        Mode::DcUa => &DC_UA_RANGES,
        Mode::AcUa => &AC_UA_RANGES,
        Mode::DcMa => &DC_MA_RANGES,
        Mode::AcMa => &AC_MA_RANGES,
        Mode::DcA => &DC_A_RANGES,
        Mode::AcA => &AC_A_RANGES,
        Mode::Hfe => &HFE_RANGES,
        _ => return None,
    };
    table.get(usize::from(range_idx)).copied()
}

/// UT61E+ 远程控制命令
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    GetMeasurement = 0x5E,
    GetName = 0x5F,
    StartStream = 0x5D,
    MinMax = 0x41,
    ExitMinMax = 0x42,
    Range = 0x46,
    Auto = 0x47,
    Rel = 0x48,
    Select2 = 0x49,
    Hold = 0x4A,
    Light = 0x4B,
    Select = 0x4C,
    PeakMinMax = 0x4D,
    ExitPeak = 0x4E,
}

impl Command {
    pub const fn encode(self) -> [u8; 6] {
        build_abcd_be16(self as u8, &[])
    }

    pub fn from_cli_name(name: &str) -> Result<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "hold" => Ok(Command::Hold),
            "rel" => Ok(Command::Rel),
            "range" => Ok(Command::Range),
            "auto" => Ok(Command::Auto),
            "select" => Ok(Command::Select),
            "select2" | "hz" => Ok(Command::Select2),
            "light" | "backlight" => Ok(Command::Light),
            "minmax" => Ok(Command::MinMax),
            "exit-minmax" | "exit_minmax" => Ok(Command::ExitMinMax),
            "peak" => Ok(Command::PeakMinMax),
            "exit-peak" | "exit_peak" => Ok(Command::ExitPeak),
            other => Err(Ut61Error::UnsupportedCommand(other.to_string())),
        }
    }
}

pub const fn build_abcd_be16<const N: usize>(cmd: u8, data: &[u8]) -> [u8; N] {
    assert!(N == data.len() + 6);
    let mut frame = [0u8; N];
    frame[0] = FRAME_HEADER[0];
    frame[1] = FRAME_HEADER[1];
    frame[2] = (data.len() + 3) as u8;
    frame[3] = cmd;
    let mut i = 0;
    while i < data.len() {
        frame[4 + i] = data[i];
        i += 1;
    }
    let mut sum: u16 = 0;
    let mut j = 0;
    while j < N - 2 {
        sum += frame[j] as u16;
        j += 1;
    }
    frame[N - 2] = (sum >> 8) as u8;
    frame[N - 1] = (sum & 0xFF) as u8;
    frame
}

pub fn build_abcd_vec(payload: &[u8]) -> Vec<u8> {
    let len_byte = (payload.len() + 2) as u8;
    let mut frame = Vec::with_capacity(3 + payload.len() + 2);
    frame.extend_from_slice(&FRAME_HEADER);
    frame.push(len_byte);
    frame.extend_from_slice(payload);
    let sum: u16 = frame.iter().fold(0u16, |acc, &b| acc.wrapping_add(b as u16));
    frame.push((sum >> 8) as u8);
    frame.push((sum & 0xFF) as u8);
    frame
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusFlags {
    pub rel: bool,
    pub hold: bool,
    pub min: bool,
    pub max: bool,
    pub hv_warning: bool,
    pub low_battery: bool,
    pub auto_range: bool,
    pub bar_neg: bool,
    pub peak_min: bool,
    pub peak_max: bool,
    pub ac_flag: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
pub enum MeasuredValue {
    Normal(f64),
    Overload,
    Blank,
    NcvLevel(u8),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Measurement {
    pub mode: Option<Mode>,
    pub mode_raw: u8,
    pub mode_name: String,
    pub mode_zh: String,
    pub range_raw: u8,
    pub range_label: String,
    pub unit: String,
    pub display_raw: String,
    pub value: MeasuredValue,
    pub bar_graph: u16,
    pub flags: StatusFlags,
    pub raw_payload: Vec<u8>,
}

impl Measurement {
    pub fn mode_label(&self, lang: Language) -> &str {
        match lang {
            Language::ZhCn => &self.mode_zh,
            Language::EnUs => &self.mode_name,
        }
    }

    /// 转换为基础欧姆值 (Ω)
    pub fn resistance_ohms(&self) -> Option<f64> {
        let mode = self.mode?;
        if !mode.is_resistance_mode() {
            return None;
        }
        let MeasuredValue::Normal(v) = self.value else {
            return None;
        };
        let mult = match self.unit.as_str() {
            "Ω" => 1.0,
            "kΩ" => 1_000.0,
            "MΩ" => 1_000_000.0,
            _ => 1.0,
        };
        Some(v * mult)
    }

    /// 转换为基础伏特值 (V)
    pub fn voltage_volts(&self) -> Option<f64> {
        let mode = self.mode?;
        if !mode.is_voltage_mode() {
            return None;
        }
        let MeasuredValue::Normal(v) = self.value else {
            return None;
        };
        let mult = match self.unit.as_str() {
            "mV" => 1e-3,
            "V" => 1.0,
            _ => 1.0,
        };
        Some(v * mult)
    }

    pub fn is_overload(&self) -> bool {
        matches!(self.value, MeasuredValue::Overload)
    }
}

/// 从缓冲区提取一条 `AB CD <len> <payload> <BE16 checksum>` 帧
pub fn extract_frame_abcd_be16(buf: &[u8]) -> Result<Option<(Vec<u8>, usize)>> {
    let Some(start) = buf.windows(FRAME_HEADER.len()).position(|w| w == FRAME_HEADER) else {
        return Ok(None);
    };
    let remaining = &buf[start..];
    if remaining.len() < 5 {
        return Ok(None);
    }
    let len_byte = remaining[2] as usize;
    if len_byte < 2 {
        return Err(Ut61Error::InvalidResponse(format!(
            "长度字节异常: {len_byte} < 2"
        )));
    }
    let frame_len = 3 + len_byte;
    let payload_len = len_byte - 2;
    if remaining.len() < frame_len {
        return Ok(None);
    }
    let frame = &remaining[..frame_len];
    let computed = frame[..frame_len - 2]
        .iter()
        .fold(0u16, |acc, &b| acc.wrapping_add(b as u16));
    let received = u16::from_be_bytes([frame[frame_len - 2], frame[frame_len - 1]]);
    if computed != received {
        return Err(Ut61Error::ChecksumMismatch {
            expected: received,
            actual: computed,
        });
    }
    let payload = frame[3..3 + payload_len].to_vec();
    Ok(Some((payload, start + frame_len)))
}

fn parse_display_value(mode: Option<Mode>, display_raw: &str) -> Result<MeasuredValue> {
    if display_raw == "  ---- " {
        return Ok(MeasuredValue::Blank);
    }
    let compact: String = display_raw.trim().chars().filter(|c| *c != ' ').collect();
    if compact.is_empty() || compact == "----" {
        return Ok(MeasuredValue::Blank);
    }
    if mode == Some(Mode::Ncv) {
        if compact == "EF" {
            return Ok(MeasuredValue::NcvLevel(0));
        }
        if compact.chars().all(|c| c == '-') {
            return Ok(MeasuredValue::NcvLevel(compact.len() as u8));
        }
    }
    let stripped_dots: String = compact.chars().filter(|&c| c != '.').collect();
    if stripped_dots.eq_ignore_ascii_case("OL") {
        return Ok(MeasuredValue::Overload);
    }
    let val = compact.parse::<f64>().map_err(|_| {
        Ut61Error::InvalidResponse(format!("无法解析显示数字: {display_raw:?}"))
    })?;
    Ok(MeasuredValue::Normal(val))
}

/// 解析 UT61E+ 14 字节测量载荷
pub fn parse_measurement_payload(payload: &[u8]) -> Result<Measurement> {
    if payload.len() < MEASUREMENT_PAYLOAD_LEN {
        return Err(Ut61Error::InvalidResponse(format!(
            "测量载荷长度不足: {} < {MEASUREMENT_PAYLOAD_LEN}",
            payload.len()
        )));
    }
    let mode_byte = payload[0];
    let mode = Mode::from_byte(mode_byte);
    let range_raw = payload[1] & 0x0F;
    let display_raw = String::from_utf8_lossy(&payload[2..9]).to_string();
    let bar_graph = (payload[9] as u16) * 10 + (payload[10] as u16);

    let flag1 = payload[11] & 0x0F;
    let flag2 = payload[12] & 0x0F;
    let flag3 = payload[13] & 0x0F;

    let flags = StatusFlags {
        rel: flag1 & 0x01 != 0,
        hold: flag1 & 0x02 != 0,
        min: flag1 & 0x04 != 0,
        max: flag1 & 0x08 != 0,
        hv_warning: flag2 & 0x01 != 0,
        low_battery: flag2 & 0x02 != 0,
        // flag2 bit2 为 MANUAL 标志（0 表示自动量程）
        auto_range: flag2 & 0x04 == 0,
        bar_neg: flag3 & 0x01 != 0,
        peak_min: flag3 & 0x02 != 0,
        peak_max: flag3 & 0x04 != 0,
        ac_flag: flag3 & 0x08 != 0,
    };

    let range_info = mode.and_then(|m| lookup_range(m, range_raw));
    let (range_label, unit) = range_info
        .map(|ri| (ri.label.to_string(), ri.unit.to_string()))
        .unwrap_or_default();

    let value = parse_display_value(mode, &display_raw)?;
    let (mode_name, mode_zh) = mode
        .map(|m| (m.en_name().to_string(), m.zh_name().to_string()))
        .unwrap_or_else(|| {
            let unknown = format!("未知模式({mode_byte:#04x})");
            (unknown.clone(), unknown)
        });

    Ok(Measurement {
        mode,
        mode_raw: mode_byte,
        mode_name,
        mode_zh,
        range_raw,
        range_label,
        unit,
        display_raw,
        value,
        bar_graph,
        flags,
        raw_payload: payload[..MEASUREMENT_PAYLOAD_LEN].to_vec(),
    })
}

pub fn is_ack_payload(payload: &[u8]) -> bool {
    payload == [0xFF, 0x00]
}

pub fn name_from_payload(payload: &[u8]) -> Option<String> {
    if (3..=20).contains(&payload.len()) && payload.iter().all(u8::is_ascii_graphic) {
        Some(String::from_utf8_lossy(payload).into_owned())
    } else {
        None
    }
}

/// UT61E+ 客户端，封装轮询读数、名称查询与按钮控制
pub struct Ut61eClient<T: Transport> {
    transport: T,
    rx_buf: Vec<u8>,
}

impl<T: Transport> Ut61eClient<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            rx_buf: Vec::with_capacity(128),
        }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    pub fn transport_name(&self) -> &str {
        self.transport.name()
    }

    /// 排空 HID 桥接芯片中可能残留的历史输入字节（尤其适用于不会自动清 RX 缓冲的 CH9329）
    pub fn discard_input(&mut self) -> Result<()> {
        self.rx_buf.clear();
        let deadline = Instant::now() + Duration::from_millis(300);
        let mut chunk = [0u8; 64];
        let mut empty = 0usize;
        while empty < 65 && Instant::now() < deadline {
            match self.transport.read_timeout(&mut chunk, 0)? {
                0 => empty += 1,
                _ => empty = 0,
            }
        }
        Ok(())
    }

    fn read_uart_bytes(&self, buf: &mut [u8], deadline: Instant) -> Result<usize> {
        for _ in 0..MAX_EMPTY_READS {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_default();
            let timeout_ms = i32::try_from(remaining.as_millis()).unwrap_or(i32::MAX);
            if timeout_ms == 0 {
                return Ok(0);
            }
            let n = self.transport.read_timeout(buf, timeout_ms)?;
            if n > 0 {
                return Ok(n);
            }
        }
        Ok(0)
    }

    fn read_raw_payload(&mut self) -> Result<Vec<u8>> {
        let deadline = Instant::now() + READ_TIMEOUT;
        for _ in 0..MAX_FRAMES_EXAMINED {
            match extract_frame_abcd_be16(&self.rx_buf) {
                Ok(Some((payload, consumed))) => {
                    self.rx_buf.drain(..consumed);
                    return Ok(payload);
                }
                Ok(None) => {
                    if self.rx_buf.len() >= MAX_RX_BUF {
                        self.rx_buf.clear();
                        return Err(Ut61Error::Timeout);
                    }
                    let mut tmp = [0u8; 64];
                    let n = self.read_uart_bytes(&mut tmp, deadline)?;
                    if n == 0 {
                        return Err(Ut61Error::Timeout);
                    }
                    self.rx_buf.extend_from_slice(&tmp[..n]);
                }
                Err(e) => {
                    self.rx_buf.clear();
                    return Err(e);
                }
            }
        }
        Err(Ut61Error::Timeout)
    }

    pub fn poll_measurement(&mut self) -> Result<Measurement> {
        self.transport.write(&Command::GetMeasurement.encode())?;
        for _ in 0..5 {
            let payload = self.read_raw_payload()?;
            if payload.len() >= MEASUREMENT_PAYLOAD_LEN && payload[0] & 0x80 == 0 {
                return parse_measurement_payload(&payload);
            }
        }
        Err(Ut61Error::Timeout)
    }

    pub fn get_name(&mut self) -> Result<Option<String>> {
        self.transport.write(&Command::GetName.encode())?;
        for _ in 0..3 {
            let payload = self.read_raw_payload()?;
            if let Some(name) = name_from_payload(&payload) {
                return Ok(Some(name));
            }
        }
        Ok(None)
    }

    pub fn send_command(&mut self, cmd: Command) -> Result<()> {
        self.transport.write(&cmd.encode())?;
        self.rx_buf.clear();
        let deadline = Instant::now() + PRESS_ACK_TIMEOUT;
        let mut seen: Vec<u8> = Vec::with_capacity(64 + ACK_FRAME.len());
        let mut tmp = [0u8; 64];
        loop {
            let n = self.read_uart_bytes(&mut tmp, deadline)?;
            if n == 0 {
                break;
            }
            seen.extend_from_slice(&tmp[..n]);
            if seen.windows(ACK_FRAME.len()).any(|w| w == ACK_FRAME) {
                break;
            }
            let keep_from = seen.len().saturating_sub(ACK_FRAME.len() - 1);
            seen.drain(..keep_from);
        }
        Ok(())
    }
}

/// 格式化欧姆值（用于界面与导出显示）
pub fn format_ohms(ohms: f64) -> String {
    let abs = ohms.abs();
    if abs >= 1_000_000.0 {
        format!("{:.3} MΩ", ohms / 1_000_000.0)
    } else if abs >= 1_000.0 {
        format!("{:.3} kΩ", ohms / 1_000.0)
    } else if abs >= 100.0 {
        format!("{:.2} Ω", ohms)
    } else {
        format!("{:.2} Ω", ohms)
    }
}

/// 格式化电压值（用于界面与导出显示）
pub fn format_volts(volts: f64) -> String {
    let abs = volts.abs();
    if abs > 0.0 && abs < 0.22 {
        format!("{:.2} mV", volts * 1_000.0)
    } else {
        format!("{:.4} V", volts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_bytes(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|h| u8::from_str_radix(h, 16).unwrap())
            .collect()
    }

    #[test]
    fn command_encoding_matches_spec() {
        assert_eq!(
            Command::GetMeasurement.encode(),
            [0xAB, 0xCD, 0x03, 0x5E, 0x01, 0xD9]
        );
        assert_eq!(
            Command::Hold.encode(),
            [0xAB, 0xCD, 0x03, 0x4A, 0x01, 0xC5]
        );
    }

    #[test]
    fn golden_ohm_82k_auto() {
        let payload = hex_bytes("06 33 20 20 38 30 2E 34 35 01 06 30 30 30");
        let m = parse_measurement_payload(&payload).unwrap();
        assert_eq!(m.mode, Some(Mode::Ohm));
        assert_eq!(m.range_label, "220kΩ");
        assert_eq!(m.unit, "kΩ");
        assert!(m.flags.auto_range);
        assert!(!m.flags.hold);
        assert!(!m.flags.rel);
        assert_eq!(m.bar_graph, 16);
        assert_eq!(m.resistance_ohms(), Some(80_450.0));
    }

    #[test]
    fn golden_ohm_220_overload() {
        let payload = hex_bytes("06 30 20 20 4F 4C 2E 20 20 04 04 30 34 30");
        let m = parse_measurement_payload(&payload).unwrap();
        assert_eq!(m.mode, Some(Mode::Ohm));
        assert_eq!(m.range_label, "220Ω");
        assert!(m.is_overload());
        assert!(!m.flags.auto_range);
    }

    #[test]
    fn golden_dcv_negative() {
        let payload = hex_bytes("02 30 2D 30 2E 35 31 33 37 01 00 30 30 31");
        let m = parse_measurement_payload(&payload).unwrap();
        assert_eq!(m.mode, Some(Mode::DcV));
        assert_eq!(m.range_label, "2.2V");
        assert!(m.flags.auto_range);
        assert_eq!(m.voltage_volts(), Some(-0.5137));
    }

    #[test]
    fn framing_handles_leading_garbage_and_bad_checksum() {
        let payload = hex_bytes("06 33 20 20 38 30 2E 34 35 01 06 30 30 30");
        let mut wire = vec![0x00, 0x11, 0xFF];
        wire.extend_from_slice(&build_abcd_vec(&payload));
        let (extracted, consumed) = extract_frame_abcd_be16(&wire).unwrap().unwrap();
        assert_eq!(extracted, payload);
        assert_eq!(consumed, wire.len());

        let mut bad = build_abcd_vec(&payload);
        let last = bad.len() - 1;
        bad[last] ^= 0x01;
        assert!(matches!(
            extract_frame_abcd_be16(&bad),
            Err(Ut61Error::ChecksumMismatch { .. })
        ));
    }
}
