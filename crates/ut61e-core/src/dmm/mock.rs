use crate::dmm::cp2110::Transport;
use crate::dmm::protocol::{
    FRAME_HEADER, Mode, build_abcd_vec, extract_frame_abcd_be16,
};
use crate::error::Result;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub enum MockReadingKind {
    Normal(f64),
    Overload,
}

#[derive(Debug, Clone)]
pub struct MockScriptStep {
    pub mode: Mode,
    pub reading: MockReadingKind,
    pub repeat: usize,
}

#[derive(Debug, Clone)]
pub struct MockInner {
    pub mode: Mode,
    pub reading: MockReadingKind,
    pub rel: bool,
    pub hold: bool,
    pub script: VecDeque<MockScriptStep>,
    pub tx_queue: VecDeque<Vec<u8>>,
}

impl Default for MockInner {
    fn default() -> Self {
        Self {
            mode: Mode::Ohm,
            reading: MockReadingKind::Overload,
            rel: false,
            hold: false,
            script: VecDeque::new(),
            tx_queue: VecDeque::new(),
        }
    }
}

/// 线程安全的模拟万用表状态控制器
#[derive(Debug, Clone, Default)]
pub struct MockMeterState {
    inner: Arc<Mutex<MockInner>>,
}

impl MockMeterState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_ohm(&self, ohms: f64) {
        let mut g = self.inner.lock().unwrap();
        g.mode = Mode::Ohm;
        g.reading = MockReadingKind::Normal(ohms);
    }

    pub fn set_ohm_overload(&self) {
        let mut g = self.inner.lock().unwrap();
        g.mode = Mode::Ohm;
        g.reading = MockReadingKind::Overload;
    }

    pub fn set_dc_volt(&self, volts: f64) {
        let mut g = self.inner.lock().unwrap();
        g.mode = Mode::DcV;
        g.reading = MockReadingKind::Normal(volts);
    }

    pub fn set_script(&self, steps: Vec<MockScriptStep>) {
        let mut g = self.inner.lock().unwrap();
        g.script = steps.into_iter().collect();
    }

    pub fn snapshot_mode(&self) -> Mode {
        self.inner.lock().unwrap().mode
    }

    fn next_reading(&self) -> (Mode, MockReadingKind, bool, bool) {
        let mut g = self.inner.lock().unwrap();
        let rel = g.rel;
        let hold = g.hold;
        if let Some(front) = g.script.front_mut() {
            let res = (front.mode, front.reading.clone(), rel, hold);
            if front.repeat <= 1 {
                g.script.pop_front();
            } else {
                front.repeat -= 1;
            }
            return res;
        }
        (g.mode, g.reading.clone(), rel, hold)
    }

    fn handle_command(&self, cmd_byte: u8) {
        let mut g = self.inner.lock().unwrap();
        match cmd_byte {
            0x5E => {
                // GetMeasurement
                drop(g);
                let (mode, reading, rel, hold) = self.next_reading();
                let frame = encode_mock_measurement(mode, &reading, rel, hold);
                self.inner.lock().unwrap().tx_queue.push_back(frame);
            }
            0x5F => {
                // GetName: ack + "UT61E+"
                g.tx_queue.push_back(build_abcd_vec(&[0xFF, 0x00]));
                g.tx_queue.push_back(build_abcd_vec(b"UT61E+"));
            }
            0x48 => {
                g.rel = !g.rel;
                g.tx_queue.push_back(build_abcd_vec(&[0xFF, 0x00]));
            }
            0x4A => {
                g.hold = !g.hold;
                g.tx_queue.push_back(build_abcd_vec(&[0xFF, 0x00]));
            }
            _ => {
                g.tx_queue.push_back(build_abcd_vec(&[0xFF, 0x00]));
            }
        }
    }
}

pub struct MockTransport {
    state: MockMeterState,
}

impl MockTransport {
    pub fn new(state: MockMeterState) -> Self {
        Self { state }
    }
}

impl Transport for MockTransport {
    fn write(&self, data: &[u8]) -> Result<()> {
        if data.len() >= 6 && data[0..2] == FRAME_HEADER {
            if let Ok(Some((payload, _))) = extract_frame_abcd_be16(data) {
                if let Some(&cmd) = payload.first() {
                    self.state.handle_command(cmd);
                }
            }
        }
        Ok(())
    }

    fn read_timeout(&self, buf: &mut [u8], _timeout_ms: i32) -> Result<usize> {
        let mut g = self.state.inner.lock().unwrap();
        let Some(front) = g.tx_queue.front_mut() else {
            return Ok(0);
        };
        let n = front.len().min(buf.len());
        buf[..n].copy_from_slice(&front[..n]);
        if n == front.len() {
            g.tx_queue.pop_front();
        } else {
            front.drain(..n);
        }
        Ok(n)
    }

    fn name(&self) -> &str {
        "模拟万用表 (UT61E+ Mock)"
    }
}

/// 将给定物理量（欧姆或伏特）编码为真实的 UT61E+ 19 字节协议帧
pub fn encode_mock_measurement(
    mode: Mode,
    reading: &MockReadingKind,
    rel: bool,
    hold: bool,
) -> Vec<u8> {
    let (range_nibble, disp_str): (u8, String) = match (mode, reading) {
        (Mode::Ohm, MockReadingKind::Overload) => (0x06, "  OL.  ".to_string()),
        (Mode::Ohm, MockReadingKind::Normal(ohms)) => {
            if *ohms < 220.0 {
                (0x00, format!("{:>7.2}", ohms))
            } else if *ohms < 2_200.0 {
                (0x01, format!("{:>7.4}", ohms / 1_000.0))
            } else if *ohms < 22_000.0 {
                (0x02, format!("{:>7.3}", ohms / 1_000.0))
            } else if *ohms < 220_000.0 {
                (0x03, format!("{:>7.2}", ohms / 1_000.0))
            } else if *ohms < 2_200_000.0 {
                (0x04, format!("{:>7.4}", ohms / 1_000_000.0))
            } else if *ohms < 22_000_000.0 {
                (0x05, format!("{:>7.3}", ohms / 1_000_000.0))
            } else {
                (0x06, format!("{:>7.2}", ohms / 1_000_000.0))
            }
        }
        (Mode::Continuity, MockReadingKind::Overload) => (0x00, "  OL.  ".to_string()),
        (Mode::Continuity, MockReadingKind::Normal(ohms)) => (0x00, format!("{:>7.2}", ohms)),
        (Mode::DcV | Mode::AcV, MockReadingKind::Overload) => (0x03, "  OL.  ".to_string()),
        (Mode::DcV | Mode::AcV, MockReadingKind::Normal(volts)) => {
            let abs = volts.abs();
            if abs < 2.2 {
                (0x00, format!("{:>7.4}", volts))
            } else if abs < 22.0 {
                (0x01, format!("{:>7.3}", volts))
            } else if abs < 220.0 {
                (0x02, format!("{:>7.2}", volts))
            } else {
                (0x03, format!("{:>7.1}", volts))
            }
        }
        (Mode::DcMv | Mode::AcMv, MockReadingKind::Normal(volts)) => {
            (0x00, format!("{:>7.2}", volts * 1_000.0))
        }
        (_, MockReadingKind::Overload) => (0x00, "  OL.  ".to_string()),
        (_, MockReadingKind::Normal(v)) => (0x00, format!("{:>7.3}", v)),
    };

    let mut disp = [b' '; 7];
    let bytes = disp_str.as_bytes();
    let copy_len = bytes.len().min(7);
    disp[7 - copy_len..].copy_from_slice(&bytes[bytes.len() - copy_len..]);

    let mut flag1 = 0u8;
    if rel {
        flag1 |= 0x01;
    }
    if hold {
        flag1 |= 0x02;
    }

    let payload = [
        mode as u8,
        0x30 | (range_nibble & 0x0F),
        disp[0],
        disp[1],
        disp[2],
        disp[3],
        disp[4],
        disp[5],
        disp[6],
        0x00,
        0x05,
        0x30 | flag1,
        0x30,
        0x30,
    ];
    build_abcd_vec(&payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dmm::protocol::Ut61eClient;

    #[test]
    fn mock_roundtrip_ohm_and_dcv() {
        let state = MockMeterState::new();
        state.set_ohm(4_712.0);
        let mut client = Ut61eClient::new(MockTransport::new(state.clone()));
        assert_eq!(client.get_name().unwrap().as_deref(), Some("UT61E+"));
        let m = client.poll_measurement().unwrap();
        assert_eq!(m.mode, Some(Mode::Ohm));
        assert!((m.resistance_ohms().unwrap() - 4_712.0).abs() < 2.0);

        state.set_dc_volt(3.302);
        let m2 = client.poll_measurement().unwrap();
        assert_eq!(m2.mode, Some(Mode::DcV));
        assert!((m2.voltage_volts().unwrap() - 3.302).abs() < 0.002);
    }
}
