use crate::dmm::cp2110::{CP2110_PID, CP2110_VID, Cp2110Transport, HidDeviceInfo, Transport};
use crate::error::{Result, Ut61Error};
use hidapi::{HidApi, HidDevice};
use std::ffi::CString;

/// WCH CH9329 VID/PID（新款 UT-D09 数据线，如 UT61E+ / UT61B+ / UT161）
pub const CH9329_VID: u16 = 0x1A86;
pub const CH9329_PID: u16 = 0xE429;

/// WCH CH9325 VID/PID（部分 UNI-T 数据线）
pub const CH9325_VID: u16 = 0x1A86;
pub const CH9325_PID: u16 = 0xE008;

const CH9329_REPORT_SIZE: usize = 65;
const CH9329_MAX_PAYLOAD: usize = 63;

const CH9325_REPORT_DATA_SIZE: usize = 8;
const CH9325_MAX_PAYLOAD: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeKind {
    Cp2110,
    Ch9329,
    Ch9325,
}

impl BridgeKind {
    pub const ALL: &'static [BridgeKind] = &[
        BridgeKind::Cp2110,
        BridgeKind::Ch9329,
        BridgeKind::Ch9325,
    ];

    pub fn name(self) -> &'static str {
        match self {
            BridgeKind::Cp2110 => "CP2110",
            BridgeKind::Ch9329 => "CH9329",
            BridgeKind::Ch9325 => "CH9325",
        }
    }

    pub fn vid_pid(self) -> (u16, u16) {
        match self {
            BridgeKind::Cp2110 => (CP2110_VID, CP2110_PID),
            BridgeKind::Ch9329 => (CH9329_VID, CH9329_PID),
            BridgeKind::Ch9325 => (CH9325_VID, CH9325_PID),
        }
    }

    pub fn from_vid_pid(vid: u16, pid: u16) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.vid_pid() == (vid, pid))
    }
}

/// WCH CH9329 HID-to-UART 传输实现（严格对齐 dmm-tools）
pub struct Ch9329Transport {
    device: HidDevice,
    label: String,
}

impl Ch9329Transport {
    pub(crate) fn from_hid_device(device: HidDevice, label: String) -> Result<Self> {
        Ok(Self { device, label })
    }
}

pub(crate) fn ch9329_output_report(data: &[u8]) -> Result<[u8; CH9329_REPORT_SIZE]> {
    if data.len() > CH9329_MAX_PAYLOAD {
        return Err(Ut61Error::InvalidResponse(format!(
            "CH9329 单次写入超过最大长度 {CH9329_MAX_PAYLOAD}: {}",
            data.len()
        )));
    }
    let mut report = [0u8; CH9329_REPORT_SIZE];
    report[0] = 0x00;
    report[1] = data.len() as u8;
    report[2..2 + data.len()].copy_from_slice(data);
    Ok(report)
}

pub(crate) fn ch9329_rx_payload(report: &[u8]) -> &[u8] {
    let (payload_len, payload_start) = if report.len() >= 2 && report[0] == 0x00 {
        (report[1] as usize, 2)
    } else if !report.is_empty() {
        (report[0] as usize, 1)
    } else {
        return &[];
    };
    let available = report.len().saturating_sub(payload_start);
    &report[payload_start..payload_start + payload_len.min(available)]
}

impl Transport for Ch9329Transport {
    fn write(&self, data: &[u8]) -> Result<()> {
        let report = ch9329_output_report(data)?;
        self.device.write(&report)?;
        Ok(())
    }

    fn read_timeout(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        let mut raw = [0u8; CH9329_REPORT_SIZE];
        let n = self.device.read_timeout(&mut raw, timeout_ms)?;
        if n == 0 {
            return Ok(0);
        }
        let payload = ch9329_rx_payload(&raw[..n]);
        let actual = payload.len().min(buf.len());
        buf[..actual].copy_from_slice(&payload[..actual]);
        Ok(actual)
    }

    fn name(&self) -> &str {
        &self.label
    }
}

/// WCH CH9325 HID-to-UART 传输实现（对齐 dmm-tools）
pub struct Ch9325Transport {
    device: HidDevice,
    label: String,
}

impl Ch9325Transport {
    pub(crate) fn from_hid_device(device: HidDevice, label: String) -> Result<Self> {
        // 配置 9600 波特率 + 8N1
        let report = ch9325_baud_report(9600);
        device.send_feature_report(&report)?;
        Ok(Self { device, label })
    }
}

pub(crate) fn ch9325_baud_report(baud: u32) -> [u8; 10] {
    let mut report = [0u8; 10];
    report[1..5].copy_from_slice(&baud.to_le_bytes());
    report[5] = 0x03;
    report
}

pub(crate) fn ch9325_rx_payload(raw: &[u8], n: usize) -> Option<(usize, usize)> {
    let (header, start) = match raw.first() {
        Some(0x00) if n >= 2 && raw[1] >= 0xF0 => (raw[1], 2),
        Some(&b) if b >= 0xF0 => (b, 1),
        _ => return None,
    };
    let len = ((header & 0x0F) as usize).min(n.saturating_sub(start));
    Some((start, len))
}

impl Transport for Ch9325Transport {
    fn write(&self, data: &[u8]) -> Result<()> {
        for chunk in data.chunks(CH9325_MAX_PAYLOAD) {
            let mut report = [0u8; CH9325_REPORT_DATA_SIZE + 1];
            report[0] = 0x00;
            report[1] = chunk.len() as u8;
            report[2..2 + chunk.len()].copy_from_slice(chunk);
            self.device.write(&report)?;
        }
        Ok(())
    }

    fn read_timeout(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        let mut raw = [0u8; CH9325_REPORT_DATA_SIZE + 1];
        let n = self.device.read_timeout(&mut raw, timeout_ms)?;
        if n == 0 {
            return Ok(0);
        }
        let Some((start, len)) = ch9325_rx_payload(&raw, n) else {
            return Ok(0);
        };
        if len == 0 {
            return Ok(0);
        }
        let actual = len.min(buf.len());
        buf[..actual].copy_from_slice(&raw[start..start + actual]);
        Ok(actual)
    }

    fn name(&self) -> &str {
        &self.label
    }
}

/// 统一 USB HID 传输枚举，自动兼容 CP2110 / CH9329 / CH9325
pub enum UsbTransport {
    Cp2110(Cp2110Transport),
    Ch9329(Ch9329Transport),
    Ch9325(Ch9325Transport),
}

impl UsbTransport {
    pub fn bridge_kind(&self) -> BridgeKind {
        match self {
            UsbTransport::Cp2110(_) => BridgeKind::Cp2110,
            UsbTransport::Ch9329(_) => BridgeKind::Ch9329,
            UsbTransport::Ch9325(_) => BridgeKind::Ch9325,
        }
    }

    fn init_bridge(kind: BridgeKind, device: HidDevice, serial: Option<&str>) -> Result<Self> {
        let label = match serial.filter(|s| !s.is_empty()) {
            Some(s) => format!("{} ({s})", kind.name()),
            None => kind.name().to_string(),
        };
        match kind {
            BridgeKind::Cp2110 => Ok(Self::Cp2110(Cp2110Transport::from_hid_device(device, label)?)),
            BridgeKind::Ch9329 => Ok(Self::Ch9329(Ch9329Transport::from_hid_device(device, label)?)),
            BridgeKind::Ch9325 => Ok(Self::Ch9325(Ch9325Transport::from_hid_device(device, label)?)),
        }
    }

    /// 按 CP2110 -> CH9329 -> CH9325 顺序尝试连接第一台可用的万用表 USB 线
    /// 最多重试 3 次以缓解 Windows HID 重新枚举或句柄释放延迟导致的偶发“找不到表”
    pub fn open_first() -> Result<Self> {
        let mut last_err = Ut61Error::DeviceNotFound;
        for attempt in 0..3 {
            match Self::try_open_first_once() {
                Ok(t) => return Ok(t),
                Err(e) => {
                    last_err = e;
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(150));
                    }
                }
            }
        }
        Err(last_err)
    }

    fn try_open_first_once() -> Result<Self> {
        let api = HidApi::new()?;
        let mut detected_busy: Option<(BridgeKind, String)> = None;

        for &kind in BridgeKind::ALL {
            let (vid, pid) = kind.vid_pid();
            let mut matching: Vec<_> = api
                .device_list()
                .filter(|d| d.vendor_id() == vid && d.product_id() == pid)
                .collect();
            if matching.is_empty() {
                continue;
            }

            // 优先打开厂商自定义 Usage Page (>= 0xFF00) 的 HID 接口集合，避免打开非串口集合
            matching.sort_by_key(|d| if d.usage_page() >= 0xFF00 { 0u8 } else { 1u8 });

            for dev_info in &matching {
                match dev_info.open_device(&api) {
                    Ok(dev) => {
                        return Self::init_bridge(kind, dev, dev_info.serial_number());
                    }
                    Err(e) => {
                        detected_busy = Some((kind, e.to_string()));
                    }
                }
            }

            if let Ok(dev) = api.open(vid, pid) {
                let serial = dev.get_serial_number_string().ok().flatten();
                return Self::init_bridge(kind, dev, serial.as_deref());
            }
        }

        if let Some((kind, reason)) = detected_busy {
            return Err(Ut61Error::DeviceBusy {
                bridge: kind.name().to_string(),
                reason,
            });
        }
        Err(Ut61Error::DeviceNotFound)
    }

    /// 按序列号打开设备（依次匹配已知桥接芯片）
    pub fn open_by_serial(serial: &str) -> Result<Self> {
        let api = HidApi::new()?;
        for &kind in BridgeKind::ALL {
            let (vid, pid) = kind.vid_pid();
            if let Ok(dev) = api.open_serial(vid, pid, serial) {
                return Self::init_bridge(kind, dev, Some(serial));
            }
        }
        Err(Ut61Error::DeviceNotFound)
    }

    /// 按系统 HID 路径打开设备
    pub fn open_by_path(path: &str) -> Result<Self> {
        let api = HidApi::new()?;
        let dev_info = api
            .device_list()
            .find(|d| d.path().to_string_lossy() == path)
            .ok_or(Ut61Error::DeviceNotFound)?;
        let kind = BridgeKind::from_vid_pid(dev_info.vendor_id(), dev_info.product_id())
            .ok_or_else(|| {
                Ut61Error::InvalidConfig(format!(
                    "设备 {:#06x}:{:#06x} 不是已知的 UT61E+ USB 桥接芯片",
                    dev_info.vendor_id(),
                    dev_info.product_id()
                ))
            })?;
        let c_path = CString::new(path)
            .map_err(|_| Ut61Error::InvalidConfig(format!("无效设备路径: {path}")))?;
        let dev = api.open_path(&c_path)?;
        Self::init_bridge(kind, dev, dev_info.serial_number())
    }
}

impl Transport for UsbTransport {
    fn write(&self, data: &[u8]) -> Result<()> {
        match self {
            UsbTransport::Cp2110(t) => t.write(data),
            UsbTransport::Ch9329(t) => t.write(data),
            UsbTransport::Ch9325(t) => t.write(data),
        }
    }

    fn read_timeout(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        match self {
            UsbTransport::Cp2110(t) => t.read_timeout(buf, timeout_ms),
            UsbTransport::Ch9329(t) => t.read_timeout(buf, timeout_ms),
            UsbTransport::Ch9325(t) => t.read_timeout(buf, timeout_ms),
        }
    }

    fn name(&self) -> &str {
        match self {
            UsbTransport::Cp2110(t) => t.name(),
            UsbTransport::Ch9329(t) => t.name(),
            UsbTransport::Ch9325(t) => t.name(),
        }
    }
}

/// 枚举系统中所有已知桥接设备（或 `include_all = true` 时列出全部 HID 设备便于排查）
pub fn list_usb_devices(include_all: bool) -> Result<Vec<HidDeviceInfo>> {
    let api = HidApi::new()?;
    let mut result = Vec::new();
    for dev in api.device_list() {
        let kind = BridgeKind::from_vid_pid(dev.vendor_id(), dev.product_id());
        if !include_all && kind.is_none() {
            continue;
        }
        result.push(HidDeviceInfo {
            path: dev.path().to_string_lossy().into_owned(),
            serial: dev.serial_number().map(|s| s.to_string()),
            manufacturer: dev.manufacturer_string().map(|s| s.to_string()),
            product: dev.product_string().map(|s| s.to_string()),
            vid: dev.vendor_id(),
            pid: dev.product_id(),
            bridge: kind.map(|k| k.name().to_string()),
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ch9329_tx_and_rx_framing() {
        let cmd = [0xAB, 0xCD, 0x03, 0x5E, 0x01, 0xD9];
        let report = ch9329_output_report(&cmd).unwrap();
        assert_eq!(report[0], 0x00);
        assert_eq!(report[1], 6);
        assert_eq!(&report[2..8], &cmd);
        assert!(report[8..].iter().all(|&b| b == 0));

        // 带 report ID 的响应（Linux 等）
        assert_eq!(ch9329_rx_payload(&[0x00, 3, 0xAB, 0xCD, 0x03]), &[0xAB, 0xCD, 0x03]);
        // 剥离 report ID 0x00 的响应（Windows 等）
        assert_eq!(ch9329_rx_payload(&[3, 0xAB, 0xCD, 0x03]), &[0xAB, 0xCD, 0x03]);
        // 空报告
        assert!(ch9329_rx_payload(&[0x00, 0]).is_empty());
        assert!(ch9329_rx_payload(&[]).is_empty());
    }

    #[test]
    fn ch9325_tx_and_rx_framing() {
        let report = ch9325_baud_report(9600);
        assert_eq!(u32::from_le_bytes([report[1], report[2], report[3], report[4]]), 9600);
        assert_eq!(report[5], 0x03);

        let raw_win = [0xF2, 0x35, 0x41, 0, 0, 0, 0, 0];
        let (s, l) = ch9325_rx_payload(&raw_win, 8).unwrap();
        assert_eq!(&raw_win[s..s + l], &[0x35, 0x41]);

        let raw_id = [0x00, 0xF3, 0xAC, 0x05, 0x12, 0, 0, 0, 0];
        let (s2, l2) = ch9325_rx_payload(&raw_id, 9).unwrap();
        assert_eq!(&raw_id[s2..s2 + l2], &[0xAC, 0x05, 0x12]);
    }

    #[test]
    fn bridge_lookup_covers_cp2110_ch9329_ch9325() {
        assert_eq!(BridgeKind::from_vid_pid(0x10C4, 0xEA80), Some(BridgeKind::Cp2110));
        assert_eq!(BridgeKind::from_vid_pid(0x1A86, 0xE429), Some(BridgeKind::Ch9329));
        assert_eq!(BridgeKind::from_vid_pid(0x1A86, 0xE008), Some(BridgeKind::Ch9325));
        assert_eq!(BridgeKind::from_vid_pid(0x1234, 0x5678), None);
    }
}
