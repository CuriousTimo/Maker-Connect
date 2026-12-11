//! A Silhouette cutter on the agent's USB (`docs/design/prusa-sdk-extension.md`, part 13): the port
//! `maker_connect_engine::ports::silhouette`, which runs `mc-silhouette` per job, hosted on the SDK
//! as the laser is. A job file comes by `START_CONNECT_DOWNLOAD` with `printing: false` into the
//! storage `cuts`, then `START_PRINT` with its `path`; `STOP_PRINT` ends `mc-silhouette`.

use super::Agent;
use maker_connect_engine::{Order, Report};
use maker_connect_protocol::{JobControl, JobOrder, MachineState};
use maker_connect_sdk::command::{Command, CommandHandler, Finish, HandlerError};
use maker_connect_sdk::consts::{self, Source, State};
use maker_connect_sdk::models::Kwargs;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

fn failed_text(text: &str) -> HandlerError {
    HandlerError::Failed(text.to_owned())
}

/// Its storage, the folder its job files are in.
pub(crate) const STORAGE: &str = "cuts";

/// `mc-silhouette` beside the agent's own program (`docs/rules/drivers.md`): named as the agent is
/// (a release's `maker-connect-agent-linux-aarch64` has `mc-silhouette-linux-aarch64` beside it,
/// `scripts/build-release.sh`), else as cargo builds it.
pub(crate) fn program() -> PathBuf {
    program_named("mc-silhouette")
}

/// A program of ours beside the agent's (`mc-silhouette`, `mc-oepl`), found as [`program`] finds it.
pub(crate) fn program_named(name: &str) -> PathBuf {
    beside(&std::env::current_exe().unwrap_or_default(), name)
}

fn beside(agent: &std::path::Path, name: &str) -> PathBuf {
    let plain = agent.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    agent
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("maker-connect-agent-"))
        .map(|rest| agent.with_file_name(format!("{name}-{rest}")))
        .filter(|p| p.is_file())
        .unwrap_or(plain)
}

/// Part 13: `START_PRINT` and `STOP_PRINT`; pause and resume are left to the SDK's "Not Implemented".
pub(crate) fn setup(agent: &Arc<Agent>, command: &Command) {
    let me = agent.clone();
    let h: CommandHandler = Arc::new(move |cmd| start_print(&me, cmd));
    command.set_handler(consts::Command::StartPrint, h);
    let me = agent.clone();
    let h: CommandHandler = Arc::new(move |_| stop_print(&me));
    command.set_handler(consts::Command::StopPrint, h);
}

/// Part 13's table: a job's end held for `PRINT_END_TIMEOUT` (part 9's, PrusaLink's), else the
/// port's state (`Busy` in a job, `Attention` after a job found no media).
pub(crate) fn state(agent: &Agent, report: Option<&Report>) -> State {
    if let Some((end, at, _)) = *agent.cut_end.lock().unwrap()
        && at.elapsed() <= crate::marlin::PRINT_END_TIMEOUT
    {
        return end;
    }
    port_state(report)
}

fn port_state(report: Option<&Report>) -> State {
    match report.map(|r| r.telemetry.state) {
        Some(MachineState::Busy) => State::Printing,
        Some(MachineState::Attention) => State::Attention,
        Some(MachineState::Error) => State::Error,
        _ => State::Idle,
    }
}

/// Part 13: `job_id`, `progress` (only where `mc-silhouette` reports it) and `machine_state`.
pub(crate) fn telemetry(t: &maker_connect_protocol::Telemetry) -> Kwargs {
    let mut kwargs = Kwargs::new();
    if let Some(job) = &t.job
        && let Some(progress) = (job.done * 100).checked_div(job.total)
    {
        kwargs.insert("progress".into(), progress.into());
    }
    if let Some(id) = t.job_id {
        kwargs.insert("job_id".into(), id.into());
    }
    if let Some(s) = &t.comm_state {
        kwargs.insert("machine_state".into(), Value::from(s.as_str()));
    }
    kwargs
}

/// Once a second: `INFO` again when the model or firmware changed, then `STATE_CHANGED`.
pub(crate) fn tick(agent: &Agent, report: &Report) {
    let firmware = crate::marlin::Firmware {
        name: report.telemetry.firmware.clone(),
        info: report
            .telemetry
            .identity
            .as_ref()
            .and_then(|i| i.firmware_info.clone()),
        capabilities: None,
        area: None,
        ..Default::default()
    };
    if firmware.info.is_some() && agent.firmware.lock().unwrap().as_ref() != Some(&firmware) {
        *agent.firmware.lock().unwrap() = Some(firmware);
        crate::info_changed(agent);
    }
    let job = agent.label.lock().unwrap().as_ref().map(|(job, _)| *job);
    if let Some(job) = job
        && let Some(end) = report.job_ends.iter().find(|e| e.id == job).cloned()
    {
        if let Some(id) = *agent.dymo.lock().unwrap() {
            let _ = agent
                .engine
                .lock()
                .unwrap()
                .reported(id, 0, report.job_ends.len());
        }
        let held = if end.ok {
            State::Finished
        } else if end.stopped {
            State::Stopped
        } else {
            State::Error
        };
        log::info!(
            "cut {job}: {}",
            end.reason.as_deref().unwrap_or(held.value())
        );
        *agent.cut_end.lock().unwrap() = Some((held, Instant::now(), end.reason));
        *agent.label.lock().unwrap() = None;
        agent.printing.store(false, Ordering::SeqCst);
    }
    let now = state(agent, Some(report));
    if *agent.last_state.lock().unwrap() != Some(now) {
        let held = agent.cut_end.lock().unwrap().clone();
        let reason = match held {
            Some((end, _, reason)) if end == now => reason,
            _ => report.telemetry.problem.clone(),
        };
        crate::set_state(agent, now, reason.as_deref());
    }
}

fn start_print(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let kwargs = cmd
        .kwargs()
        .filter(maker_connect_sdk::util::py_truthy)
        .ok_or_else(|| HandlerError::Failed("AssertionError()".into()))?;
    let Some(path) = kwargs.get("path").and_then(Value::as_str) else {
        return Err(HandlerError::Failed("KeyError('path')".into()));
    };
    if agent.label.lock().unwrap().is_some() {
        return Err(failed_text("Already printing"));
    }
    *agent.cut_end.lock().unwrap() = None;
    let file = path
        .strip_prefix(&format!("/{STORAGE}/"))
        .map(|rest| agent.dir.join(STORAGE).join(rest))
        .filter(|f| f.is_file())
        .ok_or_else(|| failed_text(&format!("The file at {path} does not exist.")))?;
    let Some(id) = *agent.dymo.lock().unwrap() else {
        return Err(failed_text("the cutter module is off"));
    };
    let job = cmd.command_id();
    let order = JobOrder {
        id: job,
        name: path.to_owned(),
        download: String::new(),
        size: std::fs::metadata(&file).map_or(0, |m| m.len()),
        from_line: None,
        tape_mm: None,
        label_length_mm: None,
        page_size: None,
        tag_mac: None,
    };
    *agent.label.lock().unwrap() = Some((job, file.clone()));
    agent.printing.store(true, Ordering::SeqCst);
    if agent
        .engine
        .lock()
        .unwrap()
        .send(id, Order::Job { order, file })
        .is_err()
    {
        *agent.label.lock().unwrap() = None;
        agent.printing.store(false, Ordering::SeqCst);
        return Err(failed_text("the cutter port has ended"));
    }
    log::info!("cut {job}: {path} to the cutter");
    Ok(Finish::new(Source::Connect))
}

fn stop_print(agent: &Agent) -> Result<Finish, HandlerError> {
    if let Some(id) = *agent.dymo.lock().unwrap() {
        let _ = agent
            .engine
            .lock()
            .unwrap()
            .send(id, Order::Control(JobControl::Stop));
    }
    Ok(Finish::new(Source::Connect))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maker_connect_protocol::{JobProgress, Telemetry};

    #[test]
    fn mc_silhouette_is_found_beside_the_agent_as_named() {
        let dir = std::env::temp_dir().join(format!("mc-beside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let agent = dir.join("maker-connect-agent-linux-aarch64");
        let plain = dir.join(format!("mc-silhouette{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(beside(&agent, "mc-silhouette"), plain);
        std::fs::write(dir.join("mc-silhouette-linux-aarch64"), b"").unwrap();
        assert_eq!(
            beside(&agent, "mc-silhouette"),
            dir.join("mc-silhouette-linux-aarch64")
        );
        assert_eq!(
            beside(&dir.join("maker-connect-agent"), "mc-silhouette"),
            plain
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn states_and_telemetry_are_part_13s() {
        let r = |state| Report {
            telemetry: Telemetry {
                state,
                ..Telemetry::default()
            },
            ..Report::default()
        };
        assert_eq!(port_state(Some(&r(MachineState::Idle))), State::Idle);
        assert_eq!(port_state(Some(&r(MachineState::Busy))), State::Printing);
        assert_eq!(
            port_state(Some(&r(MachineState::Attention))),
            State::Attention
        );
        assert_eq!(port_state(None), State::Idle);
        let t = Telemetry {
            job: Some(JobProgress {
                file: "a".into(),
                done: 1,
                total: 1,
                elapsed_s: None,
                remaining_s: None,
            }),
            job_id: Some(9),
            comm_state: Some("moving".into()),
            ..Telemetry::default()
        };
        let k = telemetry(&t);
        assert_eq!(
            (k["progress"].as_u64(), k["job_id"].as_i64()),
            (Some(100), Some(9))
        );
        assert_eq!(k["machine_state"], "moving");
    }
}
