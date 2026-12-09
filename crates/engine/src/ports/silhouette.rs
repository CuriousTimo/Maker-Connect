//! A Silhouette cutter (`docs/design/prusa-sdk-extension.md`, part 13): runs the separate program
//! `mc-silhouette` (`crates/silhouette`, GPL-2.0-only, a port of inkscape-silhouette `d3c97e4`)
//! once per job and reads its JSON lines. **All of this file is ours**: starting it, reading it,
//! stopping it on `Stop` (the reference has no stop: what the cutter holds it still cuts). The
//! bytes to the cutter are only `mc-silhouette`'s (`docs/audits/silhouette.md`).
//!
//! - While idle nothing is sent to the cutter (part 13, question 1); `--probe` (nothing sent) says
//!   whether a known model is on USB, every [`PROBE_INTERVAL`]: gone or back.
//! - A job: `mc-silhouette --wait-done` with the file on stdin; `{"model", "status"}`, `{"firmware"}`,
//!   `{"progress"}`, then `{"status", "bbox"}` or `{"error"}`. A refusal for no media is `Attention`
//!   until the next job; any other error ends the job not done.

use crate::{Event, Order, Port};
use maker_connect_protocol::{CommandDone, Identity, JobEnd, JobProgress, MachineState, Telemetry};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// Ours: how often `--probe` looks for the cutter (nothing is sent to it), as the scale's E5.
pub const PROBE_INTERVAL: Duration = Duration::from_secs(15);
/// `require_media_loaded`'s text for `unloaded` (`sendto_silhouette.py:481-483`).
pub const NO_MEDIA: &str = "No media is loaded. Load media into the cutter and try again.";

/// The port of a cutter, by the path of `mc-silhouette`.
pub struct Silhouette {
    program: PathBuf,
    probe_interval: Duration,
}

impl Silhouette {
    pub fn new(program: PathBuf) -> Silhouette {
        Silhouette {
            program,
            probe_interval: PROBE_INTERVAL,
        }
    }
    #[cfg(all(test, unix))]
    fn with(program: PathBuf, probe_interval: Duration) -> Silhouette {
        Silhouette {
            program,
            probe_interval,
        }
    }

    /// `--probe`: the model's name when a known cutter is on USB.
    fn probe(&self) -> Option<String> {
        let out = Command::new(&self.program)
            .arg("--probe")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let v: Value = serde_json::from_slice(&out.stdout).ok()?;
        v["model"].as_str().map(str::to_owned)
    }
}

/// What the cutter is known to be: the model, its firmware, and why it cannot work.
#[derive(Default, Clone)]
struct Known {
    model: Option<String>,
    firmware: Option<String>,
    status: Option<String>,
    problem: Option<String>,
}

fn telemetry(state: MachineState, k: &Known, job: Option<(i64, &str, u64, u64)>) -> Event {
    let identity = k.model.as_ref().map(|m| {
        let mut info = serde_json::Map::new();
        info.insert("MODEL".into(), m.clone().into());
        Identity {
            firmware_info: Some(info),
            ..Identity::default()
        }
    });
    Event::Telemetry(Box::new(Telemetry {
        state,
        firmware: k.firmware.clone(),
        problem: k.problem.clone(),
        comm_state: k.status.clone(),
        identity,
        job_id: job.map(|j| j.0),
        job: job.map(|(_, file, done, total)| JobProgress {
            file: file.to_owned(),
            done,
            total,
            elapsed_s: None,
            remaining_s: None,
        }),
        ..Telemetry::default()
    }))
}

fn refuse(order: Order, events: &Sender<Event>) {
    match order {
        Order::Command { id, .. } => {
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: false,
                reason: Some("Not Implemented".to_owned()),
                output: Vec::new(),
            }));
        }
        Order::SdJob { order, .. } => {
            crate::refuse_sd_job(&order, "a cutter has no SD card", events)
        }
        _ => {}
    }
}

/// One line of `mc-silhouette`, or its end.
enum Line {
    Json(Value),
    End,
}

impl Silhouette {
    /// One job; returns the state after it (`Attention` with no media, else `Idle`).
    fn job(
        &self,
        order: &maker_connect_protocol::JobOrder,
        file: &PathBuf,
        k: &mut Known,
        orders: &Receiver<Order>,
        events: &Sender<Event>,
    ) -> Option<bool> {
        let end = |ok: bool, stopped: bool, reason: Option<String>| {
            let _ = events.send(Event::JobEnd(JobEnd {
                id: order.id,
                ok,
                stopped,
                reason,
                restart_line: None,
            }));
        };
        let stdin = match std::fs::File::open(file) {
            Ok(f) => f,
            Err(e) => {
                end(false, false, Some(e.to_string()));
                return Some(false);
            }
        };
        let mut child: Child = match Command::new(&self.program)
            .arg("--wait-done")
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                end(false, false, Some(format!("mc-silhouette: {e}")));
                return Some(false);
            }
        };
        let (tx, lines) = channel();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for l in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&l) {
                    let _ = tx.send(Line::Json(v));
                }
            }
            let _ = tx.send(Line::End);
        });
        k.problem = None;
        let name = order.name.as_str();
        let _ = events.send(telemetry(
            MachineState::Busy,
            k,
            Some((order.id, name, 0, 0)),
        ));
        let mut result: Option<Value> = None;
        let mut stopped = false;
        loop {
            match lines.recv_timeout(Duration::from_millis(200)) {
                Ok(Line::Json(v)) => {
                    if let Some(m) = v["model"].as_str() {
                        k.model = Some(m.to_owned());
                    }
                    if v.get("firmware").is_some() {
                        k.firmware = v["firmware"].as_str().map(|s| s.trim().to_owned());
                    }
                    if let Some(s) = v["status"].as_str() {
                        k.status = Some(s.to_owned());
                    }
                    let (done, total) = (v["progress"][0].as_u64(), v["progress"][1].as_u64());
                    let progress = done.zip(total).unwrap_or((0, 0));
                    if v.get("bbox").is_some() || v.get("error").is_some() {
                        result = Some(v);
                    } else {
                        let _ = events.send(telemetry(
                            MachineState::Busy,
                            k,
                            Some((order.id, name, progress.0, progress.1)),
                        ));
                    }
                }
                Ok(Line::End) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            while let Ok(o) = orders.try_recv() {
                match o {
                    Order::Control(maker_connect_protocol::JobControl::Stop) => {
                        let _ = child.kill();
                        stopped = true;
                    }
                    Order::Close => {
                        let _ = child.kill();
                        let _ = child.wait();
                        end(false, true, None);
                        return None;
                    }
                    Order::Job { order: other, .. } => {
                        let _ = events.send(Event::JobEnd(JobEnd {
                            id: other.id,
                            ok: false,
                            stopped: false,
                            reason: Some("Already printing".into()),
                            restart_line: None,
                        }));
                    }
                    other => refuse(other, events),
                }
            }
        }
        let _ = child.wait();
        if stopped {
            end(false, true, None);
            return Some(false);
        }
        match result {
            Some(v) if v.get("error").is_some() => {
                let e = v["error"].as_str().unwrap_or("").to_owned();
                let no_media = e == NO_MEDIA;
                if no_media {
                    k.status = Some("unloaded".into());
                    k.problem = Some(e.clone());
                }
                end(false, false, Some(e));
                Some(no_media)
            }
            Some(_) => {
                end(true, false, None);
                Some(false)
            }
            None => {
                end(
                    false,
                    false,
                    Some("mc-silhouette ended without an answer".into()),
                );
                Some(false)
            }
        }
    }
}

impl Port for Silhouette {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let mut k = Known::default();
        let mut there: Option<bool> = None;
        let mut attention = false;
        loop {
            let model = self.probe();
            match (&model, there) {
                (None, Some(false)) => {}
                (None, _) => {
                    there = Some(false);
                    let _ = events.send(Event::Gone);
                }
                (Some(m), _) => {
                    if there == Some(false) {
                        let _ = events.send(Event::Back);
                    }
                    there = Some(true);
                    k.model = Some(m.clone());
                    let state = if attention {
                        MachineState::Attention
                    } else {
                        MachineState::Idle
                    };
                    let _ = events.send(telemetry(state, &k, None));
                }
            }
            match orders.recv_timeout(self.probe_interval) {
                Ok(Order::Close) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(Order::Job { order, file }) => {
                    match self.job(&order, &file, &mut k, &orders, &events) {
                        None => return,
                        Some(a) => attention = a,
                    }
                }
                Ok(other) => refuse(other, &events),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in `mc-silhouette`: `--probe` finds a Portrait 4; a job prints the lines given.
    fn program(dir: &std::path::Path, job_lines: &str) -> PathBuf {
        let p = dir.join("mc-silhouette");
        std::fs::write(
            &p,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --probe ]; then echo '{{\"model\":\"Silhouette_Portrait4\"}}'; exit 0; fi\ncat > /dev/null\n{job_lines}\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn run_job(name: &str, lines: &str) -> (Vec<Event>, JobEnd) {
        let dir =
            std::env::temp_dir().join(format!("silhouette-port-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prog = program(&dir, lines);
        let file = dir.join("job.json");
        std::fs::write(&file, "{}").unwrap();
        let (otx, orx) = channel();
        let (etx, erx) = channel();
        let port = Silhouette::with(prog, Duration::from_millis(50));
        let t = std::thread::spawn(move || Box::new(port).run(orx, etx));
        let order = maker_connect_protocol::JobOrder {
            id: 7,
            name: "/cuts/a.json".into(),
            download: String::new(),
            size: 2,
            from_line: None,
            tape_mm: None,
            label_length_mm: None,
            page_size: None,
            tag_mac: None,
        };
        otx.send(Order::Job { order, file }).unwrap();
        let mut seen = Vec::new();
        let end = loop {
            match erx.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::JobEnd(e) => break e,
                e => seen.push(e),
            }
        };
        // the next probe's telemetry says the state after the job
        loop {
            if let Event::Telemetry(t) = erx.recv_timeout(Duration::from_secs(5)).unwrap() {
                seen.push(Event::Telemetry(t));
                break;
            }
        }
        otx.send(Order::Close).unwrap();
        t.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (seen, end)
    }

    #[test]
    fn a_job_runs_and_ends_done() {
        let (seen, end) = run_job(
            "done",
            r#"echo '{"model":"Silhouette_Portrait4","status":"ready"}'
echo '{"firmware":"Portrait 4 V1.05 "}'
echo '{"progress":[1,1]}'
echo '{"status":"ready","bbox":[1,1,2,2],"count":3}'"#,
        );
        assert!(end.ok, "{end:?}");
        let busy = seen.iter().any(|e| {
            matches!(e, Event::Telemetry(t) if t.state == MachineState::Busy && t.job_id == Some(7)
            && t.firmware.as_deref() == Some("Portrait 4 V1.05"))
        });
        assert!(busy);
        let Some(Event::Telemetry(last)) = seen.last() else {
            panic!()
        };
        assert_eq!(last.state, MachineState::Idle);
        assert_eq!(
            last.identity
                .as_ref()
                .unwrap()
                .firmware_info
                .as_ref()
                .unwrap()["MODEL"],
            "Silhouette_Portrait4"
        );
    }

    #[test]
    fn no_media_is_attention_until_the_next_job() {
        let (seen, end) = run_job(
            "no-media",
            &format!(
                "echo '{{\"model\":\"Silhouette_Portrait4\",\"status\":\"unloaded\"}}'\necho '{{\"error\":\"{NO_MEDIA}\"}}'; exit 1"
            ),
        );
        assert!(!end.ok);
        assert_eq!(end.reason.as_deref(), Some(NO_MEDIA));
        let Some(Event::Telemetry(last)) = seen.last() else {
            panic!()
        };
        assert_eq!(last.state, MachineState::Attention);
        assert_eq!(last.comm_state.as_deref(), Some("unloaded"));
    }

    #[test]
    fn an_error_ends_the_job_not_done() {
        let (seen, end) = run_job(
            "error",
            r#"echo '{"error":"write 5 bytes failed: r=0"}'; exit 1"#,
        );
        assert!(!end.ok && !end.stopped);
        assert_eq!(end.reason.as_deref(), Some("write 5 bytes failed: r=0"));
        let Some(Event::Telemetry(last)) = seen.last() else {
            panic!()
        };
        assert_eq!(last.state, MachineState::Idle);
    }
}
