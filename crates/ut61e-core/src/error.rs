use crate::i18n::Language;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Ut61Error>;

#[derive(Debug, Error)]
pub enum Ut61Error {
    #[error("USB HID 通信错误: {0}")]
    Hid(#[from] hidapi::HidError),

    #[error("未找到 UT61E+ 设备 (已检查 CP2110 10C4:EA80 / CH9329 1A86:E429 / CH9325 1A86:E008)，请检查 USB 线连接并长按万用表 USB 键开启通讯（或运行 ut61e-cli devices --all 排查）")]
    DeviceNotFound,

    #[error("检测到 {bridge} 设备但无法打开（可能正被 dmm-tools 等其他软件占用）: {reason}")]
    DeviceBusy { bridge: String, reason: String },

    #[error("读取万用表超时，请确认万用表已开启且长按 USB 键启动数据传输")]
    Timeout,

    #[error("协议校验和错误: 期望 {expected:#06x}, 实际 {actual:#06x}")]
    ChecksumMismatch { expected: u16, actual: u16 },

    #[error("无效的协议响应: {0}")]
    InvalidResponse(String),

    #[error("不支持的命令: {0}")]
    UnsupportedCommand(String),

    #[error("校准失败: {0}")]
    CalibrationError(String),

    #[error("配置或参数错误: {0}")]
    InvalidConfig(String),

    #[error("文件读写错误: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON 序列化/解析错误: {0}")]
    Json(#[from] serde_json::Error),

    #[error("CSV 导出错误: {0}")]
    Csv(#[from] csv::Error),
}

impl Ut61Error {
    pub fn message(&self, lang: Language) -> String {
        match lang {
            Language::ZhCn => self.to_string(),
            Language::EnUs => match self {
                Ut61Error::Hid(e) => format!("USB HID communication error: {e}"),
                Ut61Error::DeviceNotFound => "UT61E+ not found (checked CP2110 10C4:EA80, CH9329 1A86:E429, CH9325 1A86:E008). Check USB cable and long-press USB on meter (or run `ut61e-cli devices --all`).".into(),
                Ut61Error::DeviceBusy { bridge, reason } => format!("Detected {bridge} device but failed to open (possibly busy in another app like dmm-tools): {reason}"),
                Ut61Error::Timeout => "Meter read timed out. Ensure meter is powered on and USB streaming is enabled (long-press USB button).".into(),
                Ut61Error::ChecksumMismatch { expected, actual } => format!("Protocol checksum mismatch: expected {expected:#06x}, got {actual:#06x}"),
                Ut61Error::InvalidResponse(s) => format!("Invalid protocol response: {s}"),
                Ut61Error::UnsupportedCommand(s) => format!("Unsupported command: {s}"),
                Ut61Error::CalibrationError(s) => format!("Calibration error: {s}"),
                Ut61Error::InvalidConfig(s) => format!("Invalid config/argument: {s}"),
                Ut61Error::Io(e) => format!("File I/O error: {e}"),
                Ut61Error::Json(e) => format!("JSON error: {e}"),
                Ut61Error::Csv(e) => format!("CSV export error: {e}"),
            },
        }
    }
}
