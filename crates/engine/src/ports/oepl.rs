//! An OpenEPaperLink radio (an ESP32-C6 on the agent's serial port,
//! `docs/design/prusa-sdk-extension.md`, part 15): runs the separate program `mc-oepl`
//! (`crates/oepl`, CC BY-NC-SA 4.0, a port of OpenEPaperLink's ESP32 AP `fb76dc8`) and reads its
//! JSON lines. **All of this file is ours**: starting it, reading it, starting it again. The bytes
//! to the radio are only `mc-oepl`'s (`docs/audits/oepl-v2-link.md`).
//!
//! - `{"ap_state": {"online", "state"}}` (`setAPstate`): online is `Idle`; `AP_STATE_FAILED` and
//!   `AP_STATE_REQUIRED_POWER_CYCLE` are `Error`, with OpenEPaperLink's own text for them
//!   (`wwwroot/main.js:22-31`); any other state is the radio not there ([`Event::Gone`]). The
//!   state byte is passed on in `comm_state` as OpenEPaperLink's page names it ([`STATE_TEXT`]).
//! - `{"error"}` or `mc-oepl` ending: not there; it is started again after [`RESTART`].
//! - `{"event": "Adr { src: [..], adr: [..] }"}` (a tag's check-in, `RX_CMD_ADR`): the tag in
//!   [`Telemetry::oepl_tags`] ([`tag`]), sent with every report after it.
//! - A job with `tag_mac` (part 15): its PNG as `{"image": {"mac", "w", "h", "px"}}` on `mc-oepl`'s
//!   stdin (RGB565, little-endian, hex: the AP's `TFT_eSprite` pixels); `{"xfer": {"mac", "ok"}}`
//!   ends it. A job without `tag_mac`, or while `mc-oepl` is not running, is refused. Commands are
//!   refused.

use crate::{Event, Order, Port};
use maker_connect_protocol::{CommandDone, JobEnd, MachineState, OeplTag, Telemetry};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// Ours: `mc-oepl` started again this long after it ended (as the agent's `child.rs`).
pub const RESTART: Duration = Duration::from_secs(1);
/// What a command or a job gets.
pub const NO_COMMANDS: &str = "Not Implemented";
/// What a job gets while `mc-oepl` is not running.
pub const NOT_RUNNING: &str = "the radio is not running";

/// The port of a radio, by the path of `mc-oepl` and the radio's serial port.
pub struct Oepl {
    program: PathBuf,
    serial_port: String,
}

impl Oepl {
    pub fn new(program: PathBuf, serial_port: String) -> Oepl {
        Oepl {
            program,
            serial_port,
        }
    }
}

/// `const apstate` (`ESP32_AP-Flasher/wwwroot/main.js:22-31`): each `AP_STATE_*`'s `state` text, by
/// its number (`serialap.h:5-12`).
pub const STATE_TEXT: [&str; 8] = [
    "offline, please wait...",
    "online",
    "flashing",
    "wait for reset",
    "AP requires reboot",
    "failed",
    "coming online...",
    "AP without radio",
];

/// `{"ap_state"}` as a report: its state, its problem, whether the radio counts as there.
fn ap_state(online: bool, state: u64) -> (MachineState, Option<&'static str>, bool) {
    match (online, state) {
        (true, _) => (MachineState::Idle, None, true),
        // `AP_STATE_FAILED`, `AP_STATE_REQUIRED_POWER_CYCLE` (`serialap.h:9-10`), main.js's texts
        (_, 5) => (MachineState::Error, Some("failed"), true),
        (_, 4) => (MachineState::Error, Some("AP requires reboot"), true),
        _ => (MachineState::Disconnected, None, false),
    }
}

/// `mac2hex` (`tag_db.cpp:120-123`): `"%02X%02X%02X%02X%02X%02X%02X%02X", mac[7], mac[6], mac[5],
/// mac[4], mac[3], mac[2], mac[1], mac[0]`.
fn mac2hex(mac: &[u8; 8]) -> String {
    mac.iter().rev().map(|b| format!("{b:02X}")).collect()
}

/// A check-in, `mc-oepl`'s `{"event"}` text of `Event::Adr` (`radiotransport.rs`), into `tags`,
/// heard at `now` (Unix seconds). `struct AvailDataReq` (`oepl-proto.h:74-85`, packed): `uint8_t
/// checksum; uint8_t lastPacketLQI; int8_t lastPacketRSSI; int8_t temperature; uint16_t batteryMv;
/// uint8_t hwType; uint8_t wakeupReason; uint8_t capabilities; uint16_t tagSoftwareVersion; uint8_t
/// currentChannel; uint8_t customMode;`. As `processDataReq` (`newproto.cpp:780-843`): `lastseen`
/// always, the rest only `if (eadr->adr.lastPacketRSSI != 0)`. False when it is no check-in.
// ponytail: parses the `{:?}` text mc-oepl already prints, so step 1's mc-oepl stays as deployed;
// a JSON object for the event when mc-oepl changes for the images (step 2a).
fn tag(event: &str, now: i64, tags: &mut Vec<OeplTag>) -> bool {
    let Some(rest) = event.strip_prefix("Adr {") else {
        return false;
    };
    let n: Vec<u8> = rest
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|d| d.parse().ok())
        .collect();
    let (Ok(src), Some(a)) = (<[u8; 8]>::try_from(n.get(..8).unwrap_or(&[])), n.get(8..29)) else {
        return false;
    };
    let mac = mac2hex(&src);
    let i = match tags.iter().position(|t| t.mac == mac) {
        Some(i) => i,
        None => {
            tags.push(OeplTag {
                mac,
                lqi: 0,
                rssi: 0,
                temperature: 0,
                battery_mv: 0,
                hw_type: 0,
                wakeup_reason: 0,
                capabilities: 0,
                sw_version: 0,
                channel: 0,
                last_seen: 0,
            });
            tags.len() - 1
        }
    };
    let t = &mut tags[i];
    t.last_seen = now;
    if a[2] != 0 {
        t.lqi = a[1];
        t.rssi = a[2] as i8;
        t.temperature = a[3] as i8;
        t.battery_mv = u16::from_le_bytes([a[4], a[5]]);
        t.hw_type = a[6];
        t.wakeup_reason = a[7];
        t.capabilities = a[8];
        t.sw_version = u16::from_le_bytes([a[9], a[10]]);
        t.channel = a[11];
    }
    true
}

/// A job's PNG as `mc-oepl`'s `{"image"}` line: RGB565 little-endian, in hex.
fn image_line(mac: &str, file: &std::path::Path) -> Result<String, String> {
    let p = super::dymo_cups::page::decode_png(file)?;
    let mut px = String::with_capacity(p.rgb.len() / 3 * 4);
    for c in p.rgb.as_chunks::<3>().0 {
        let v = (u16::from(c[0]) >> 3) << 11 | (u16::from(c[1]) >> 2) << 5 | u16::from(c[2]) >> 3;
        for b in v.to_le_bytes() {
            px.push_str(&format!("{b:02x}"));
        }
    }
    Ok(
        serde_json::json!({ "image": { "mac": mac, "w": p.width, "h": p.height, "px": px } })
            .to_string(),
    )
}

fn job_end(events: &Sender<Event>, id: i64, ok: bool, reason: Option<String>) {
    let _ = events.send(Event::JobEnd(JobEnd {
        id,
        ok,
        stopped: false,
        reason,
        restart_line: None,
    }));
}

/// An order; true when it is `Close`. A job goes to `stdin` (`mc-oepl` running), waiting in
/// `jobs` by its tag's address for `{"xfer"}`; a tag's newer picture replaces its older job.
fn handle(
    order: Order,
    events: &Sender<Event>,
    stdin: Option<&mut std::process::ChildStdin>,
    jobs: &mut HashMap<String, i64>,
) -> bool {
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
        Order::Job { order, file } => {
            let Some(mac) = order.tag_mac.clone() else {
                job_end(events, order.id, false, Some(NO_COMMANDS.to_owned()));
                return false;
            };
            let Some(stdin) = stdin else {
                job_end(events, order.id, false, Some(NOT_RUNNING.to_owned()));
                return false;
            };
            let sent = image_line(&mac, &file).and_then(|l| {
                writeln!(stdin, "{l}")
                    .and_then(|_| stdin.flush())
                    .map_err(|e| format!("mc-oepl: {e}"))
            });
            match sent {
                Ok(()) => {
                    if let Some(old) = jobs.insert(mac, order.id) {
                        job_end(
                            events,
                            old,
                            false,
                            Some("replaced by a newer picture".into()),
                        );
                    }
                }
                Err(e) => job_end(events, order.id, false, Some(e)),
            }
        }
        Order::SdJob { order, .. } => {
            job_end(events, order.id, false, Some(NO_COMMANDS.to_owned()));
        }
        Order::Control(_) | Order::Answer(_) => {}
    }
    false
}

/// One line of `mc-oepl`, or its end.
enum Line {
    Json(Value),
    End,
}

impl Port for Oepl {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let mut there = true;
        // The radio's last state report, sent again with the tags when one checks in.
        let mut last = Telemetry::default();
        let mut tags = Vec::new();
        let mut jobs: HashMap<String, i64> = HashMap::new();
        let gone = |problem: Option<String>, there: &mut bool, tags: &Vec<OeplTag>| {
            let _ = events.send(Event::Telemetry(Box::new(Telemetry {
                problem,
                oepl_tags: tags.clone(),
                ..Telemetry::default()
            })));
            if *there {
                *there = false;
                let _ = events.send(Event::Gone);
            }
        };
        gone(None, &mut there, &tags);
        loop {
            // stdin piped and kept: `mc-oepl` ends when it closes
            let child = Command::new(&self.program)
                .arg(&self.serial_port)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    gone(Some(format!("mc-oepl: {e}")), &mut there, &tags);
                    if wait(&orders, &events, RESTART, &mut jobs) {
                        break;
                    }
                    continue;
                }
            };
            let (tx, lines) = channel();
            let stdout = child.stdout.take().unwrap();
            let mut stdin = child.stdin.take();
            std::thread::spawn(move || {
                for l in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(v) = serde_json::from_str(&l) {
                        let _ = tx.send(Line::Json(v));
                    }
                }
                let _ = tx.send(Line::End);
            });
            let mut problem = None;
            let close = loop {
                match lines.recv_timeout(Duration::from_millis(200)) {
                    Ok(Line::Json(v)) => {
                        if let Some(e) = v["error"].as_str() {
                            problem = Some(e.to_owned());
                        }
                        let x = &v["xfer"];
                        if let Some(id) = x["mac"].as_str().and_then(|m| jobs.remove(m)) {
                            let ok = x["ok"].as_bool() == Some(true);
                            let why = (!ok).then(|| "the tag's type is not known".to_owned());
                            job_end(&events, id, ok, why);
                        }
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64);
                        if there && tag(v["event"].as_str().unwrap_or(""), now, &mut tags) {
                            last.oepl_tags = tags.clone();
                            let _ = events.send(Event::Telemetry(Box::new(last.clone())));
                        }
                        let a = &v["ap_state"];
                        if let (Some(online), Some(state)) =
                            (a["online"].as_bool(), a["state"].as_u64())
                        {
                            let (s, why, here) = ap_state(online, state);
                            if here {
                                last = Telemetry {
                                    state: s,
                                    problem: why.map(str::to_owned),
                                    comm_state: Some(
                                        STATE_TEXT
                                            .get(state as usize)
                                            .map_or_else(|| state.to_string(), |t| (*t).to_owned()),
                                    ),
                                    oepl_tags: tags.clone(),
                                    ..Telemetry::default()
                                };
                                let _ = events.send(Event::Telemetry(Box::new(last.clone())));
                                if !there {
                                    there = true;
                                    let _ = events.send(Event::Back);
                                }
                            } else {
                                gone(None, &mut there, &tags);
                            }
                        }
                    }
                    Ok(Line::End) | Err(RecvTimeoutError::Disconnected) => break false,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                let mut close = false;
                while let Ok(o) = orders.try_recv() {
                    close |= handle(o, &events, stdin.as_mut(), &mut jobs);
                }
                if close {
                    break true;
                }
            };
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            // its pictures went with it
            for (_, id) in jobs.drain() {
                job_end(&events, id, false, Some(NOT_RUNNING.to_owned()));
            }
            if close {
                break;
            }
            gone(
                Some(problem.unwrap_or_else(|| "mc-oepl ended".into())),
                &mut there,
                &tags,
            );
            if wait(&orders, &events, RESTART, &mut jobs) {
                break;
            }
        }
        crate::fail_queued_commands(&orders, &events);
    }
}

/// Orders handled for `d`; true when it is time to close.
fn wait(
    orders: &Receiver<Order>,
    events: &Sender<Event>,
    d: Duration,
    jobs: &mut HashMap<String, i64>,
) -> bool {
    let until = Instant::now() + d;
    loop {
        match orders.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(o) => {
                if handle(o, events, None, jobs) {
                    return true;
                }
            }
            Err(RecvTimeoutError::Timeout) => return false,
            Err(RecvTimeoutError::Disconnected) => return true,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in `mc-oepl`: coming online, online, then a serial error; it is started again.
    #[test]
    fn online_is_idle_an_error_is_gone_and_it_starts_again() {
        let dir = std::env::temp_dir().join(format!("oepl-port-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("mc-oepl");
        let count = dir.join("count");
        std::fs::write(
            &prog,
            format!(
                "#!/bin/sh\n[ \"$1\" = /dev/fake ] || exit 2\necho x >> {}\necho '{{\"ap_state\":{{\"online\":false,\"state\":6}}}}'\necho '{{\"ap_state\":{{\"online\":true,\"state\":1}}}}'\necho '{{\"error\":\"serial read: gone\"}}'; exit 1\n",
                count.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (otx, orx) = channel();
        let (etx, erx) = channel();
        let port = Oepl::new(prog, "/dev/fake".into());
        let t = std::thread::spawn(move || Box::new(port).run(orx, etx));
        let mut seen = Vec::new();
        while std::fs::read_to_string(&count).map_or(0, |c| c.lines().count()) < 2 {
            seen.push(erx.recv_timeout(Duration::from_secs(10)).unwrap());
        }
        otx.send(Order::Command {
            id: 3,
            action: maker_connect_protocol::Action::Gcode { text: "M1".into() },
        })
        .unwrap();
        otx.send(Order::Close).unwrap();
        t.join().unwrap();
        seen.extend(erx.try_iter());
        let _ = std::fs::remove_dir_all(&dir);
        let idle = seen.iter().position(|e| {
            matches!(e, Event::Telemetry(t) if t.state == MachineState::Idle && t.comm_state.as_deref() == Some("online"))
        });
        let back = seen.iter().position(|e| *e == Event::Back);
        assert!(idle.is_some() && back > idle, "{seen:?}");
        let error = seen.iter().position(|e| {
            matches!(e, Event::Telemetry(t) if t.problem.as_deref() == Some("serial read: gone"))
        });
        assert!(error > back, "{seen:?}");
        assert!(seen[error.unwrap()..].contains(&Event::Gone));
        assert!(
            seen.iter()
                .any(|e| matches!(e, Event::Done(d) if d.id == 3 && !d.ok))
        );
    }

    /// The check-in seen on .67 (2026-12-09, `examples/c6_live.rs`), as mc-oepl prints it.
    #[test]
    fn a_check_in_is_a_tag() {
        let ev = "Adr { src: [1, 81, 17, 147, 87, 35, 35, 120], adr: [137, 58, 191, 0, 44, 12, 88, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] }";
        let mut tags = Vec::new();
        assert!(tag(ev, 7, &mut tags));
        assert_eq!(
            tags,
            [OeplTag {
                mac: "7823235793115101".into(),
                lqi: 58,
                rssi: -65,
                temperature: 0,
                battery_mv: 3116,
                hw_type: 0x58,
                wakeup_reason: 0,
                capabilities: 0,
                sw_version: 0,
                channel: 0,
                last_seen: 7,
            }]
        );
        // RSSI 0: only `lastseen` (`newproto.cpp:780-782`); the same mac is the same tag.
        let zero = ev.replace("191, 0, 44", "0, 0, 1");
        assert!(tag(&zero, 9, &mut tags));
        assert_eq!(
            (tags.len(), tags[0].battery_mv, tags[0].last_seen),
            (1, 3116, 9)
        );
        assert!(!tag("Rdy", 9, &mut tags));
    }

    /// A job with `tag_mac`: its PNG as `{"image"}` on stdin, ended by `{"xfer"}`; without it refused.
    #[test]
    fn a_tag_picture_goes_to_stdin_and_ends_at_its_xfer() {
        let dir = std::env::temp_dir().join(format!("oepl-job-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("mc-oepl");
        let got = dir.join("stdin");
        std::fs::write(
            &prog,
            format!(
                "#!/bin/sh\necho '{{\"ap_state\":{{\"online\":true,\"state\":1}}}}'\nread l; echo \"$l\" > {}\necho '{{\"xfer\":{{\"mac\":\"782323579325B101\",\"ok\":true}}}}'\nsleep 5\n",
                got.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        // 2x1 RGB: red, white
        let png = dir.join("t.png");
        let mut e = png::Encoder::new(std::fs::File::create(&png).unwrap(), 2, 1);
        e.set_color(png::ColorType::Rgb);
        e.write_header()
            .unwrap()
            .write_image_data(&[255, 0, 0, 255, 255, 255])
            .unwrap();
        let order = |id, tag_mac: Option<&str>| Order::Job {
            order: maker_connect_protocol::JobOrder {
                id,
                name: String::new(),
                download: String::new(),
                size: 0,
                from_line: None,
                tape_mm: None,
                label_length_mm: None,
                page_size: None,
                tag_mac: tag_mac.map(str::to_owned),
            },
            file: png.clone(),
        };
        let (otx, orx) = channel();
        let (etx, erx) = channel();
        let t =
            std::thread::spawn(move || Box::new(Oepl::new(prog, "/dev/x".into())).run(orx, etx));
        while !matches!(
            erx.recv_timeout(Duration::from_secs(10)).unwrap(),
            Event::Back
        ) {}
        otx.send(order(4, None)).unwrap();
        otx.send(order(5, Some("782323579325B101"))).unwrap();
        let mut ends = Vec::new();
        while ends.len() < 2 {
            if let Event::JobEnd(j) = erx.recv_timeout(Duration::from_secs(10)).unwrap() {
                ends.push((j.id, j.ok));
            }
        }
        otx.send(Order::Close).unwrap();
        t.join().unwrap();
        let line = std::fs::read_to_string(&got).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ends, [(4, false), (5, true)]);
        // red 0xF800, white 0xFFFF, little-endian
        assert_eq!(
            line.trim(),
            r#"{"image":{"mac":"782323579325B101","w":2,"h":1,"px":"00f8ffff"}}"#
        );
    }

    #[test]
    fn failed_and_reboot_are_errors_with_their_text() {
        assert_eq!(
            ap_state(false, 5),
            (MachineState::Error, Some("failed"), true)
        );
        assert_eq!(
            ap_state(false, 4),
            (MachineState::Error, Some("AP requires reboot"), true)
        );
        assert!(!ap_state(false, 3).2);
    }
}
