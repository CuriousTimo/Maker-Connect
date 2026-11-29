//! The port's top edge: the engine's [`Port`] for a Riden supply on a serial port.
//!
//! - Open at the baud rate chosen (riden-dongle: `SerialRuideng.begin(get_uart_baudrate(), SERIAL_8N1)`,
//!   `riden_modbus.cpp:43`; its default 9600, `platformio.ini:19`, set per supply as here).
//! - `begin`: register 0 again every 100 ms for 5 s until a model is known (`main.cpp:88-92`).
//! - Then once a second (part 11, question 3) `get_all_values` with `subset` as telemetry; an order is
//!   taken between two reads. A request with no whole answer in 500 ms (`wait_for_inactive`) fails;
//!   nothing is tried again (riden-dongle has no retries). A failed read: the supply is gone, and it is
//!   looked for again as at the start.
//! - The state (part 11): a tripped protection `Attention`, the output on `Busy`, otherwise `Idle`.

use super::dongle::{self as riden, MODBUS_ADDRESS, Model};
use super::modbus::{self, FC_READ_REGS, FC_WRITE_REG};
use crate::{Event, Order, Port};
use maker_connect_protocol::{Action, CommandDone, JobEnd, MachineState, PsuReading, Telemetry};
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// `riden_modbus.h:295` `timeout = 500; // milliseconds`.
pub const TIMEOUT: Duration = Duration::from_millis(500);
/// `main.cpp:88-92`: `begin()` again after `delay(100)` until 5000 ms have passed.
pub const BEGIN_EVERY: Duration = Duration::from_millis(100);
pub const BEGIN_FOR: Duration = Duration::from_millis(5000);
/// Part 11, question 3 (owner, 2026-11-29): one read a second.
pub const PACE: Duration = Duration::from_secs(1);
/// Ours, as the scale's (E5): while the supply is gone, how often it is looked for again.
pub const FIND_INTERVAL: Duration = Duration::from_secs(15);

/// What a job gets: a supply takes none.
pub const NO_JOBS: &str = "a power supply takes no jobs";

/// A byte link to the supply: the serial port, or the tests'.
pub trait Link: Send {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    /// Reads what is there, waiting at most until `until`; 0 when nothing came.
    fn read_until(&mut self, buf: &mut [u8], until: Instant) -> std::io::Result<usize>;
    /// Drops what was received and not read (an answer that came too late).
    fn clear(&mut self);
}

/// Opens the link; the tests give their own.
pub type Open = Box<dyn Fn() -> std::io::Result<Box<dyn Link>> + Send>;

struct SerialLink(Box<dyn serialport::SerialPort>);

impl Link for SerialLink {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0.write_all(bytes)?;
        self.0.flush()
    }
    fn read_until(&mut self, buf: &mut [u8], until: Instant) -> std::io::Result<usize> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(0);
        }
        self.0.set_timeout(left)?;
        match self.0.read(buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Ok(0),
            Err(e) => Err(e),
        }
    }
    fn clear(&mut self) {
        let _ = self.0.clear(serialport::ClearBuffer::Input);
    }
}

/// The port of a Riden supply.
pub struct Riden {
    open: Open,
    pace: Duration,
    find_interval: Duration,
}

impl Riden {
    /// On `path` at `baud`, 8N1 (`SERIAL_8N1`).
    pub fn new(path: String, baud: u32) -> Riden {
        Riden::with_link(Box::new(move || {
            serialport::new(&path, baud)
                .data_bits(serialport::DataBits::Eight)
                .parity(serialport::Parity::None)
                .stop_bits(serialport::StopBits::One)
                .timeout(TIMEOUT)
                .open()
                .map(|p| Box::new(SerialLink(p)) as Box<dyn Link>)
                .map_err(std::io::Error::other)
        }))
    }

    /// Over another link (the tests').
    pub fn with_link(open: Open) -> Riden {
        Riden {
            open,
            pace: PACE,
            find_interval: FIND_INTERVAL,
        }
    }

    #[cfg(test)]
    pub fn with_times(open: Open, pace: Duration, find_interval: Duration) -> Riden {
        Riden {
            open,
            pace,
            find_interval,
        }
    }
}

/// One request and its answer, ended at its length (owner, "a, op lengte"), within [`TIMEOUT`].
pub fn transact(link: &mut dyn Link, pdu: [u8; 5]) -> Result<Vec<u16>, String> {
    link.clear();
    link.write_all(&modbus::frame(MODBUS_ADDRESS, &pdu))
        .map_err(|e| e.to_string())?;
    let until = Instant::now() + TIMEOUT;
    let mut got = Vec::new();
    let mut buf = [0u8; 256];
    loop {
        let want = if got.len() >= 2 {
            modbus::answer_len(&pdu, got[1])
        } else {
            2
        };
        if got.len() >= want {
            break;
        }
        let n = link
            .read_until(&mut buf, until)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            // `wait_for_inactive`: "Timed out waiting for response from power supply module"
            return Err("Timed out waiting for response from power supply module".into());
        }
        got.extend_from_slice(&buf[..n]);
    }
    modbus::answer(MODBUS_ADDRESS, &pdu, &got).map_err(|r| format!("{r:?}"))
}

fn read_regs(link: &mut dyn Link, first: u16, count: u16) -> Result<Vec<u16>, String> {
    transact(link, modbus::request(FC_READ_REGS, first, count))
}

/// `get_all_values(all, true)`: 0..=42 in requests of 20; then `get_preset(0)` for OVP and OCP
/// (owner, 2026-11-29: shown and set on the page).
fn read_all(link: &mut dyn Link, model: &Model) -> Result<(PsuReading, String), String> {
    let mut values = Vec::with_capacity(43);
    for (first, count) in riden::chunks() {
        values.extend(read_regs(link, first, count)?);
    }
    let mut p = riden::get_all_values(model, &values);
    riden::values_to_preset(model, &mut p, &read_regs(link, riden::M0_V, 4)?);
    Ok((p, riden::firmware_version(&values)))
}

/// Part 11's states.
pub fn state(p: &PsuReading) -> MachineState {
    if p.protection != 0 {
        MachineState::Attention
    } else if p.output_on {
        MachineState::Busy
    } else {
        MachineState::Idle
    }
}

/// The firmware is the supply's (register 3), as riden-dongle's page shows it.
fn telemetry(p: PsuReading, firmware: String) -> Event {
    Event::Telemetry(Box::new(Telemetry {
        state: state(&p),
        firmware: Some(firmware),
        psu: Some(p),
        ..Telemetry::default()
    }))
}

/// An order while the supply is there; true when it is `Close`.
fn handle(
    order: Order,
    link: Option<&mut Box<dyn Link>>,
    model: Option<&Model>,
    events: &Sender<Event>,
) -> bool {
    match order {
        Order::Close => return true,
        Order::Command { id, action } => {
            let result = match (link.zip(model), action) {
                (Some((link, model)), Action::PsuSet { key, value }) => {
                    riden::set(model, &key, value).and_then(|(reg, v)| {
                        transact(link.as_mut(), modbus::request(FC_WRITE_REG, reg, v)).map(|_| ())
                    })
                }
                (None, _) => Err("Not connected".to_owned()),
                (_, _) => Err("Not Implemented".to_owned()),
            };
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: result.is_ok(),
                reason: result.err(),
                output: Vec::new(),
            }));
        }
        Order::Job { order, .. } | Order::SdJob { order, .. } => {
            let _ = events.send(Event::JobEnd(JobEnd {
                id: order.id,
                ok: false,
                stopped: false,
                reason: Some(NO_JOBS.to_owned()),
                restart_line: None,
            }));
        }
        Order::Control(_) | Order::Answer(_) => {}
    }
    false
}

/// `begin`: register 0, again every 100 ms for 5 s.
fn begin(link: &mut dyn Link) -> Option<Model> {
    let end = Instant::now() + BEGIN_FOR;
    loop {
        if let Ok(id) = read_regs(link, riden::ID, 1)
            && let Some(m) = riden::model(id[0])
        {
            return Some(m);
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(BEGIN_EVERY);
    }
}

/// Waits until `until`, taking orders meanwhile; true when closed.
fn wait(
    until: Instant,
    orders: &Receiver<Order>,
    mut link: Option<&mut Box<dyn Link>>,
    model: Option<&Model>,
    events: &Sender<Event>,
) -> bool {
    loop {
        match orders.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(order) => {
                if handle(order, link.as_deref_mut(), model, events) {
                    return true;
                }
            }
            Err(RecvTimeoutError::Timeout) => return false,
            Err(RecvTimeoutError::Disconnected) => return true,
        }
    }
}

impl Port for Riden {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let mut gone = false;
        loop {
            let found = (self.open)()
                .ok()
                .and_then(|mut l| begin(l.as_mut()).map(|m| (l, m)));
            if let Some((mut link, model)) = found {
                if gone {
                    let _ = events.send(Event::Back);
                    gone = false;
                }
                loop {
                    let next = Instant::now() + self.pace;
                    match read_all(link.as_mut(), &model) {
                        Ok((p, firmware)) => {
                            let _ = events.send(telemetry(p, firmware));
                        }
                        Err(_) => break,
                    }
                    if wait(next, &orders, Some(&mut link), Some(&model), &events) {
                        return;
                    }
                }
            }
            if !gone {
                gone = true;
                let _ = events.send(Event::Gone);
            }
            if wait(
                Instant::now() + self.find_interval,
                &orders,
                None,
                None,
                &events,
            ) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex, mpsc};

    /// A supply that answers as our RD6006W, each answer in two pieces as the CH340 gives it.
    struct Fake {
        regs: Arc<Mutex<Vec<u16>>>,
        pending: Vec<Vec<u8>>,
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl Link for Fake {
        fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
            self.sent.lock().unwrap().push(b.to_vec());
            let mut regs = self.regs.lock().unwrap();
            let (f, reg, n) = (
                b[1],
                u16::from_be_bytes([b[2], b[3]]),
                u16::from_be_bytes([b[4], b[5]]),
            );
            let mut pdu = vec![f];
            if f == 3 {
                pdu.push((2 * n) as u8);
                for i in reg..reg + n {
                    pdu.extend(regs[i as usize].to_be_bytes());
                }
            } else {
                regs[reg as usize] = n;
                pdu.extend_from_slice(&b[2..6]);
            }
            let whole = modbus::frame(1, &pdu);
            let (a, c) = whole.split_at(whole.len() / 2);
            self.pending = vec![c.to_vec(), a.to_vec()];
            Ok(())
        }
        fn read_until(&mut self, buf: &mut [u8], _: Instant) -> std::io::Result<usize> {
            Ok(match self.pending.pop() {
                Some(p) => {
                    buf[..p.len()].copy_from_slice(&p);
                    p.len()
                }
                None => 0,
            })
        }
        fn clear(&mut self) {
            self.pending.clear();
        }
    }

    #[test]
    fn reads_and_sets_our_rd6006w() {
        let mut v = vec![0u16; 84];
        v[0] = 60062;
        v[82] = 620;
        v[8] = 500;
        v[9] = 3000;
        v[14] = 2415;
        let regs = Arc::new(Mutex::new(v));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (r, s) = (regs.clone(), sent.clone());
        let port = Riden::with_times(
            Box::new(move || {
                Ok(Box::new(Fake {
                    regs: r.clone(),
                    pending: vec![],
                    sent: s.clone(),
                }) as Box<dyn Link>)
            }),
            Duration::from_millis(20),
            Duration::from_millis(20),
        );
        let (otx, orx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let t = std::thread::spawn(move || Box::new(port).run(orx, etx));
        let first = erx.recv_timeout(Duration::from_secs(2)).unwrap();
        let Event::Telemetry(tel) = first else {
            panic!("{first:?}")
        };
        assert_eq!(tel.state, MachineState::Idle);
        assert_eq!(tel.psu.as_ref().unwrap().voltage_set, 5.0);
        assert_eq!(tel.psu.as_ref().unwrap().over_voltage_protection, Some(6.2));
        otx.send(Order::Command {
            id: 7,
            action: Action::PsuSet {
                key: "output_on".into(),
                value: 1.0,
            },
        })
        .unwrap();
        let done = loop {
            if let Event::Done(d) = erx.recv_timeout(Duration::from_secs(2)).unwrap() {
                break d;
            }
        };
        assert!(done.ok, "{done:?}");
        let busy = loop {
            if let Event::Telemetry(t) = erx.recv_timeout(Duration::from_secs(2)).unwrap() {
                break t;
            }
        };
        assert_eq!(busy.state, MachineState::Busy);
        otx.send(Order::Close).unwrap();
        t.join().unwrap();
        let sent = sent.lock().unwrap();
        // Register 0, then 0/20, 20/20, 40/3, 80/4; the write is function 6 to 0x12.
        assert_eq!(sent[0], modbus::frame(1, &modbus::request(3, 0, 1)));
        assert_eq!(sent[1], modbus::frame(1, &modbus::request(3, 0, 20)));
        assert_eq!(sent[3], modbus::frame(1, &modbus::request(3, 40, 3)));
        assert_eq!(sent[4], modbus::frame(1, &modbus::request(3, 80, 4)));
        assert!(sent.contains(&modbus::frame(1, &modbus::request(6, 0x12, 1))));
        assert!(
            sent.iter()
                .all(|f| f[1] == 3 || (f[1] == 6 && [8, 9, 18, 82, 83].contains(&f[3])))
        );
    }

    #[test]
    fn a_tripped_protection_is_attention() {
        let mut p = riden::get_all_values(&riden::model(60062).unwrap(), &[0; 43]);
        p.output_on = true;
        assert_eq!(state(&p), MachineState::Busy);
        p.protection = 2;
        assert_eq!(state(&p), MachineState::Attention);
    }
}
