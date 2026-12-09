use egui::Context;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;
use ut61e_core::Ut61Error;
use ut61e_core::dmm::{
    Command, Measurement, MockMeterState, MockTransport, Transport, UsbTransport, Ut61eClient,
};

#[derive(Debug)]
pub enum WorkerCmd {
    ConnectUsb,
    ConnectMock,
    Disconnect,
    SendCommand(Command),
    /// 触发 UT61E+ 自身蜂鸣器发声（调用无副作用的 GetName 0x5F）
    MeterBeep { count: u8, gap_ms: u64 },
    SetMockOhm(f64),
    SetMockOhmOverload,
    SetMockVolt(f64),
    Shutdown,
}

#[derive(Debug)]
pub enum WorkerEvent {
    Connected { is_mock: bool, label: String },
    Disconnected,
    Measurement(Measurement),
    CommandSent,
    CommandFailed(Ut61Error),
    Reconnecting(Ut61Error),
    ReconnectFailed(Ut61Error),
    ConnectFailed(Ut61Error),
}

pub struct MeterWorker {
    cmd_tx: Sender<WorkerCmd>,
    evt_rx: Receiver<WorkerEvent>,
}

enum ActiveClient {
    None,
    Usb(Ut61eClient<UsbTransport>),
    Mock(Ut61eClient<MockTransport>),
}

fn open_usb_client() -> Result<(Ut61eClient<UsbTransport>, String), Ut61Error> {
    let t = UsbTransport::open_first()?;
    let bridge = t.bridge_kind().name().to_string();
    let mut client = Ut61eClient::new(t);
    let _ = client.discard_input();
    let label = match client.get_name().ok().flatten() {
        Some(model) => format!("{model} ({bridge})"),
        None => client.transport_name().to_string(),
    };
    Ok((client, label))
}

impl MeterWorker {
    pub fn spawn(ctx: Context) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();

        thread::Builder::new()
            .name("ut61e-worker".into())
            .spawn(move || {
                let mock_state = MockMeterState::new();
                let mut active = ActiveClient::None;
                let mut consecutive_errors: u32 = 0;

                loop {
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        match cmd {
                            WorkerCmd::ConnectUsb => match open_usb_client() {
                                Ok((client, label)) => {
                                    consecutive_errors = 0;
                                    active = ActiveClient::Usb(client);
                                    let _ = evt_tx.send(WorkerEvent::Connected {
                                        is_mock: false,
                                        label,
                                    });
                                }
                                Err(err) => {
                                    active = ActiveClient::None;
                                    let _ = evt_tx.send(WorkerEvent::ConnectFailed(err));
                                }
                            },
                            WorkerCmd::ConnectMock => {
                                consecutive_errors = 0;
                                mock_state.set_ohm_overload();
                                let client = Ut61eClient::new(MockTransport::new(mock_state.clone()));
                                let label = client.transport().name().to_string();
                                active = ActiveClient::Mock(client);
                                let _ = evt_tx.send(WorkerEvent::Connected {
                                    is_mock: true,
                                    label,
                                });
                            }
                            WorkerCmd::Disconnect => {
                                consecutive_errors = 0;
                                active = ActiveClient::None;
                                let _ = evt_tx.send(WorkerEvent::Disconnected);
                            }
                            WorkerCmd::SendCommand(c) => {
                                let res = match &mut active {
                                    ActiveClient::Usb(client) => client.send_command(c),
                                    ActiveClient::Mock(client) => client.send_command(c),
                                    ActiveClient::None => Ok(()),
                                };
                                if let Err(e) = res {
                                    let _ = evt_tx.send(WorkerEvent::CommandFailed(e));
                                } else {
                                    let _ = evt_tx.send(WorkerEvent::CommandSent);
                                }
                            }
                            WorkerCmd::MeterBeep { count, gap_ms } => {
                                if let ActiveClient::Usb(client) = &mut active {
                                    for i in 0..count {
                                        let _ = client.get_name();
                                        if i + 1 < count && gap_ms > 0 {
                                            thread::sleep(Duration::from_millis(gap_ms));
                                        }
                                    }
                                }
                            }
                            WorkerCmd::SetMockOhm(ohms) => mock_state.set_ohm(ohms),
                            WorkerCmd::SetMockOhmOverload => mock_state.set_ohm_overload(),
                            WorkerCmd::SetMockVolt(v) => mock_state.set_dc_volt(v),
                            WorkerCmd::Shutdown => return,
                        }
                        ctx.request_repaint();
                    }

                    match &mut active {
                        ActiveClient::None => {
                            thread::sleep(Duration::from_millis(80));
                        }
                        ActiveClient::Usb(client) => {
                            match client.poll_measurement() {
                                Ok(m) => {
                                    consecutive_errors = 0;
                                    let _ = evt_tx.send(WorkerEvent::Measurement(m));
                                    ctx.request_repaint();
                                }
                                Err(e) => {
                                    consecutive_errors += 1;
                                    if consecutive_errors < 3 {
                                        let _ = client.discard_input();
                                        thread::sleep(Duration::from_millis(120));
                                        continue;
                                    }
                                    let _ = evt_tx.send(WorkerEvent::Reconnecting(e));
                                    ctx.request_repaint();
                                    match open_usb_client() {
                                        Ok((new_client, label)) => {
                                            consecutive_errors = 0;
                                            active = ActiveClient::Usb(new_client);
                                            let _ = evt_tx.send(WorkerEvent::Connected {
                                                is_mock: false,
                                                label,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = evt_tx.send(WorkerEvent::ReconnectFailed(err));
                                            ctx.request_repaint();
                                            thread::sleep(Duration::from_millis(1200));
                                            continue;
                                        }
                                    }
                                }
                            }
                            thread::sleep(Duration::from_millis(160));
                        }
                        ActiveClient::Mock(client) => {
                            if let Ok(m) = client.poll_measurement() {
                                let _ = evt_tx.send(WorkerEvent::Measurement(m));
                                ctx.request_repaint();
                            }
                            thread::sleep(Duration::from_millis(220));
                        }
                    }
                }
            })
            .expect("Failed to spawn UT61E+ background worker thread");

        Self { cmd_tx, evt_rx }
    }

    pub fn send(&self, cmd: WorkerCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn drain_events(&self) -> Vec<WorkerEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.evt_rx.try_recv() {
            out.push(ev);
        }
        out
    }
}
