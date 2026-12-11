//! A ZOYI ZT702S, ZT703S or ZT706S on OpenOSC, over its USB CDC port
//! (`docs/design/prusa-sdk-extension.md` part 16, plan `docs/design/openosc-meters.md` step 2).
//!
//! The wire is the firmware's (OpenOSC `545d809`, OpenOSC-ZT702S `ae858bb`, GPL-3.0; audit
//! `docs/audits/openosc.md`). How a client finds, opens and watches the port is zoyi_gui's
//! (`cfb0c0d`, MIT; `docs/notes/openosc-link.md`):
//!
//! - Found: the one port with VID:PID `0483:572A` (`mainwindow.cpp:74-75`; `autoConnect`,
//!   `:840-858`, takes it only when exactly one is listed), looked for every 1500 ms while there is
//!   none (`m_reTimer`, `:231`).
//! - Opened: 115200 8N1, no flow control (`scpiclient.cpp:512-516`), DTR on (`:525`), 200 ms
//!   (`:526`), then the input cleared (`afterDtr`, `:870`).
//! - Asked: each command with LF (`:1121`); an answer is read up to LF, a CR before it taken off
//!   (`:1263-1271`); 1500 ms per query on a serial link (`:509`). On open: `*IDN?`, `SYST:MODE?`,
//!   `SYST:CAP?`, in `onOpened`'s order (`mainwindow.cpp:1316-1332`).
//! - Watched: `SYST:MODE?` every 2000 ms (`m_modePoll`, `:505-510`, `:1334`). A failed query is the
//!   link lost (the port gone or silent, as `linkLost`), and the search starts again. A mode switch
//!   re-attaches the meter's USB (OpenOSC `data_actions.cpp:93`), so it is seen as gone and back.
//! - Commands and jobs are refused: step 2 sends nothing else.

use crate::{Event, Order, Port};
use maker_connect_protocol::{CommandDone, Identity, JobEnd, MachineState, Telemetry};
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub const VID: u16 = 0x0483;
pub const PID: u16 = 0x572A;
const BAUD: u32 = 115_200;
const DTR_SETTLE: Duration = Duration::from_millis(200);
const QUERY_TIMEOUT: Duration = Duration::from_millis(1500);
const SEARCH_EVERY: Duration = Duration::from_millis(1500);
const MODE_POLL: Duration = Duration::from_millis(2000);

/// What a command or a job gets.
pub const NO_COMMANDS: &str = "Not Implemented";

/// What the meter said of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meter {
    pub idn: String,
    pub mode: String,
    pub capabilities: String,
}

/// The port of a ZOYI meter on OpenOSC.
#[derive(Default)]
pub struct OpenOsc;

/// The one listed port of the meter, if exactly one is (`autoConnect`).
fn find() -> Option<String> {
    let ports: Vec<String> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            matches!(&p.port_type, serialport::SerialPortType::UsbPort(u) if u.vid == VID && u.pid == PID)
        })
        .map(|p| p.port_name)
        .collect();
    (ports.len() == 1).then(|| ports[0].clone())
}

fn open(name: &str) -> Result<Box<dyn serialport::SerialPort>, String> {
    let mut port = serialport::new(name, BAUD)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .timeout(QUERY_TIMEOUT)
        .open()
        .map_err(|e| format!("open {name}: {e}"))?;
    port.write_data_terminal_ready(true)
        .map_err(|e| format!("DTR {name}: {e}"))?;
    std::thread::sleep(DTR_SETTLE);
    port.clear(serialport::ClearBuffer::Input)
        .map_err(|e| format!("clear {name}: {e}"))?;
    Ok(port)
}

/// One query: `command` LF out, one line back (LF taken off, and a CR before it), within 1500 ms.
pub fn query(link: &mut (impl Read + Write + ?Sized), command: &str) -> Result<String, String> {
    link.write_all(format!("{command}\n").as_bytes())
        .and_then(|_| link.flush())
        .map_err(|e| format!("{command}: {e}"))?;
    let deadline = Instant::now() + QUERY_TIMEOUT;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if Instant::now() >= deadline {
            return Err(format!("{command}: no answer"));
        }
        match link.read(&mut byte) {
            Ok(0) => return Err(format!("{command}: closed")),
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                return Err(format!("{command}: no answer"));
            }
            Err(e) => return Err(format!("{command}: {e}")),
        }
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

/// The three queries of `onOpened`, in its order.
pub fn identify(link: &mut (impl Read + Write + ?Sized)) -> Result<Meter, String> {
    let idn = query(link, "*IDN?")?;
    let mode = query(link, "SYST:MODE?")?;
    let capabilities = query(link, "SYST:CAP?")?;
    Ok(Meter {
        idn,
        mode,
        capabilities,
    })
}

fn report(meter: &Meter) -> Telemetry {
    Telemetry {
        state: MachineState::Idle,
        identity: Some(Identity {
            idn: Some(meter.idn.clone()),
            scpi_capabilities: Some(meter.capabilities.clone()),
            instrument_mode: Some(meter.mode.clone()),
            ..Identity::default()
        }),
        ..Telemetry::default()
    }
}

fn problem(text: String) -> Telemetry {
    Telemetry {
        problem: Some(text),
        ..Telemetry::default()
    }
}

/// An order: a command or a job is refused; true when it is `Close`.
fn handle(order: Order, events: &Sender<Event>) -> bool {
    match order {
        Order::Close => return true,
        Order::Command { id, .. } => {
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: false,
                reason: Some(NO_COMMANDS.to_owned()),
                output: Vec::new(),
            }));
        }
        Order::Job { order, .. } | Order::SdJob { order, .. } => {
            let _ = events.send(Event::JobEnd(JobEnd {
                id: order.id,
                ok: false,
                stopped: false,
                reason: Some(NO_COMMANDS.to_owned()),
                restart_line: None,
            }));
        }
        Order::Control(_) | Order::Answer(_) => {}
    }
    false
}

/// Orders until `every` has passed; true when one was `Close` or the engine went away.
fn wait(orders: &Receiver<Order>, events: &Sender<Event>, every: Duration) -> bool {
    let until = Instant::now() + every;
    loop {
        match orders.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(order) => {
                if handle(order, events) {
                    return true;
                }
            }
            Err(RecvTimeoutError::Timeout) => return false,
            Err(RecvTimeoutError::Disconnected) => return true,
        }
    }
}

impl Port for OpenOsc {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let _ = events.send(Event::Gone);
        'search: loop {
            let Some(name) = find() else {
                let _ = events.send(Event::Telemetry(Box::new(problem(format!(
                    "no meter {VID:04x}:{PID:04x} (USB Remote on?)"
                )))));
                if wait(&orders, &events, SEARCH_EVERY) {
                    break 'search;
                }
                continue;
            };
            let mut link = match open(&name) {
                Ok(link) => link,
                Err(e) => {
                    let _ = events.send(Event::Telemetry(Box::new(problem(e))));
                    if wait(&orders, &events, SEARCH_EVERY) {
                        break 'search;
                    }
                    continue;
                }
            };
            let mut meter = match identify(link.as_mut()) {
                Ok(m) => m,
                Err(e) => {
                    let _ = events.send(Event::Telemetry(Box::new(problem(e))));
                    drop(link);
                    if wait(&orders, &events, SEARCH_EVERY) {
                        break 'search;
                    }
                    continue;
                }
            };
            let _ = events.send(Event::Telemetry(Box::new(report(&meter))));
            let _ = events.send(Event::Back);
            loop {
                if wait(&orders, &events, MODE_POLL) {
                    break 'search;
                }
                match query(link.as_mut(), "SYST:MODE?") {
                    Ok(mode) if mode != meter.mode => {
                        meter.mode = mode;
                        let _ = events.send(Event::Telemetry(Box::new(report(&meter))));
                    }
                    Ok(_) => {}
                    Err(e) => {
                        let _ = events.send(Event::Gone);
                        let _ = events.send(Event::Telemetry(Box::new(problem(e))));
                        continue 'search;
                    }
                }
            }
        }
        crate::fail_queued_commands(&orders, &events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meter that answers from a script: what it was sent, and the bytes it gives back.
    struct Fake {
        sent: Vec<u8>,
        answers: std::io::Cursor<Vec<u8>>,
    }
    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.answers.read(buf)?;
            if n == 0 {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            Ok(n)
        }
    }
    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.sent.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn fake(answers: &str) -> Fake {
        Fake {
            sent: Vec::new(),
            answers: std::io::Cursor::new(answers.as_bytes().to_vec()),
        }
    }

    // The firmware's own answers (scripts/openosc-audit/expected.json, ZT703S).
    const IDN: &str = "OpenOSC,DS1052,SERIAL,VERSION";
    const CAP: &str = "MODEL=ZT703S,FW=VERSION,CHAN=2,REC=524288,GEN=DAC,DMM=25000,INTL=SEL,PAR=1,UPL=1,INST=1,DATA=WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL,CAL=ZERO;GAIN;INT";

    #[test]
    fn the_three_queries_in_order_each_with_lf() {
        let mut link = fake(&format!("{IDN}\nSCOP\r\n{CAP}\n"));
        let meter = identify(&mut link).unwrap();
        assert_eq!(link.sent, b"*IDN?\nSYST:MODE?\nSYST:CAP?\n");
        assert_eq!(
            meter,
            Meter {
                idn: IDN.into(),
                mode: "SCOP".into(),
                capabilities: CAP.into()
            }
        );
    }

    #[test]
    fn no_answer_is_an_error() {
        let mut link = fake("OpenOSC");
        assert_eq!(query(&mut link, "*IDN?"), Err("*IDN?: no answer".into()));
    }

    #[test]
    fn identity_carries_the_three() {
        let t = report(&Meter {
            idn: IDN.into(),
            mode: "DMM".into(),
            capabilities: CAP.into(),
        });
        let i = t.identity.unwrap();
        assert_eq!(t.state, MachineState::Idle);
        assert_eq!(i.idn.as_deref(), Some(IDN));
        assert_eq!(i.instrument_mode.as_deref(), Some("DMM"));
        assert_eq!(i.scpi_capabilities.as_deref(), Some(CAP));
    }
}
