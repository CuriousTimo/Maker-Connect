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
//! - Commands and jobs are refused. The scope's waveforms while somebody watches: `scope.rs` (step 6).

mod scope;
pub use scope::VIEWERS;

use crate::{Event, Order, Port};
use maker_connect_protocol::{
    Action, CommandDone, Identity, JobEnd, MachineState, OpenOscReading, Telemetry,
};
use serde_json::Value;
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
/// The DMM panel's timer (`dmmpanel.cpp:268`).
const DMM_POLL: Duration = Duration::from_millis(250);
/// `SYST:MODE` written, the link closed after (`scpiclient.cpp:1494`).
const MODE_CLOSE: Duration = Duration::from_millis(300);

/// While the scope is shown and nobody watches: how often the port looks whether somebody does
/// (ours, not on the wire).
const WATCH_CHECK: Duration = Duration::from_millis(250);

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

/// What the agent last read of the DMM and generator pages, and what zoyi_gui keeps beside it.
#[derive(Default)]
struct Pages {
    reading: OpenOscReading,
    /// `m_fn`: the function of the last `SYST:DMM:RES?`, `-1` on entering (`dmmpanel.cpp:277`).
    function: i64,
    /// `m_tick` (`dmmpanel.cpp:278`, `:298`).
    tick: u32,
    /// `m_pin`: `GEN=PIN` in `SYST:CAP?` (`genpanel.cpp:164`).
    pin: bool,
    /// Step 6/7: the scope's pump while somebody watches.
    scope: Option<scope::Scope>,
}

/// The page zoyi_gui shows for a `SYST:MODE?` answer (`mainwindow.cpp:1535-1541`).
fn page(mode: &str) -> &'static str {
    let t = mode.trim().to_uppercase();
    if t.starts_with("DMM") {
        "DMM"
    } else if t.starts_with("GEN") {
        "GEN"
    } else {
        "SCOP"
    }
}

/// `GEN=` of `SYST:CAP?`.
fn generator(capabilities: &str) -> Option<&str> {
    capabilities.split(',').find_map(|f| f.strip_prefix("GEN="))
}

fn report(meter: &Meter, pages: &Pages) -> Telemetry {
    Telemetry {
        state: MachineState::Idle,
        identity: Some(Identity {
            idn: Some(meter.idn.clone()),
            scpi_capabilities: Some(meter.capabilities.clone()),
            instrument_mode: Some(meter.mode.clone()),
            ..Identity::default()
        }),
        openosc: {
            let mut r = pages.reading.clone();
            if let Some(s) = &pages.scope {
                r.scope_state = (!s.state.is_empty()).then(|| s.state.clone());
                r.scope_measurements = (!s.measurements.is_empty()).then(|| s.measurements.clone());
                r.scope_analysis = (!s.analysis.is_empty()).then(|| s.analysis.clone());
                r.scope_calibration = (!s.calibration.is_empty()).then(|| s.calibration.clone());
            }
            (r != OpenOscReading::default()).then_some(r)
        },
        ..Telemetry::default()
    }
}

fn problem(text: String) -> Telemetry {
    Telemetry {
        problem: Some(text),
        ..Telemetry::default()
    }
}

/// The page shown: `setActive(true)` of the DMM panel (`dmmpanel.cpp:276-281`) or the generator's
/// `readAll` (`genpanel.cpp:154-159`).
fn enter(
    link: &mut (impl Read + Write + ?Sized),
    meter: &Meter,
    pages: &mut Pages,
) -> Result<(), String> {
    pages.reading = OpenOscReading::default();
    pages.pin = generator(&meter.capabilities) == Some("PIN");
    match page(&meter.mode) {
        "DMM" => {
            pages.function = -1;
            pages.tick = 0;
            pages.reading.dmm_temperature_unit = Some(query(link, "SYST:DMM:TEMP:UNIT?")?);
            poll(link, pages)
        }
        "GEN" => read_all(link, pages),
        _ => Ok(()),
    }
}

/// `DmmPanel::poll` (`dmmpanel.cpp:293-300`), and `SYST:DMM:RANG:LIST?` when the function
/// changed (`applyResult`, `:346-357`).
fn poll(link: &mut (impl Read + Write + ?Sized), pages: &mut Pages) -> Result<(), String> {
    result(link, pages)?;
    if pages.tick & 3 == 0 {
        pages.reading.dmm_statistics = Some(query(link, "SYST:DMM:STAT?")?);
    }
    pages.tick = pages.tick.wrapping_add(1);
    Ok(())
}

fn result(link: &mut (impl Read + Write + ?Sized), pages: &mut Pages) -> Result<(), String> {
    let text = query(link, "SYST:DMM:RES?")?;
    let p: Vec<&str> = text.split(',').collect();
    let function = (p.len() >= 10).then(|| p[0].parse::<i64>().ok()).flatten();
    pages.reading.dmm_result = Some(text.clone());
    if let Some(function) = function
        && function != pages.function
    {
        pages.function = function;
        pages.reading.dmm_ranges = Some(query(link, "SYST:DMM:RANG:LIST?")?);
    }
    Ok(())
}

/// `GenPanel::readAll` (`genpanel.cpp:179-192`): the four DAC level queries and the path not on
/// `GEN=PIN`.
fn read_all(link: &mut (impl Read + Write + ?Sized), pages: &mut Pages) -> Result<(), String> {
    const Q: [&str; 10] = [
        "SOUR:FUNC?",
        "SOUR:FREQ?",
        "SOUR:PULS:DCYC?",
        "SOUR:LEV:PROF?",
        "SOUR:LEV:LOW?",
        "SOUR:LEV:HIGH?",
        "SOUR:SQU:DRIV?",
        "SOUR:LEV:PATH?",
        "OUTP?",
        "OUTP:STAR?",
    ];
    let mut answers = std::collections::BTreeMap::new();
    for (i, q) in Q.iter().enumerate() {
        if pages.pin && (3..=7).contains(&i) {
            continue;
        }
        answers.insert((*q).to_owned(), query(link, q)?);
    }
    pages.reading.generator = Some(answers);
    Ok(())
}

/// A set as zoyi_gui's client writes it: no answer read, then `SYST:ERR?` until a zero code, at most
/// eight (`scpiclient.cpp:1500-1510`, `:1291-1303`). The first non-zero answer is the reason.
fn set(
    link: &mut (impl Read + Write + ?Sized),
    command: &str,
) -> Result<Result<(), String>, String> {
    link.write_all(format!("{command}\n").as_bytes())
        .and_then(|_| link.flush())
        .map_err(|e| format!("{command}: {e}"))?;
    Ok(drain(link)?.map_or(Ok(()), Err))
}

/// `SYST:ERR?` until a zero code, at most eight (`scpiclient.cpp:1291-1303`); the first non-zero
/// answer.
fn drain(link: &mut (impl Read + Write + ?Sized)) -> Result<Option<String>, String> {
    let mut refused = None;
    for _ in 0..8 {
        let line = query(link, "SYST:ERR?")?;
        let code: i64 = line
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .parse()
            .unwrap_or(0);
        if code == 0 {
            break;
        }
        refused.get_or_insert(line);
    }
    Ok(refused)
}

/// A `SET_VALUE` kwarg as zoyi_gui's command (part 16, step 3); `Err` for one it has no command for.
fn command(key: &str, value: &Value) -> Result<String, String> {
    let word = |allowed: &[&str]| {
        value
            .as_str()
            .filter(|v| allowed.contains(v))
            .map(str::to_owned)
            .ok_or_else(|| format!("'{key}' has to be one of {}", allowed.join(", ")))
    };
    let flag = || {
        value
            .as_bool()
            .map(|b| u8::from(b).to_string())
            .ok_or_else(|| format!("'{key}' has to be true or false"))
    };
    let number = || {
        value
            .as_f64()
            .ok_or_else(|| format!("'{key}' has to be a number"))
    };
    let whole = |lo: u64, hi: u64| {
        value
            .as_u64()
            .filter(|n| (lo..=hi).contains(n))
            .ok_or_else(|| format!("'{key}' has to be a whole number {lo} to {hi}"))
    };
    Ok(match key {
        "dmm_function" => format!(
            "CONF:{}",
            word(&[
                "VOLT:DC", "VOLT:AC", "RES", "CONT", "DIOD", "CAP", "CURR:DC", "CURR:AC",
                "MVOL:DC", "MVOL:AC", "MCUR:DC", "MCUR:AC", "TEMP",
            ])?
        ),
        "dmm_auto" => format!("AUTO {}", flag()?),
        "dmm_range" => format!("RANG {}", whole(1, u64::MAX)?),
        "dmm_hold" => format!("SYST:DMM:HOLD {}", flag()?),
        "dmm_relative" => format!("SYST:DMM:REL {}", flag()?),
        "dmm_secondary" => format!("FUNC2 {}", word(&["FREQ", "NONE"])?),
        "dmm_temperature_unit" => format!("SYST:DMM:TEMP:UNIT {}", word(&["C", "F"])?),
        "dmm_statistics_reset" if value == &Value::Bool(true) => "SYST:DMM:STAT:RES".to_owned(),
        "dmm_statistics_reset" => return Err(format!("'{key}' has to be true")),
        "generator_shape" => format!(
            "SOUR:FUNC {}",
            word(&["SIN", "SQU", "TRI", "HALF", "POS", "RAMP"])?
        ),
        "generator_frequency" => format!("SOUR:FREQ {:.3}", number()?),
        "generator_duty" => format!("SOUR:PULS:DCYC {:.1}", number()?),
        "generator_profile" => format!("SOUR:LEV:PROF {}", word(&["DED", "LOW", "HIGH", "CUST"])?),
        "generator_low" => format!("SOUR:LEV:LOW {}", whole(0, 4095)?),
        "generator_high" => format!("SOUR:LEV:HIGH {}", whole(0, 4095)?),
        "generator_drive" => format!("SOUR:SQU:DRIV {}", word(&["FACT", "PWM"])?),
        "generator_output" => format!("OUTP {}", flag()?),
        "generator_startup" => format!("OUTP:STAR {}", word(&["OFF", "REST"])?),
        _ => return Err(format!("Can't set unknown value '{key}'")),
    })
}

/// What a `MeterSet` did.
enum Applied {
    /// Done or refused, as the command's answer.
    Done(Result<(), String>),
    /// `SYST:MODE` written: the meter restarts its USB link.
    ModeSwitch,
}

/// A `MeterSet` on the open meter. `Err` is the link lost.
fn apply(
    link: &mut (impl Read + Write + ?Sized),
    meter: &Meter,
    pages: &mut Pages,
    key: &str,
    value: &Value,
) -> Result<Applied, String> {
    let shown = page(&meter.mode);
    if key.starts_with("scope_") {
        return Ok(Applied::Done(match pages.scope.as_mut() {
            Some(s) => s.set(link, key, value)?,
            None => Err("the scope is not shown".into()),
        }));
    }
    if key == "instrument_mode" {
        let Some(want) = value
            .as_str()
            .filter(|v| ["SCOP", "DMM", "GEN"].contains(v))
        else {
            return Ok(Applied::Done(Err(
                "'instrument_mode' has to be one of SCOP, DMM, GEN".into(),
            )));
        };
        if want == shown {
            return Ok(Applied::Done(Ok(())));
        }
        // `switchMode` on a USB link: `commandThenClose`, no `SYST:ERR?` (`mainwindow.cpp:751-757`,
        // `scpiclient.cpp:1035-1044`, `:1490-1498`).
        let command = format!("SYST:MODE {want}");
        link.write_all(format!("{command}\n").as_bytes())
            .and_then(|_| link.flush())
            .map_err(|e| format!("{command}: {e}"))?;
        return Ok(Applied::ModeSwitch);
    }
    let command = match command(key, value) {
        Ok(c) => c,
        Err(e) => return Ok(Applied::Done(Err(e))),
    };
    // A panel sends only while it is shown (`dmmpanel.cpp:304`, `genpanel.cpp:196`).
    let wants = if key.starts_with("dmm_") {
        "DMM"
    } else {
        "GEN"
    };
    if shown != wants {
        return Ok(Applied::Done(Err(format!("the meter is not in {wants}"))));
    }
    let done = if wants == "DMM" {
        let done = set(link, &command)?;
        result(link, pages)?;
        done
    } else {
        let on = pages
            .reading
            .generator
            .as_ref()
            .and_then(|g| g.get("OUTP?"))
            .is_some_and(|a| a.starts_with('1'));
        let done = if key == "generator_shape" && on {
            // `genpanel.cpp:57-61`.
            let a = set(link, "OUTP 0")?;
            let b = set(link, &command)?;
            let c = set(link, "OUTP 1")?;
            a.and(b).and(c)
        } else {
            set(link, &command)?
        };
        read_all(link, pages)?;
        done
    };
    Ok(Applied::Done(done))
}

/// What happened while waiting.
enum Woke {
    Time,
    Close,
    Lost(String),
    ModeSwitch,
}

/// Orders until `until`; a `MeterSet` goes to the meter when one is open.
fn wait<L: Read + Write + ?Sized>(
    orders: &Receiver<Order>,
    events: &Sender<Event>,
    until: Instant,
    mut open: Option<(&mut L, &Meter, &mut Pages)>,
) -> Woke {
    loop {
        let order = match orders.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(order) => order,
            Err(RecvTimeoutError::Timeout) => return Woke::Time,
            Err(RecvTimeoutError::Disconnected) => return Woke::Close,
        };
        let done = |id, result: Result<(), String>| {
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: result.is_ok(),
                reason: result.err(),
                output: Vec::new(),
            }));
        };
        match order {
            Order::Close => return Woke::Close,
            Order::Command {
                id,
                action: Action::MeterSet { key, value },
            } => match open.as_mut() {
                None => done(id, Err("Not connected".into())),
                Some((link, meter, pages)) => {
                    match apply(&mut **link, meter, pages, &key, &value) {
                        Ok(Applied::Done(result)) => {
                            done(id, result);
                            let _ = events.send(Event::Telemetry(Box::new(report(meter, pages))));
                        }
                        Ok(Applied::ModeSwitch) => {
                            done(id, Ok(()));
                            return Woke::ModeSwitch;
                        }
                        Err(e) => {
                            done(id, Err(e.clone()));
                            return Woke::Lost(e);
                        }
                    }
                }
            },
            Order::Command { id, .. } => done(id, Err(NO_COMMANDS.to_owned())),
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
    }
}

/// Waits `every` with no meter open; true when closed.
fn idle(orders: &Receiver<Order>, events: &Sender<Event>, every: Duration) -> bool {
    matches!(
        wait::<dyn serialport::SerialPort>(orders, events, Instant::now() + every, None),
        Woke::Close
    )
}

impl Port for OpenOsc {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let _ = events.send(Event::Gone);
        let send = |t: Telemetry| {
            let _ = events.send(Event::Telemetry(Box::new(t)));
        };
        'search: loop {
            let Some(name) = find() else {
                send(problem(format!(
                    "no meter {VID:04x}:{PID:04x} (USB Remote on?)"
                )));
                if idle(&orders, &events, SEARCH_EVERY) {
                    break 'search;
                }
                continue;
            };
            let mut link = match open(&name) {
                Ok(link) => link,
                Err(e) => {
                    send(problem(e));
                    if idle(&orders, &events, SEARCH_EVERY) {
                        break 'search;
                    }
                    continue;
                }
            };
            let mut pages = Pages::default();
            let started = identify(link.as_mut())
                .and_then(|m| enter(link.as_mut(), &m, &mut pages).map(|_| m));
            let mut meter = match started {
                Ok(m) => m,
                Err(e) => {
                    send(problem(e));
                    drop(link);
                    if idle(&orders, &events, SEARCH_EVERY) {
                        break 'search;
                    }
                    continue;
                }
            };
            send(report(&meter, &pages));
            let _ = events.send(Event::Back);
            let mut next_mode = Instant::now() + MODE_POLL;
            let mut next_dmm = Instant::now() + DMM_POLL;
            let lost = loop {
                let dmm = page(&meter.mode) == "DMM";
                let shown = page(&meter.mode) == "SCOP";
                if !shown || !scope::watched() {
                    pages.scope = None;
                } else if pages.scope.is_none() {
                    let mut p = scope::Scope::new(&meter.capabilities);
                    if let Err(e) = p.start(link.as_mut()) {
                        break e;
                    }
                    pages.scope = Some(p);
                }
                let mut until = if dmm {
                    next_mode.min(next_dmm)
                } else {
                    next_mode
                };
                if let Some(p) = &pages.scope {
                    until = until.min(p.due());
                } else if shown {
                    until = until.min(Instant::now() + WATCH_CHECK);
                }
                match wait(
                    &orders,
                    &events,
                    until,
                    Some((link.as_mut(), &meter, &mut pages)),
                ) {
                    Woke::Close => break 'search,
                    Woke::Lost(e) => break e,
                    Woke::ModeSwitch => {
                        // `finishSet`: the port closed 300 ms after (`scpiclient.cpp:1490-1497`).
                        std::thread::sleep(MODE_CLOSE);
                        break "SYST:MODE: the meter restarts its USB link".to_owned();
                    }
                    Woke::Time => {}
                }
                if let Some(p) = pages.scope.as_mut() {
                    if let Err(e) = p.tick(link.as_mut()) {
                        break e;
                    }
                    if p.take_changed() {
                        send(report(&meter, &pages));
                    }
                }
                let now = Instant::now();
                if dmm && now >= next_dmm {
                    next_dmm = now + DMM_POLL;
                    let before = pages.reading.clone();
                    if let Err(e) = poll(link.as_mut(), &mut pages) {
                        break e;
                    }
                    if pages.reading != before {
                        send(report(&meter, &pages));
                    }
                }
                if now >= next_mode {
                    next_mode = now + MODE_POLL;
                    match query(link.as_mut(), "SYST:MODE?") {
                        Ok(mode) if mode != meter.mode => {
                            meter.mode = mode;
                            next_dmm = Instant::now() + DMM_POLL;
                            if let Err(e) = enter(link.as_mut(), &meter, &mut pages) {
                                break e;
                            }
                            send(report(&meter, &pages));
                        }
                        Ok(_) => {}
                        Err(e) => break e,
                    }
                }
            };
            drop(link);
            let _ = events.send(Event::Gone);
            send(problem(lost));
        }
        crate::fail_queued_commands(&orders, &events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meter that answers from a script: what it was sent, and the bytes it gives back.
    pub(super) struct Fake {
        pub(super) sent: Vec<u8>,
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
    pub(super) fn fake(answers: &str) -> Fake {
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
        let t = report(
            &Meter {
                idn: IDN.into(),
                mode: "DMM".into(),
                capabilities: CAP.into(),
            },
            &Pages::default(),
        );
        assert_eq!(t.openosc, None);
        let i = t.identity.unwrap();
        assert_eq!(t.state, MachineState::Idle);
        assert_eq!(i.idn.as_deref(), Some(IDN));
        assert_eq!(i.instrument_mode.as_deref(), Some("DMM"));
        assert_eq!(i.scpi_capabilities.as_deref(), Some(CAP));
    }

    fn meter(mode: &str, cap: &str) -> Meter {
        Meter {
            idn: IDN.into(),
            mode: mode.into(),
            capabilities: cap.into(),
        }
    }

    const NO_ERROR: &str = "0,\"No error\"\n";

    #[test]
    fn entering_dmm_asks_unit_result_ranges_and_statistics() {
        let mut link = fake("C\n0,1.234,0,,0,1,1,0,0,7,99\n5,6,60,600\n1,1.234,1.234,1.234,0,7\n");
        let mut pages = Pages::default();
        enter(&mut link, &meter("DMM", CAP), &mut pages).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "SYST:DMM:TEMP:UNIT?\nSYST:DMM:RES?\nSYST:DMM:RANG:LIST?\nSYST:DMM:STAT?\n"
        );
        let r = pages.reading;
        assert_eq!(r.dmm_temperature_unit.as_deref(), Some("C"));
        assert_eq!(r.dmm_result.as_deref(), Some("0,1.234,0,,0,1,1,0,0,7,99"));
        assert_eq!(r.dmm_ranges.as_deref(), Some("5,6,60,600"));
        assert_eq!(r.dmm_statistics.as_deref(), Some("1,1.234,1.234,1.234,0,7"));
    }

    #[test]
    fn statistics_every_fourth_tick_ranges_on_a_new_function() {
        let res = "0,1,0,,0,1,1,0,0,7,99\n";
        let mut link = fake(&format!(
            "{res}{res}{res}2,1,0,,0,1,1,0,0,8,99\n4,1\n1,1,1,1,0,8\n"
        ));
        let mut pages = Pages {
            function: 0,
            tick: 1,
            ..Pages::default()
        };
        for _ in 0..4 {
            poll(&mut link, &mut pages).unwrap();
        }
        assert_eq!(
            String::from_utf8(link.sent.clone()).unwrap(),
            "SYST:DMM:RES?\nSYST:DMM:RES?\nSYST:DMM:RES?\nSYST:DMM:RES?\nSYST:DMM:RANG:LIST?\nSYST:DMM:STAT?\n"
        );
        poll(&mut link, &mut pages).unwrap_err();
        assert!(
            String::from_utf8(link.sent)
                .unwrap()
                .ends_with("SYST:DMM:RES?\n")
        );
    }

    #[test]
    fn read_all_skips_the_dac_queries_on_pin() {
        let mut link = fake("SQU\n1000.000\n50.0\n0\nOFF\n");
        let mut pages = Pages {
            pin: true,
            ..Pages::default()
        };
        read_all(&mut link, &mut pages).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "SOUR:FUNC?\nSOUR:FREQ?\nSOUR:PULS:DCYC?\nOUTP?\nOUTP:STAR?\n"
        );
        let g = pages.reading.generator.unwrap();
        assert_eq!(g["OUTP?"], "0");
        assert_eq!(g.len(), 5);
    }

    #[test]
    fn every_kwarg_as_zoyi_gui_sends_it() {
        use serde_json::json;
        for (key, value, sent) in [
            ("dmm_function", json!("VOLT:DC"), "CONF:VOLT:DC"),
            ("dmm_auto", json!(true), "AUTO 1"),
            ("dmm_range", json!(2), "RANG 2"),
            ("dmm_hold", json!(false), "SYST:DMM:HOLD 0"),
            ("dmm_relative", json!(true), "SYST:DMM:REL 1"),
            ("dmm_secondary", json!("FREQ"), "FUNC2 FREQ"),
            ("dmm_temperature_unit", json!("F"), "SYST:DMM:TEMP:UNIT F"),
            ("dmm_statistics_reset", json!(true), "SYST:DMM:STAT:RES"),
            ("generator_shape", json!("TRI"), "SOUR:FUNC TRI"),
            ("generator_frequency", json!(1000), "SOUR:FREQ 1000.000"),
            ("generator_duty", json!(33.33), "SOUR:PULS:DCYC 33.3"),
            ("generator_profile", json!("CUST"), "SOUR:LEV:PROF CUST"),
            ("generator_low", json!(0), "SOUR:LEV:LOW 0"),
            ("generator_high", json!(4095), "SOUR:LEV:HIGH 4095"),
            ("generator_drive", json!("PWM"), "SOUR:SQU:DRIV PWM"),
            ("generator_output", json!(true), "OUTP 1"),
            ("generator_startup", json!("REST"), "OUTP:STAR REST"),
        ] {
            assert_eq!(command(key, &value).as_deref(), Ok(sent), "{key}");
        }
        assert!(command("generator_high", &json!(4096)).is_err());
        assert!(command("dmm_range", &json!(0)).is_err());
        assert!(command("nope", &json!(1)).is_err());
    }

    #[test]
    fn a_dmm_set_then_err_then_result() {
        let mut link = fake(&format!("{NO_ERROR}0,1,0,,0,1,1,0,0,7,99\n"));
        let mut pages = Pages {
            function: 0,
            ..Pages::default()
        };
        let done = apply(
            &mut link,
            &meter("DMM", CAP),
            &mut pages,
            "dmm_hold",
            &json(true),
        )
        .unwrap();
        assert!(matches!(done, Applied::Done(Ok(()))));
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "SYST:DMM:HOLD 1\nSYST:ERR?\nSYST:DMM:RES?\n"
        );
    }

    #[test]
    fn a_refused_set_is_the_first_error_drained_to_zero() {
        let mut link = fake(&format!("-222,\"Data out of range\"\n{NO_ERROR}"));
        assert_eq!(
            set(&mut link, "SOUR:FREQ 99999999.000").unwrap(),
            Err("-222,\"Data out of range\"".into())
        );
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "SOUR:FREQ 99999999.000\nSYST:ERR?\nSYST:ERR?\n"
        );
    }

    #[test]
    fn shape_with_the_output_on_goes_off_and_on_then_read_all() {
        let mut link = fake(&format!(
            "{NO_ERROR}{NO_ERROR}{NO_ERROR}TRI\n1000.000\n50.0\n1\nOFF\n"
        ));
        let mut pages = Pages {
            pin: true,
            ..Pages::default()
        };
        pages.reading.generator = Some([("OUTP?".to_owned(), "1".to_owned())].into());
        apply(
            &mut link,
            &meter("GEN", CAP),
            &mut pages,
            "generator_shape",
            &json("TRI"),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "OUTP 0\nSYST:ERR?\nSOUR:FUNC TRI\nSYST:ERR?\nOUTP 1\nSYST:ERR?\n\
             SOUR:FUNC?\nSOUR:FREQ?\nSOUR:PULS:DCYC?\nOUTP?\nOUTP:STAR?\n"
        );
    }

    #[test]
    fn mode_switch_writes_only_the_command() {
        let mut link = fake("");
        let mut pages = Pages::default();
        let done = apply(
            &mut link,
            &meter("SCOP", CAP),
            &mut pages,
            "instrument_mode",
            &json("DMM"),
        )
        .unwrap();
        assert!(matches!(done, Applied::ModeSwitch));
        assert_eq!(link.sent, b"SYST:MODE DMM\n");
    }

    #[test]
    fn a_page_not_shown_sends_nothing() {
        let mut link = fake("");
        let mut pages = Pages::default();
        let done = apply(
            &mut link,
            &meter("SCOP", CAP),
            &mut pages,
            "generator_output",
            &json(true),
        )
        .unwrap();
        assert!(matches!(done, Applied::Done(Err(_))));
        assert!(link.sent.is_empty());
    }

    fn json(v: impl Into<serde_json::Value>) -> serde_json::Value {
        v.into()
    }

    #[test]
    fn pin_from_the_capabilities() {
        assert_eq!(generator(CAP), Some("DAC"));
        assert_eq!(generator("MODEL=ZT702S,GEN=PIN,DMM=0"), Some("PIN"));
        assert_eq!(page("GEN\r"), "GEN");
        assert_eq!(page("x"), "SCOP");
    }
}
