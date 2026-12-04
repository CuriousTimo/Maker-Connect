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
//! Ours: the slots as sent (part 12, question 2 open); the state `Idle` while it answers (question 3
//! open). `SLOT_ACTION` (question 1, owner 2026-12-04) with `mCap` or `stop`: megacnc's macro path;
//! any other command is "Not Implemented".
//! Not ported: the database (slots, cells, test data), `set_cell`, settings, the `McC` model, the
//! plain `MCC`'s `act`.

use crate::{Event, Order, Port};
use maker_connect_protocol::{Action, CellReading, CommandDone, JobEnd, MachineState, Telemetry};
use serde_json::Value;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// `api.py:4` `API_TIMEOUT = 5`.
pub const API_TIMEOUT: Duration = Duration::from_secs(5);
/// `functions.py:65` `sock.settimeout(1)`.
pub const PORTSCAN_TIMEOUT: Duration = Duration::from_secs(1);
/// `settings.py:179` `'schedule': 5.0`.
pub const PACE: Duration = Duration::from_secs(5);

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
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: failed.is_none(),
                reason: failed,
                output: result.unwrap_or_default(),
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
                        state: MachineState::Idle,
                        firmware: who["FwV"].as_str().map(str::to_owned),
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
