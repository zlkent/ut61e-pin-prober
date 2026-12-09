use crate::error::{Result, Ut61Error};
use hidapi::{HidApi, HidDevice};
use serde::Serialize;

/// Silicon Labs CP2110 VID
pub const CP2110_VID: u16 = 0x10C4;
/// Silicon Labs CP2110 stock PID used by UNI-T UT61E+ optical USB cable
pub const CP2110_PID: u16 = 0xEA80;
/// AN434 §6.1: Maximum payload bytes in a single interrupt HID report
pub const MAX_REPORT_PAYLOAD: usize = 63;

/// 抽象传输层，方便对接真实 CP2110 USB HID 或测试用模拟传输层
pub trait Transport: Send {
    fn write(&self, data: &[u8]) -> Result<()>;
    fn read_timeout(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize>;
    fn name(&self) -> &str;
}

/// 已发现的 USB HID 设备信息
#[derive(Debug, Clone, Serialize)]
pub struct HidDeviceInfo {
    pub path: String,
    pub serial: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub vid: u16,
    pub pid: u16,
    pub bridge: Option<String>,
}

/// 枚举系统中所有连接的 CP2110 (UT61E+ USB 线) 设备
pub fn list_cp2110_devices() -> Result<Vec<HidDeviceInfo>> {
    let api = HidApi::new()?;
    let mut result = Vec::new();
    for dev in api.device_list() {
        if dev.vendor_id() == CP2110_VID && dev.product_id() == CP2110_PID {
            result.push(HidDeviceInfo {
                path: dev.path().to_string_lossy().into_owned(),
                serial: dev.serial_number().map(|s| s.to_string()),
                manufacturer: dev.manufacturer_string().map(|s| s.to_string()),
                product: dev.product_string().map(|s| s.to_string()),
                vid: dev.vendor_id(),
                pid: dev.product_id(),
                bridge: Some("CP2110".to_string()),
            });
        }
    }
    Ok(result)
}

/// Silicon Labs CP2110 HID-to-UART 传输实现（参考 dmm-tools）
pub struct Cp2110Transport {
    device: HidDevice,
    label: String,
}

impl Cp2110Transport {
    /// 打开第一个找到的 CP2110 设备并初始化为 9600 8N1
    pub fn open_first() -> Result<Self> {
        let api = HidApi::new()?;
        let dev_info = api
            .device_list()
            .find(|d| d.vendor_id() == CP2110_VID && d.product_id() == CP2110_PID)
            .ok_or(Ut61Error::DeviceNotFound)?;
        let label = dev_info
            .serial_number()
            .map(|s| format!("CP2110 ({s})"))
            .unwrap_or_else(|| "CP2110 USB".to_string());
        let device = dev_info.open_device(&api)?;
        Self::init_device(device, label)
    }

    /// 按序列号打开指定 CP2110 设备
    pub fn open_by_serial(serial: &str) -> Result<Self> {
        let api = HidApi::new()?;
        let device = api
            .open_serial(CP2110_VID, CP2110_PID, serial)
            .map_err(|_| Ut61Error::DeviceNotFound)?;
        Self::init_device(device, format!("CP2110 ({serial})"))
    }

    /// 按系统 HID 路径打开指定 CP2110 设备
    pub fn open_by_path(path: &str) -> Result<Self> {
        let api = HidApi::new()?;
        let c_path = std::ffi::CString::new(path)
            .map_err(|_| Ut61Error::InvalidConfig(format!("无效设备路径: {path}")))?;
        let device = api.open_path(&c_path)?;
        Self::init_device(device, format!("CP2110 ({path})"))
    }

    pub(crate) fn from_hid_device(device: HidDevice, label: String) -> Result<Self> {
        Self::init_device(device, label)
    }

    fn init_device(device: HidDevice, label: String) -> Result<Self> {
        // 1. Enable UART (AN434 Report 0x41)
        device.send_feature_report(&[0x41, 0x01])?;
        // 2. Configure 9600 baud, 8N1, no parity, no flow control (AN434 Report 0x50)
        device.send_feature_report(&[0x50, 0x00, 0x00, 0x25, 0x80, 0x00, 0x00, 0x03, 0x00])?;
        // 3. Purge RX FIFO (AN434 Report 0x43, 0x02 = RX only)
        device.send_feature_report(&[0x43, 0x02])?;
        Ok(Self { device, label })
    }
}

pub(crate) fn encode_output_report(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > MAX_REPORT_PAYLOAD {
        return Err(Ut61Error::InvalidResponse(format!(
            "单次 HID 写入超过最大长度 {MAX_REPORT_PAYLOAD}: {}",
            data.len()
        )));
    }
    let mut report = Vec::with_capacity(data.len() + 1);
    report.push(data.len() as u8);
    report.extend_from_slice(data);
    Ok(report)
}

pub(crate) fn decode_input_report(raw: &[u8], n: usize) -> &[u8] {
    match &raw[..n.min(raw.len())] {
        [len, payload @ ..] => &payload[..(*len as usize).min(payload.len())],
        [] => &[],
    }
}

impl Transport for Cp2110Transport {
    fn write(&self, data: &[u8]) -> Result<()> {
        let report = encode_output_report(data)?;
        self.device.write(&report)?;
        Ok(())
    }

    fn read_timeout(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        let mut raw = [0u8; MAX_REPORT_PAYLOAD + 1];
        let n = self.device.read_timeout(&mut raw, timeout_ms)?;
        if n == 0 {
            return Ok(0);
        }
        let payload = decode_input_report(&raw, n);
        let actual = payload.len().min(buf.len());
        buf[..actual].copy_from_slice(&payload[..actual]);
        Ok(actual)
    }

    fn name(&self) -> &str {
        &self.label
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_report_format() {
        assert_eq!(encode_output_report(&[0xAB, 0xCD]).unwrap(), vec![2, 0xAB, 0xCD]);
        assert!(encode_output_report(&[0x5A; MAX_REPORT_PAYLOAD + 1]).is_err());
    }

    #[test]
    fn input_report_clamping() {
        assert_eq!(decode_input_report(&[3, 0xAB, 0xCD, 0x03, 0x99], 5), &[0xAB, 0xCD, 0x03]);
        assert_eq!(decode_input_report(&[63, 0xAB], 2), &[0xAB]);
        assert!(decode_input_report(&[0], 1).is_empty());
        assert!(decode_input_report(&[63, 0xAB], 0).is_empty());
    }
}
