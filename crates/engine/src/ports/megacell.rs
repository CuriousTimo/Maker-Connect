//! The MegaCell Charger's port (`docs/design/prusa-sdk-extension.md`, part 12): a port of **megacnc**
//! (`reference/megacnc`, commit `1d4ea31`): its client `mccprolib/api.py` and its poller
//! `megacellcnc/tasks.py`.
//!
//! | reference | here |
//! |---|---|
//! | `dashboard/settings.py:176-181` `'schedule': 5.0` (`check_all_devices`) | [`PACE`] |
//! | `tasks.py:163-197` `check_device_status`: `portscan(80, ip)`, else `"offline"` | [`MegaCell::run`], [`Event::Gone`] |
//! | `functions.py:63-69` `portscan`: `sock.settimeout(1)`, `connect_ex((host, port))` | [`portscan`] |
//! | `api.py:7-14`, `:112-115` `MegacellCharger(ip)`: `who_am_i` with `{}` | [`who_am_i`] |
//! | `tasks.py:176` `if tester.device_type and "ChT" in tester.device_type` | [`who_am_i`] |
//! | `api.py:16-31` `get_cells_data`: `{"start": 1, "end": 8}`, then `9`-`16`, `cells` joined | [`get_cells_data`] |
//! | `api.py:102-105` `get_data`: `requests.post(..., data=json.dumps(data), headers=..., timeout=API_TIMEOUT)` | `get_data` |
//! | `api.py:4` `API_TIMEOUT = 5`; no retries | [`API_TIMEOUT`] |
//! | `api.py:107-110` `set_data`: as `get_data`, `return req.text` | `set_data` |
//! | `megacellcnc_views.py:715-756` `"macro": "mCap"`, `"stop_macro": "stop"`, `int(x) - 1`, MCCPro/MCCReg → `"macro"` | [`set_cells_macro`] |
//! | `tasks.py:220-232` `cells[i:i + 2]`, `{"cells": batch}`, `set_cells_macro` per batch, no pause | [`set_cells_macro`] |
//!
//! Each round is megacnc's: a new `MegacellCharger` per check, so `who_am_i` every 5 s too.
//! Ours: the slots as sent (part 12, question 2 open); the state `Busy` while a slot is at work,
//! else `Idle` ([`slot_busy`], owner 2026-12-05). `SLOT_ACTION` (question 1, owner 2026-12-04) with `mCap` or `stop`: megacnc's macro path;
//! any other command is "Not Implemented".
//! Not ported: the database (slots, cells, test data), `set_cell`, settings, the `McC` model, the
//! plain `MCC`'s `act`.

use crate::{Event, Order, Port};
use maker_connect_protocol::{
    Action, CellReading, CommandDone, Identity, JobEnd, MachineState, Telemetry,
};
use serde_json::Value;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// `api.py:4` `API_TIMEOUT = 5`.
pub const API_TIMEOUT: Duration = Duration::from_secs(5);
/// `functions.py:65` `sock.settimeout(1)`.
pub const PORTSCAN_TIMEOUT: Duration = Duration::from_secs(1);
/// `settings.py:179` `'schedule': 5.0`.
pub const PACE: Duration = Duration::from_secs(5);

/// The key of a slot's profile line in an `mCap`'s output (ours).
pub const PROFILE_KEY: &str = "profile";

/// What a job gets: a charger takes none.
pub const NO_JOBS: &str = "a cell tester takes no jobs";

/// `functions.py:63-69`: port 80 open within 1 s.
pub fn portscan(ip: IpAddr, port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::new(ip, port), PORTSCAN_TIMEOUT).is_ok()
}

/// `api.py:102-105`: POST `http://<ip>/<api_addr>` with `json.dumps(data)` as the body.
fn get_data(base: &str, body: &str, api_addr: &str) -> Option<Value> {
    ureq::post(&format!("{base}/{api_addr}"))
        .timeout(API_TIMEOUT)
        .set("content-type", "application/json")
        .send_string(body)
        .ok()?
        .into_string()
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

/// `set_data` (`api.py:107-110`): as [`get_data`], the answer as text.
fn set_data(base: &str, body: &str, api_addr: &str) -> Result<String, String> {
    ureq::post(&format!("{base}/{api_addr}"))
        .timeout(API_TIMEOUT)
        .set("content-type", "application/json")
        .send_string(body)
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|e| e.to_string())
}

/// megacnc's macro (`megacellcnc_views.py:715-756`, `tasks.py:220-232`): `mCap` or `stop` on
/// slots numbered from 1, sent as `CiD` from 0, two cells per `api/set_cell_macro`, one after the
/// other; each answer as the charger gives it (`"success"` or `"failed"`, `API_README.md:248`).
pub fn set_cells_macro(base: &str, slots: &[u8], cmd: &str) -> Result<Vec<String>, String> {
    if !matches!(cmd, "mCap" | "stop") {
        return Err(format!("no such macro: {cmd}"));
    }
    // `json.dumps({"cells": batch})`: `", "` and `": "`; the command is one of two names.
    let cells: Vec<String> = slots
        .iter()
        .map(|s| format!(r#"{{"CiD": {}, "CmD": "{cmd}"}}"#, i64::from(*s) - 1))
        .collect();
    cells
        .chunks(2)
        .map(|batch| {
            let body = format!(r#"{{"cells": [{}]}}"#, batch.join(", "));
            set_data(base, &body, "api/set_cell_macro")
        })
        .collect()
}

/// `get_cell_chemistry` (`api.py:89-95`): POST `api/get_chemistry` with `{"CiD": n}`, the answer's
/// bytes, a MessagePack array. Ours: read per slot at an `mCap` start (owner 2026-12-04, "ja, a)
/// per slot bij de start"); megacnc reads only `CiD` 0, on its config page (`views.py:917-970`).
pub fn get_chemistry(base: &str, cid: u32) -> Result<Value, String> {
    let mut bytes = Vec::new();
    ureq::post(&format!("{base}/api/get_chemistry"))
        .timeout(API_TIMEOUT)
        .set("content-type", "application/json")
        .send_string(&format!(r#"{{"CiD": {cid}}}"#))
        .map_err(|e| e.to_string())?
        .into_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let (v, rest) = unpack(&bytes)?;
    if !rest.is_empty() {
        return Err(format!("{} bytes after the profile", rest.len()));
    }
    Ok(v)
}

/// The MessagePack types the charger was seen to send (an array of 16: unsigned ints, a fixstr,
/// a float32; measured on .70 2026-12-04), plus their siblings; any other first byte is unknown.
/// ponytail: no maps, binaries, extensions or 64-bit ints; add when a charger sends them.
fn unpack(b: &[u8]) -> Result<(Value, &[u8]), String> {
    let take = |n: usize| -> Result<(&[u8], &[u8]), String> {
        (b.len() > n)
            .then(|| b[1..].split_at(n))
            .ok_or_else(|| "MessagePack cut short".to_owned())
    };
    let be = |s: &[u8]| s.iter().fold(0u64, |a, x| a << 8 | u64::from(*x));
    let Some(&t) = b.first() else {
        return Err("MessagePack cut short".to_owned());
    };
    let (len, rest) = match t {
        0x00..=0x7f => return Ok((t.into(), &b[1..])),
        0xe0..=0xff => return Ok(((t as i8).into(), &b[1..])),
        0xc0 => return Ok((Value::Null, &b[1..])),
        0xc2 | 0xc3 => return Ok(((t == 0xc3).into(), &b[1..])),
        0xcc..=0xce => {
            let (n, rest) = take(1 << (t - 0xcc))?;
            return Ok((be(n).into(), rest));
        }
        0xd0..=0xd2 => {
            let (n, rest) = take(1 << (t - 0xd0))?;
            let bits = 8 << (t - 0xd0);
            return Ok((
                (((be(n) << (64 - bits)) as i64) >> (64 - bits)).into(),
                rest,
            ));
        }
        0xca => {
            let (n, rest) = take(4)?;
            return Ok((f64::from(f32::from_bits(be(n) as u32)).into(), rest));
        }
        0xcb => {
            let (n, rest) = take(8)?;
            return Ok((f64::from_bits(be(n)).into(), rest));
        }
        0xa0..=0xbf => (usize::from(t & 0x1f), &b[1..]),
        0xd9 => {
            let (n, rest) = take(1)?;
            (be(n) as usize, rest)
        }
        0x90..=0x9f => (usize::from(t & 0x0f), &b[1..]),
        0xdc => {
            let (n, rest) = take(2)?;
            (be(n) as usize, rest)
        }
        _ => return Err(format!("unknown MessagePack byte {t:#04x}")),
    };
    if matches!(t, 0x90..=0x9f | 0xdc) {
        let mut items = Vec::with_capacity(len);
        let mut rest = rest;
        for _ in 0..len {
            let (v, r) = unpack(rest)?;
            items.push(v);
            rest = r;
        }
        return Ok((Value::Array(items), rest));
    }
    if rest.len() < len {
        return Err("MessagePack cut short".to_owned());
    }
    let (s, rest) = rest.split_at(len);
    Ok((String::from_utf8_lossy(s).into_owned().into(), rest))
}

/// `get_device_type` (`api.py:112-115`), kept only as `check_device_status` does: with `ChT`.
pub fn who_am_i(base: &str) -> Option<Value> {
    get_data(base, "{}", "api/who_am_i").filter(|d| d.get("ChT").is_some())
}

/// `get_cells_data` (`api.py:16-31`); `json.dumps` writes `", "` and `": "`.
pub fn get_cells_data(base: &str) -> Option<Vec<CellReading>> {
    let mut cells = Vec::new();
    for body in [r#"{"start": 1, "end": 8}"#, r#"{"start": 9, "end": 16}"#] {
        let data = get_data(base, body, "api/get_cells_info")?;
        cells.extend(serde_json::from_value::<Vec<CellReading>>(data.get("cells")?.clone()).ok()?);
    }
    Some(cells)
}

/// A slot at work (ours, owner 2026-12-05: "Status van de lader klopt niet als hij free laat zien
/// terwijl hij bezig is -> x/16 status"): the busy group of the charger's states
/// (`API_README.md:160-194`; journal megacell 0019) and megacnc's `record_states`
/// (`tasks.py:52-55`), the states it keeps a test's readings in.
pub fn slot_busy(sts: &str) -> bool {
    matches!(
        sts,
        "Checking Chemistry"
            | "LVC Charging"
            | "Started Charging"
            | "Cooldown"
            | "Checking if Charged"
            | "Volt Drop Check"
            | "Started Discharging"
            | "ESR Reading"
            | "Resting"
            | "Checking Store Action"
            | "Started Store Charging"
            | "Started Store Discharging"
            | "Checking If Stored"
            | "Dispose started"
            | "mCap Started Charging"
            | "mCap Started Discharging"
            | "mCap Store Charging"
            | "mCap Store Discharging"
            | "Wait For ESR Test"
            | "Cell rest 5 Min"
    )
}

/// `Busy` while any slot is at work, else `Idle`; the hub shows how many ("3/16").
fn state_of(cells: &[CellReading]) -> MachineState {
    if cells.iter().any(|c| slot_busy(&c.sts)) {
        MachineState::Busy
    } else {
        MachineState::Idle
    }
}

/// The port of one charger, at its IP address (megacnc's `Device.ip`, a `GenericIPAddressField`).
pub struct MegaCell {
    ip: IpAddr,
    port: u16,
    base: String,
    pace: Duration,
}

impl MegaCell {
    pub fn new(ip: IpAddr) -> MegaCell {
        MegaCell::with(ip, 80, PACE)
    }

    /// At another port and pace (the tests').
    pub fn with(ip: IpAddr, port: u16, pace: Duration) -> MegaCell {
        // megacnc's `"http://" + self.ip` (`api.py:103`); the port only when not 80 (the tests').
        let base = match port {
            80 => format!("http://{ip}"),
            _ => format!("http://{}", SocketAddr::new(ip, port)),
        };
        MegaCell {
            ip,
            port,
            base,
            pace,
        }
    }
}

/// An order between two rounds; true when it is `Close`.
fn handle(base: &str, order: Order, events: &Sender<Event>) -> bool {
    match order {
        Order::Close => return true,
        Order::Command {
            id,
            action: Action::SlotAction { slots, command },
        } => {
            let result = set_cells_macro(base, &slots, &command);
            // An answer other than "success" is the charger's own word for it.
            let failed = match &result {
                Ok(answers) => answers.iter().find(|a| a.trim() != "success").cloned(),
                Err(e) => Some(e.clone()),
            };
            let mut output = result.unwrap_or_default();
            // After a started mCap, each slot's profile as one JSON line (`PROFILE_KEY`); a
            // profile that cannot be read leaves its slot out, the test runs all the same.
            if failed.is_none() && command == "mCap" {
                for s in &slots {
                    if let Ok(p) = get_chemistry(base, u32::from(*s) - 1) {
                        output.push(
                            serde_json::json!({ PROFILE_KEY: { "slot": s, "chemistry": p } })
                                .to_string(),
                        );
                    }
                }
            }
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: failed.is_none(),
                reason: failed,
                output,
            }));
        }
        Order::Command { id, .. } => {
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: false,
                reason: Some("Not Implemented".to_owned()),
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

impl Port for MegaCell {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let mut online: Option<bool> = None;
        loop {
            let next = Instant::now() + self.pace;
            if portscan(self.ip, self.port) {
                if online == Some(false) {
                    let _ = events.send(Event::Back);
                }
                online = Some(true);
                // `check_device_status`: nothing changes unless it says who it is and its slots come.
                if let Some(who) = who_am_i(&self.base)
                    && let Some(cells) = get_cells_data(&self.base)
                {
                    let _ = events.send(Event::Telemetry(Box::new(Telemetry {
                        state: state_of(&cells),
                        firmware: who["FwV"].as_str().map(str::to_owned),
                        // What it says it is, as sent (`ChT`: `MCCReg`, `MCCPro`; `tasks.py:176-178`).
                        identity: who.as_object().map(|info| Identity {
                            firmware_info: Some(info.clone()),
                            ..Identity::default()
                        }),
                        cells: Some(cells),
                        ..Telemetry::default()
                    })));
                }
            } else if online != Some(false) {
                online = Some(false);
                let _ = events.send(Event::Gone);
            }
            loop {
                match orders.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(order) => {
                        if handle(&self.base, order, &events) {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex, mpsc};

    const CELL: &str = r#"{"CiD":0,"VlT":3.85,"AmP":0,"CaP":0.00,"CCa":0.00,"StS":"Regular Cell","esr":0.00,"AcL":0.00,"DiC":1,"CoC":0,"TmP":7.74,"ChC":false,"CcO":1,"DcO":1,"MaV":4.24,"StV":3.70,"MiV":2.80,"GiD":0,"StT":"Not Set"}"#;

    /// A charger that answers as ours (MCCReg V1.0.2, measured 2026-11-29), one cell per request.
    fn charger(seen: Arc<Mutex<Vec<String>>>) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut buf = vec![0u8; 4096];
                let mut got = Vec::new();
                // headers, then the body by content-length (a portscan sends nothing)
                while let Ok(n) = s.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length: ")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if body.len() >= len {
                            break;
                        }
                    }
                }
                if got.is_empty() {
                    continue;
                }
                let text = String::from_utf8_lossy(&got).to_string();
                let answer = if text.starts_with("POST /api/set_cell_macro ") {
                    "success".to_owned()
                } else if text.starts_with("POST /api/who_am_i ") {
                    r#"{"ChT":"MCCReg","FwV":"MCCReg V1.0.2","McA":"A0:20:A6:22:82:41","CeC":16}"#
                        .to_owned()
                } else {
                    format!(r#"{{"cells":[{CELL}]}}"#)
                };
                seen.lock().unwrap().push(text);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        port
    }

    /// Busy while any slot works (owner 2026-12-05, "x/16 status"); stored, empty or done is not.
    #[test]
    fn busy_while_a_slot_works() {
        let cell = |sts: &str| {
            let mut c: CellReading = serde_json::from_str(CELL).unwrap();
            c.sts = sts.into();
            c
        };
        let idle = [
            cell("Not Inserted"),
            cell("Stored"),
            cell("Regular Cell"),
            cell("Charging Failed"),
        ];
        assert_eq!(state_of(&idle), MachineState::Idle);
        let mut one = idle.to_vec();
        one.push(cell("Started Discharging"));
        assert_eq!(state_of(&one), MachineState::Busy);
        assert!(slot_busy("mCap Store Charging"));
    }

    #[test]
    fn reads_our_charger_as_megacnc_does() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let port = charger(seen.clone());
        let p = MegaCell::with(
            "127.0.0.1".parse().unwrap(),
            port,
            Duration::from_millis(50),
        );
        let (otx, orx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let t = std::thread::spawn(move || Box::new(p).run(orx, etx));
        let Event::Telemetry(tel) = erx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!()
        };
        otx.send(Order::Close).unwrap();
        t.join().unwrap();
        assert_eq!(tel.firmware.as_deref(), Some("MCCReg V1.0.2"));
        let info = tel.identity.as_ref().and_then(|i| i.firmware_info.as_ref());
        assert_eq!(info.and_then(|i| i["ChT"].as_str()), Some("MCCReg"));
        let cells = tel.cells.unwrap();
        assert_eq!(cells.len(), 2);
        assert_eq!(
            (cells[0].vlt, cells[0].sts.as_str(), cells[0].tmp),
            (3.85, "Regular Cell", 7.74)
        );
        let seen = seen.lock().unwrap();
        let req = |i: usize| -> (String, String) {
            let (head, body) = seen[i].split_once("\r\n\r\n").unwrap();
            (head.lines().next().unwrap().to_owned(), body.to_owned())
        };
        assert_eq!(req(0), ("POST /api/who_am_i HTTP/1.1".into(), "{}".into()));
        assert_eq!(
            req(1),
            (
                "POST /api/get_cells_info HTTP/1.1".into(),
                r#"{"start": 1, "end": 8}"#.into()
            )
        );
        assert_eq!(
            req(2),
            (
                "POST /api/get_cells_info HTTP/1.1".into(),
                r#"{"start": 9, "end": 16}"#.into()
            )
        );
        assert!(
            seen[0]
                .to_lowercase()
                .contains("content-type: application/json")
        );
    }

    /// The profile .70 (MCCReg) sent for `CiD` 0 and 1, 2026-12-04, as megacnc's `msgpack.unpackb`.
    #[test]
    fn unpacks_the_chargers_profile() {
        let mut b = vec![0xdc, 0x00, 0x10, 0x02, 0xa8];
        b.extend_from_slice(b"Li-Ion-1");
        b.extend_from_slice(&[
            0xcd, 0x10, 0x90, 0xcd, 0x0a, 0xf0, 0xcd, 0x0e, 0x74, 0xcd, 0x13, 0x88, 0xcd, 0x03,
            0xe8, 0xcc, 0x80, 0xcc, 0x80, 0xcd, 0x03, 0xe8, 0xca, 0x3f, 0x80, 0x00, 0x00, 0x00,
            0x32, 0x78, 0xcc, 0xf0, 0x01,
        ]);
        let (v, rest) = unpack(&b).unwrap();
        assert!(rest.is_empty());
        assert_eq!(
            v,
            serde_json::json!([
                2, "Li-Ion-1", 4240, 2800, 3700, 5000, 1000, 128, 128, 1000, 1.0, 0, 50, 120, 240,
                1
            ])
        );
        assert!(unpack(&b[..b.len() - 1]).is_err());
        assert!(unpack(&[0xc1]).is_err());
    }

    /// megacnc's `mCap` on slots 1, 2 and 3: two requests, `CiD` from 0.
    #[test]
    fn mcap_as_megacnc_sends_it() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let port = charger(seen.clone());
        let base = format!("http://127.0.0.1:{port}");
        assert_eq!(
            set_cells_macro(&base, &[1, 2, 3], "mCap").unwrap(),
            vec!["success", "success"]
        );
        let seen = seen.lock().unwrap();
        let bodies: Vec<(&str, &str)> = seen
            .iter()
            .map(|r| {
                let (head, body) = r.split_once("\r\n\r\n").unwrap();
                (head.lines().next().unwrap(), body)
            })
            .collect();
        assert_eq!(
            bodies,
            vec![
                (
                    "POST /api/set_cell_macro HTTP/1.1",
                    r#"{"cells": [{"CiD": 0, "CmD": "mCap"}, {"CiD": 1, "CmD": "mCap"}]}"#
                ),
                (
                    "POST /api/set_cell_macro HTTP/1.1",
                    r#"{"cells": [{"CiD": 2, "CmD": "mCap"}]}"#
                ),
            ]
        );
        assert!(set_cells_macro(&base, &[1], "ach").is_err());
    }

    #[test]
    fn a_closed_port_80_is_gone() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        let p = MegaCell::with(
            "127.0.0.1".parse().unwrap(),
            port,
            Duration::from_millis(50),
        );
        let (otx, orx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let t = std::thread::spawn(move || Box::new(p).run(orx, etx));
        assert_eq!(
            erx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Gone
        );
        otx.send(Order::Close).unwrap();
        t.join().unwrap();
    }
}
