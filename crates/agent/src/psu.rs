//! A Riden RD6006 bench power supply on the agent's USB (`docs/design/prusa-sdk-extension.md`, part 11):
//! the port `maker_connect_engine::ports::riden` (riden-dongle `1ebbc768`) hosted on the SDK as the
//! laser is. Its states, nine telemetry keys and `SET_VALUE` with `voltage_set`, `current_set` or
//! `output_on`, one per command, as PrusaLink's `SetValue` takes exactly one (`command_handlers.py:395-426`).

use super::Agent;
use maker_connect_engine::Report;
use maker_connect_engine::ports::megacell;
use maker_connect_protocol::{Action, MachineState, Telemetry};
use maker_connect_sdk::command::{Command, CommandHandler, Finish, HandlerError};
use maker_connect_sdk::consts::{self, Source, State};
use maker_connect_sdk::models::Kwargs;
use serde_json::Value;
use std::sync::Arc;

/// Part 11: `SET_VALUE` on the SDK.
pub(crate) fn setup(agent: &Arc<Agent>, command: &Command) {
    let me = agent.clone();
    let h: CommandHandler = Arc::new(move |cmd| set_value(&me, cmd));
    command.set_handler(consts::Command::SetValue, h);
}

fn failed(text: &str) -> HandlerError {
    HandlerError::Failed(text.to_owned())
}

/// Part 11's kwargs, one per command (PrusaLink: "SET_VALUE needs exactly one value").
fn set_value(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let params = match cmd.kwargs() {
        Some(Value::Object(map)) => map,
        _ => Default::default(),
    };
    if params.len() != 1 {
        return Err(failed("SET_VALUE needs exactly one value"));
    }
    let (key, value) = params.iter().next().unwrap();
    let value = match (key.as_str(), value) {
        ("output_on", Value::Bool(b)) => f64::from(u8::from(*b)),
        (
            "voltage_set" | "current_set" | "over_voltage_protection" | "over_current_protection",
            v,
        ) => v
            .as_f64()
            .ok_or_else(|| failed(&format!("'{key}' has to be a number")))?,
        ("output_on", _) => return Err(failed("'output_on' has to be true or false")),
        _ => return Err(failed(&format!("Can't set unknown value '{key}'"))),
    };
    let action = Action::PsuSet {
        key: key.clone(),
        value,
    };
    match crate::run_action(agent, cmd.command_id(), action) {
        Ok(Ok(_)) => Ok(Finish::new(Source::Connect)),
        Ok(Err(reason)) => Err(failed(&reason)),
        Err(crate::Gone::Off) => Err(failed("the power supply module is off")),
        Err(crate::Gone::Ended) => Err(failed("the power supply port has ended")),
    }
}

/// Part 16, step 3: `SET_VALUE` on the SDK for a ZOYI meter; the port checks the kwarg and its value.
pub(crate) fn setup_meter(agent: &Arc<Agent>, command: &Command) {
    let me = agent.clone();
    let h: CommandHandler = Arc::new(move |cmd| meter_set(&me, cmd));
    command.set_handler(consts::Command::SetValue, h);
}

fn meter_set(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let params = match cmd.kwargs() {
        Some(Value::Object(map)) => map,
        _ => Default::default(),
    };
    if params.len() != 1 {
        return Err(failed("SET_VALUE needs exactly one value"));
    }
    let (key, value) = params.into_iter().next().unwrap();
    match crate::run_action(agent, cmd.command_id(), Action::MeterSet { key, value }) {
        Ok(Ok(_)) => Ok(Finish::new(Source::Connect)),
        Ok(Err(reason)) => Err(failed(&reason)),
        Err(crate::Gone::Off) => Err(failed("the meter module is off")),
        Err(crate::Gone::Ended) => Err(failed("the meter port has ended")),
    }
}

/// Part 16, step 3: the meter's answers as read, each key once asked.
pub(crate) fn meter(t: &Telemetry) -> Kwargs {
    let mut k = Kwargs::new();
    if let Some(m) = &t.openosc {
        for (key, v) in [
            ("dmm_result", &m.dmm_result),
            ("dmm_statistics", &m.dmm_statistics),
            ("dmm_ranges", &m.dmm_ranges),
            ("dmm_temperature_unit", &m.dmm_temperature_unit),
        ] {
            if let Some(v) = v {
                k.insert(key.into(), v.as_str().into());
            }
        }
        for (key, v) in [
            ("generator", &m.generator),
            ("scope_state", &m.scope_state),
            ("scope_measurements", &m.scope_measurements),
            ("scope_analysis", &m.scope_analysis),
            ("scope_calibration", &m.scope_calibration),
        ] {
            if let Some(v) = v {
                k.insert(key.into(), serde_json::to_value(v).unwrap_or_default());
            }
        }
    }
    k
}

/// Part 12: `SLOT_ACTION` on the SDK (owner 2026-12-04, "ja, a) SLOT_ACTION").
pub(crate) fn setup_cells(agent: &Arc<Agent>, command: &Command) {
    let me = agent.clone();
    let h: CommandHandler = Arc::new(move |cmd| slot_action(&me, cmd));
    command.set_handler(consts::Command::SlotAction, h);
}

/// Part 12's kwargs: `slots`, numbered 1-16 as on the charger, and `action`, `mCap` or `stop`.
fn slot_action(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let kwargs = cmd.kwargs().unwrap_or_default();
    let slots: Vec<u8> = kwargs["slots"]
        .as_array()
        .filter(|s| !s.is_empty())
        .and_then(|s| {
            s.iter()
                .map(|n| n.as_u64().filter(|n| (1..=16).contains(n)).map(|n| n as u8))
                .collect()
        })
        .ok_or_else(|| failed("'slots' has to be a list of slots 1 to 16"))?;
    let command = match kwargs["action"].as_str() {
        Some(a @ ("mCap" | "stop")) => a.to_owned(),
        _ => return Err(failed("'action' has to be mCap or stop")),
    };
    match crate::run_action(
        agent,
        cmd.command_id(),
        Action::SlotAction { slots, command },
    ) {
        Ok(Ok(output)) => Ok(slot_finish(&output)),
        Ok(Err(reason)) => Err(failed(&reason)),
        Err(crate::Gone::Off) => Err(failed("the charger is off")),
        Err(crate::Gone::Ended) => Err(failed("the charger's port has ended")),
    }
}

/// `FINISHED` with each slot's profile read at an `mCap` start as `profiles` in its `data` (ours,
/// owner 2026-12-04, "ja, a) per slot bij de start"); the SDK's own `FINISHED` when none was read.
fn slot_finish(output: &[String]) -> Finish {
    let profiles: Vec<Value> = output
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v.get(megacell::PROFILE_KEY).cloned())
        .collect();
    let mut finish = Finish::new(Source::Connect);
    if !profiles.is_empty() {
        finish.kwargs.insert("profiles".into(), profiles.into());
    }
    finish
}

/// Part 12: the charger's slots as `cells`, each object with `get_cells_info`'s keys as sent.
pub(crate) fn cells(t: &Telemetry) -> Kwargs {
    let mut k = Kwargs::new();
    if let Some(c) = &t.cells {
        k.insert("cells".into(), serde_json::to_value(c).unwrap_or_default());
    }
    k
}

/// Part 8: a scale's three keys, left out while there is no reading.
pub(crate) fn scale(t: &Telemetry) -> Kwargs {
    let mut k = Kwargs::new();
    if let Some(r) = &t.scale {
        k.insert("weight".into(), r.weight.into());
        k.insert("weight_unit".into(), r.unit_name.clone().into());
        k.insert("scale_status".into(), r.status.into());
    }
    k
}

/// Part 11's states (and part 12's): as the port says them.
pub(crate) fn state(report: Option<&Report>) -> State {
    match report.map(|r| r.telemetry.state) {
        Some(MachineState::Attention) => State::Attention,
        Some(MachineState::Busy) => State::Busy,
        _ => State::Idle,
    }
}

/// The supply's firmware (register 3) as `INFO`'s `firmware`, as the laser's: when it changes.
pub(crate) fn firmware(agent: &Agent, report: &Report) {
    let firmware = crate::marlin::Firmware {
        name: report.telemetry.firmware.clone(),
        ..Default::default()
    };
    if firmware.name.is_some() && agent.firmware.lock().unwrap().as_ref() != Some(&firmware) {
        *agent.firmware.lock().unwrap() = Some(firmware);
        crate::info_changed(agent);
    }
}

/// Part 11's nine keys, while there is a reading.
pub(crate) fn telemetry(t: &Telemetry) -> Kwargs {
    let mut k = Kwargs::new();
    if let Some(p) = &t.psu {
        k.insert("voltage_set".into(), p.voltage_set.into());
        k.insert("current_set".into(), p.current_set.into());
        k.insert("voltage_out".into(), p.voltage_out.into());
        k.insert("current_out".into(), p.current_out.into());
        k.insert("power_out".into(), p.power_out.into());
        k.insert("voltage_in".into(), p.voltage_in.into());
        k.insert("output_on".into(), p.output_on.into());
        k.insert("output_mode".into(), p.output_mode.into());
        k.insert("protection".into(), p.protection.into());
        if let Some(v) = p.over_voltage_protection {
            k.insert("over_voltage_protection".into(), v.into());
        }
        if let Some(v) = p.over_current_protection {
            k.insert("over_current_protection".into(), v.into());
        }
    }
    k
}
