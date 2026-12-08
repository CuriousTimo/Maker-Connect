//! The port against pyvisa-py itself: `pyvisa_expected.json` is what pyvisa-py 4a241ee (with pyvisa
//! a299772, pyserial 3.5) sent to and returned from the same fake instrument
//! (`scripts/scpi-audit-check.py --write`). One audit row per scenario and per name
//! (`docs/audits/scpi.md`).

use super::Error;
use super::messagebased::open_resource;
use super::port::{IDN_QUERY, Scpi};
use super::rname::{self, ResourceName};
use crate::{Event, Order, Port};
use serde_json::Value;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const EXPECTED: &str = include_str!("pyvisa_expected.json");
/// `GAP_S` of the checker: between the pieces of an answer.
const GAP: Duration = Duration::from_millis(50);

fn expected() -> Value {
    serde_json::from_str(EXPECTED).unwrap()
}

/// Python's `f"{type(e).__name__}: {e}"` for our errors.
fn python(e: &Error) -> String {
    let class = match e {
        Error::Visa(_) => "VisaIOError",
        Error::Value(_) => "ValueError",
        Error::Unicode(m) if m.contains("can't decode") => "UnicodeDecodeError",
        Error::Unicode(_) => "UnicodeEncodeError",
        Error::InvalidResourceName(_) => "InvalidResourceName",
        Error::Os(_) => "OSError",
        Error::NotCovered(_) => "NotCovered",
    };
    format!("{class}: {e}")
}

/// The checker's `Instrument.serve`: takes what comes; after a line feed, answers in pieces once.
fn serve(
    mut recv: impl FnMut(&mut [u8]) -> std::io::Result<usize>,
    mut send: impl FnMut(&[u8]),
    pieces: Vec<Vec<u8>>,
    got: Arc<Mutex<Vec<u8>>>,
) {
    let mut answered = false;
    let mut buf = [0u8; 65536];
    loop {
        let n = match recv(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        let mut got = got.lock().unwrap();
        got.extend_from_slice(&buf[..n]);
        if !answered && got.contains(&b'\n') {
            answered = true;
            drop(got);
            for (i, p) in pieces.iter().enumerate() {
                if i > 0 {
                    std::thread::sleep(GAP);
                }
                send(p);
            }
        }
    }
}

/// The checker's `query()`: open, set the read termination when given, `query("*IDN?")`, close.
fn query(name: &str, termination: Option<&str>) -> String {
    let run = || {
        let mut inst = open_resource(name)?;
        let r = (|| {
            if let Some(t) = termination {
                inst.set_read_termination(Some(t))?;
            }
            inst.query(IDN_QUERY)
        })();
        inst.close();
        r
    };
    match run() {
        Ok(s) => format!("ok:{s}"),
        Err(e) => python(&e),
    }
}

/// `str.encode("latin-1")` of the checker's pieces.
fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u32 as u8).collect()
}

fn run_socket(termination: Option<&str>, pieces: Vec<Vec<u8>>) -> (String, Vec<u8>) {
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = srv.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    let t = std::thread::spawn(move || {
        let (c, _) = srv.accept().unwrap();
        let (mut r, mut w) = (c.try_clone().unwrap(), c);
        serve(|b| r.read(b), |p| w.write_all(p).unwrap(), pieces, g);
    });
    let result = query(&format!("TCPIP::127.0.0.1::{port}::SOCKET"), termination);
    std::thread::sleep(Duration::from_millis(200));
    // the session is closed: the instrument sees the end; with no session it never connected
    if t.is_finished() || result.starts_with("ok:") || result.contains("VI_ERROR") {
        let _ = t.join();
    }
    let sent = got.lock().unwrap().clone();
    (result, sent)
}

/// pyserial's `Serial(port, timeout=2.0)` as the scenarios need it, over a pseudo terminal: raw
/// mode, `read(1)` waiting up to the timeout (empty when nothing came), `write` of all. Ours, for
/// the test: the agent's pyserial stand-in (the `serialport` crate) refuses a pseudo terminal
/// (its DTR ioctl answers ENOTTY, which pyserial ignores).
#[cfg(unix)]
struct RawPty {
    fd: libc::c_int,
    timeout: f64,
}

#[cfg(unix)]
impl super::serial::PySerial for RawPty {
    fn read(&self, size: usize) -> Result<Vec<u8>, super::serial::SerialError> {
        let mut out = Vec::new();
        let deadline = super::sessions::time() + self.timeout;
        while out.len() < size {
            let left = deadline - super::sessions::time();
            if left <= 0.0 {
                break;
            }
            let mut p = libc::pollfd {
                fd: self.fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd.
            if unsafe { libc::poll(&mut p, 1, (left * 1000.0).ceil() as i32) } <= 0 {
                continue;
            }
            let mut b = vec![0u8; size - out.len()];
            // SAFETY: reading at most b.len() bytes into b.
            let n = unsafe { libc::read(self.fd, b.as_mut_ptr().cast(), b.len()) };
            if n > 0 {
                out.extend_from_slice(&b[..n as usize]);
            }
        }
        Ok(out)
    }
    fn write(&self, data: &[u8]) -> Result<usize, super::serial::SerialError> {
        // SAFETY: writing data.len() bytes from data.
        let n = unsafe { libc::write(self.fd, data.as_ptr().cast(), data.len()) };
        Ok(n.max(0) as usize)
    }
    fn set_baudrate(&self, _baudrate: i64) -> Result<(), super::serial::SerialError> {
        Ok(())
    }
    fn close(&self) {
        // SAFETY: our descriptor, closed once (the session closes once).
        unsafe { libc::close(self.fd) };
    }
}

#[cfg(unix)]
fn run_serial(termination: Option<&str>, pieces: Vec<Vec<u8>>) -> (String, Vec<u8>) {
    use super::messagebased::{MessageBasedResource, Session};
    use super::serial::SerialSession;
    use std::os::fd::FromRawFd;
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty fills the two descriptors; no name, termios or size asked.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, 0);
    // pyserial's raw mode (`_reconfigure_port`)
    // SAFETY: termios of our own slave descriptor.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        libc::tcgetattr(slave, &mut t);
        libc::cfmakeraw(&mut t);
        libc::tcsetattr(slave, libc::TCSANOW, &t);
    }
    // SAFETY: master is ours, owned by the File from here on.
    let m = unsafe { std::fs::File::from_raw_fd(master) };
    let (mut r, mut w) = (m.try_clone().unwrap(), m);
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    std::thread::spawn(move || serve(|b| r.read(b), |p| w.write_all(p).unwrap(), pieces, g));
    // `Session.__init__`'s timeout, then `after_parsing`'s `serial_for_url(.., timeout=2.0)`
    let timeout = super::sessions::timeout_from_visa(super::constants::VI_ATTR_TMO_VALUE_DEFAULT);
    let session = SerialSession::with_interface(
        Box::new(RawPty {
            fd: slave,
            timeout: timeout.unwrap(),
        }),
        timeout,
    );
    let mut inst = MessageBasedResource::with_session(Session::Serial(session));
    let result = (|| {
        if let Some(t) = termination {
            inst.set_read_termination(Some(t))?;
        }
        inst.query(IDN_QUERY)
    })();
    inst.close();
    let result = match result {
        Ok(s) => format!("ok:{s}"),
        Err(e) => python(&e),
    };
    std::thread::sleep(Duration::from_millis(200));
    let sent = got.lock().unwrap().clone();
    (result, sent)
}

/// Every scenario of the checker: the same bytes to the instrument, the same answer or error.
#[test]
fn the_port_does_what_pyvisa_py_does() {
    let expected = expected();
    let mut differ = Vec::new();
    for s in expected["scenarios"].as_array().unwrap() {
        let name = s["name"].as_str().unwrap();
        let termination = s["read_termination"].as_str();
        let pieces: Vec<Vec<u8>> = s["answer"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| latin1(p.as_str().unwrap()))
            .collect();
        let (result, sent) = match s["transport"].as_str().unwrap() {
            "socket" => run_socket(termination, pieces),
            #[cfg(unix)]
            "serial" => run_serial(termination, pieces),
            #[cfg(not(unix))]
            "serial" => continue,
            t => panic!("{t}"),
        };
        if result != s["result"].as_str().unwrap() || sent != latin1(s["sent"].as_str().unwrap()) {
            differ.push(format!(
                "{name}: ours {result:?} after {:?}, pyvisa-py's {} after {:?}",
                String::from_utf8_lossy(&sent),
                s["result"],
                s["sent"]
            ));
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

/// Every resource name of the checker parsed as pyvisa's `rname` parses it.
#[test]
fn names_are_parsed_as_pyvisa_parses_them() {
    for n in expected()["names"].as_array().unwrap() {
        let name = n["name"].as_str().unwrap();
        let ours = rname::from_string(name);
        match (&ours, n["error"].as_str()) {
            (Err(Error::InvalidResourceName(m)), Some(theirs)) => assert_eq!(m, theirs, "{name}"),
            (Ok(r), None) => {
                let f = &n["fields"];
                let s = |k: &str| f[k].as_str().unwrap().to_owned();
                let theirs = match n["class"].as_str().unwrap() {
                    "TCPIPSocket" => ResourceName::TcpipSocket {
                        board: s("board"),
                        host_address: s("host_address"),
                        port: s("port"),
                    },
                    "ASRLInstr" => ResourceName::AsrlInstr { board: s("board") },
                    c => panic!("{c}"),
                };
                assert_eq!(r, &theirs, "{name}");
            }
            _ => panic!("{name}: ours {ours:?}, pyvisa's {n}"),
        }
    }
}

/// A class pyvisa parses but this port does not cover.
#[test]
fn other_classes_are_not_covered() {
    for name in [
        "TCPIP::192.168.1.20::INSTR",
        "TCPIP::192.168.1.20::hislip0::INSTR",
        "USB0::0x1234::0x5678::SN::INSTR",
        "GPIB0::12::INSTR",
    ] {
        assert!(
            matches!(rname::from_string(name), Err(Error::NotCovered(_))),
            "{name}"
        );
    }
}

/// The engine's port: `Gone` first, then the answer as the identity and `Back`; commands refused.
#[test]
fn the_port_reports_the_answer_once_and_refuses_commands() {
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = srv.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    std::thread::spawn(move || {
        let (c, _) = srv.accept().unwrap();
        let (mut r, mut w) = (c.try_clone().unwrap(), c);
        serve(
            |b| r.read(b),
            |p| w.write_all(p).unwrap(),
            vec![b"ACME,Model 1,SN42,1.0\n".to_vec()],
            g,
        );
    });
    let (otx, orx) = mpsc::channel();
    let (etx, erx) = mpsc::channel();
    let port = Box::new(Scpi::new(
        &format!("TCPIP::127.0.0.1::{port}::SOCKET"),
        Some("\n".to_owned()),
    ));
    let t = std::thread::spawn(move || port.run(orx, etx));
    let next = || erx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(next(), Event::Gone);
    match next() {
        Event::Telemetry(t) => assert_eq!(
            t.identity.and_then(|i| i.idn).as_deref(),
            Some("ACME,Model 1,SN42,1.0")
        ),
        e => panic!("{e:?}"),
    }
    assert_eq!(next(), Event::Back);
    otx.send(Order::Command {
        id: 7,
        action: maker_connect_protocol::Action::Gcode {
            text: "*RST".to_owned(),
        },
    })
    .unwrap();
    match next() {
        Event::Done(d) => assert!(d.id == 7 && !d.ok),
        e => panic!("{e:?}"),
    }
    otx.send(Order::Close).unwrap();
    t.join().unwrap();
    assert_eq!(got.lock().unwrap().as_slice(), b"*IDN?\r\n");
}

/// A name that does not parse: `Gone`, then the problem; nothing tried again.
#[test]
fn a_bad_name_is_the_problem() {
    let (otx, orx) = mpsc::channel();
    let (etx, erx) = mpsc::channel();
    let t = std::thread::spawn(move || Box::new(Scpi::new("TCPIP::h::SOCKET", None)).run(orx, etx));
    assert_eq!(erx.recv().unwrap(), Event::Gone);
    match erx.recv().unwrap() {
        Event::Telemetry(t) => assert!(t.problem.unwrap().contains("port part is mandatory")),
        e => panic!("{e:?}"),
    }
    otx.send(Order::Close).unwrap();
    t.join().unwrap();
    assert!(erx.try_recv().is_err());
}
