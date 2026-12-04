//! PrusaLink's `printer_adapter/command_handlers.py` (`reference/Prusa-Link`, `1424f4a`):
//! Implements all command PrusaLink command handlers. Start, pause, resume and stop print as well
//! as one for executing arbitrary gcodes, resetting the printer and sending the job info (#254,
//! section H1).
//!
//! **Differences:**
//! 1. The commands take a [`CommandContext`] (`command.rs`, difference 1).
//! 2. A Python subclass chain (`TryUntilState` -> `StopPrint`, `FilamentCommand` ->
//!    `LoadFilament`, `StartPrint` -> `RePrint`) is a type per command with the shared code in
//!    functions ([`try_until_state`], [`prepare_for_load_unload`], [`StartPrint`]'s methods).
//! 3. `monotonic()` and `time()` are the process's clocks; the tests that patch them check the
//!    results the source's tests check.
//! 4. The handlers a command adds to the parser hold an [`Event`] of their own, as the source's
//!    closures do.
//! 5. `ResetPrinter` calls `change_reset_mode` through its [`ChangeResetMode`] field
//!    ([`change_reset_mode`] unless a test sets it), as PrusaLink's tests patch the module's
//!    `change_reset_mode`.
//!
//! **Not covered:**
//! - `check_update_prusalink`, `update_prusalink` and `UpgradeLink` (`:53-66`, `:589-608`):
//!   PrusaLink updating itself with `pip`; the agent is updated by Maker Connect.
//! - logging (`log.debug`, `log.warning`, `log.info`): kept as comments.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::consts::{Event as EventConst, Source, State};
use serde_json::{Map, Value, json};

use super::blinker::Receiver;
use super::command::{CommandBase, CommandContext, CommandError, CommandRun};
use super::consts::{
    LIMITS_MK3, PRINTER_BOOT_WAIT, QUIT_INTERVAL, RESET_PIN, SERIAL_QUEUE_TIMEOUT,
    STATE_CHANGE_TIMEOUT,
};
use super::helpers::{enqueue_instruction, enqueue_list_from_str};
use super::model::Model;
use super::model_classes::{EEPROMParams, JobState, PPData};
use super::regular_expressions::{
    D3_OUTPUT_REGEX, OPEN_RESULT_REGEX, PRINTER_BOOT_REGEX, REJECTION_REGEX, RESET_ACTIVATED_REGEX,
    RESET_DEACTIVATED_REGEX,
};
use super::sd_card::PurePath;
use super::serial_parser::{Fired, Handler};
use super::state_manager::{StateChange, StateChanged};
use super::util::{file_is_on_sd, get_d3_code, parse_little_endian_uint32, round_to_five, time};
use crate::ports::python::py_threading::Event;

/// `time.monotonic()`
fn monotonic() -> f64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_secs_f64()
}

fn failed(message: impl Into<String>) -> CommandError {
    CommandError::Failed(message.into())
}

/// `model.<module>`'s data, `AttributeError` until it is set.
fn module<T>(
    model: &super::heap::Shared<Model>,
    name: &str,
    field: impl Fn(&Model) -> &Option<super::heap::Shared<T>>,
) -> Result<super::heap::Shared<T>, PyErr> {
    let model = model.lock().unwrap();
    Model::get(field(&model), name).cloned()
}

/// `change_reset_mode(model, serial_adapter, serial_parser, quit_evt, timeout=1, enable=True)`
/// (`:68-113`): Used for enabling or disabling the reset signal propagation of the printer USB
/// interface chip. DTR -> reset line
pub fn change_reset_mode(
    context: &CommandContext,
    quit_evt: &Event,
    timeout: f64,
    enable: bool,
) -> Result<(), CommandError> {
    let serial_adapter = module(&context.model, "serial_adapter", |m| &m.serial_adapter)?;
    {
        let data = serial_adapter.lock().unwrap();
        // The reset disabling is off - ignore the command
        if !data.reset_disabling {
            return Ok(());
        }
        // Already set to the target state, return early
        if data.resets_enabled == Some(enable) {
            return Ok(());
        }

        // Cannot disable resets from the gpio pins, give up early
        let usable = data
            .using_port
            .as_ref()
            .is_some_and(|port| !port.lock().unwrap().is_rpi_port);
        if !usable {
            return Ok(());
        }
    }

    let times_out_at = monotonic() + timeout;
    let event = Arc::new(Event::new());

    let fired = event.clone();
    let waiter: Handler = Arc::new(move |_: &Fired| {
        // Stops the wait for printer boot
        fired.set();
    });

    let confirm_regex = if enable {
        &*RESET_ACTIVATED_REGEX
    } else {
        &*RESET_DEACTIVATED_REGEX
    };
    context
        .serial_parser
        .add_decoupled_handler(confirm_regex, &waiter)?;

    if enable {
        context.serial_adapter.enable_dtr_resets()?;
    } else {
        context.serial_adapter.disable_dtr_resets()?;
    }

    while !quit_evt.is_set() && monotonic() < times_out_at {
        if event.wait(Some(QUIT_INTERVAL)) {
            break;
        }
    }

    context
        .serial_parser
        .remove_handler(confirm_regex, &waiter)?;

    if monotonic() > times_out_at {
        return Err(failed("Failed disabling USB DTR resets"));
    }

    serial_adapter.lock().unwrap().resets_enabled = Some(enable);
    Ok(())
}

/// `TryUntilState._try_until_state(gcode, desired_states)` (`:129-183`): Sends a gcode in hopes
/// of reaching a desired_state. `right_state` is the command's own event (`:127`).
pub fn try_until_state(
    base: &CommandBase,
    right_state: &Arc<Event>,
    gcode: &str,
    desired_states: &[State],
) -> Result<(), CommandError> {
    let context = &base.context;
    let state_manager = &context.state_manager;

    let desired: HashSet<State> = desired_states.iter().copied().collect();
    let state_changed: Arc<Receiver<StateChanged>> = {
        let desired = desired.clone();
        let right_state = right_state.clone();
        Arc::new(move |change: &StateChanged| {
            // Reacts to every state change, if the desired state has been reached, stops the wait
            // by setting an event
            if desired.contains(&change.to_state) {
                right_state.set();
            }
        })
    };

    if !desired.contains(&state_manager.get_state()) {
        let to_states = desired_states
            .iter()
            .map(|state| (*state, Some(base.source)))
            .collect();
        state_manager.expect_change(StateChange::new(
            base.command_id,
            Some(to_states),
            None,
            None,
            None,
            false,
        ));
    }
    let state_names = desired_states
        .iter()
        .map(|state| state.value())
        .collect::<Vec<_>>()
        .join(", ");

    // log.debug("Trying to get to one of %s states.", state_names)

    state_manager
        .state_changed_signal()
        .connect(&state_changed, false);

    let result = (|| -> Result<bool, CommandError> {
        base.do_instruction(gcode)?;

        // Wait max n seconds for the desired state
        let wait_until = time() + STATE_CHANGE_TIMEOUT as f64;
        let mut succeeded = false;

        // Crush an edge case where we already are in the desired state
        let current_state = module(&context.model, "state_manager", |m| &m.state_manager)?
            .lock()
            .unwrap()
            .current_state;
        if desired.contains(&current_state) {
            right_state.set();
        }

        while !base.quit_evt.is_set() && time() < wait_until && !succeeded {
            succeeded = right_state.wait(Some(QUIT_INTERVAL));
        }
        Ok(succeeded)
    })();

    // `connect(state_changed)` holds the local function weakly (blinker's default), so when the
    // wait raises it is gone with the frame; the disconnect and `stop_expecting_change` after the
    // wait are not reached then (no `finally`).
    state_manager
        .state_changed_signal()
        .disconnect(&state_changed);
    let succeeded = result?;
    state_manager.stop_expecting_change();

    if !succeeded {
        // log.debug("Could not get from %s to one of these: %s", ...)
        return Err(failed(format!(
            "Couldn't get to any of {state_names} states."
        )));
    }
    Ok(())
}

/// Declares a command type: its base, `command_name` and how it is made.
macro_rules! command {
    ($(#[$doc:meta])* $name:ident, $command_name:expr $(, $field:ident: $ty:ty)*) => {
        $(#[$doc])*
        pub struct $name {
            pub base: CommandBase,
            $(pub $field: $ty,)*
        }

        impl $name {
            pub const COMMAND_NAME: &'static str = $command_name;
        }
    };
}

command!(
    /// `StopPrint(TryUntilState)` (`:190-207`): Class for stopping a print
    StopPrint, "stop print", right_state: Arc<Event>
);
command!(
    /// `PausePrint(TryUntilState)` (`:210-225`): Class for pausing a running print
    PausePrint, "pause print", right_state: Arc<Event>
);
command!(
    /// `ResumePrint(TryUntilState)` (`:228-246`): Class for resuming a paused print
    ResumePrint, "resume print", right_state: Arc<Event>
);

macro_rules! try_until_state_command {
    ($name:ident) => {
        impl $name {
            /// `__init__(command_id=None, source=Source.CONNECT)` (`:120-127`)
            pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> $name {
                $name {
                    base: CommandBase::new(context, command_id, source),
                    right_state: Arc::new(Event::new()),
                }
            }
        }
    };
}
try_until_state_command!(StopPrint);
try_until_state_command!(PausePrint);
try_until_state_command!(ResumePrint);

/// `model.file_printer.printing`
fn file_printing(context: &CommandContext) -> Result<bool, CommandError> {
    Ok(module(&context.model, "file_printer", |m| &m.file_printer)?
        .lock()
        .unwrap()
        .printing)
}

impl CommandRun for StopPrint {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// For serial prints, it first stops the flow of new commands using the file printer
    /// component, then it uses its parent to go through the stop sequence.
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        if file_printing(&self.base.context)? {
            self.base.context.file_printer.stop_print();
        }

        try_until_state(
            &self.base,
            &self.right_state,
            "M603",
            &[State::Stopped, State::Idle, State::Ready, State::Finished],
        )?;
        Ok(None)
    }
}

impl CommandRun for PausePrint {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// If a print is in progress, pauses it. When printing from serial, it pauses the
    /// file_printer, before telling the printer to do the pause sequence.
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        if self.base.context.state_manager.get_state() != State::Printing {
            return Err(failed("Cannot pause when not printing."));
        }

        if file_printing(&self.base.context)? {
            self.base.context.file_printer.pause();
        }

        try_until_state(&self.base, &self.right_state, "M601", &[State::Paused])?;
        Ok(None)
    }
}

impl CommandRun for ResumePrint {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// If the print is paused, it gets resumed. The file_printer component picks up on this by
    /// itself from the serial line, so no communication here is required
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        if self.base.context.state_manager.get_state() != State::Paused {
            return Err(failed("Cannot resume when not paused."));
        }

        try_until_state(&self.base, &self.right_state, "M602", &[State::Printing])?;

        // If we were file printing, the module itself will recognize
        // it should resume from serial
        // if self.file_printer.printing:
        //     self.file_printer.resume()
        Ok(None)
    }
}

command!(
    /// `StartPrint(Command)` (`:249-329`): Class for starting a print from a given path
    StartPrint, "start print", path_string: String
);

impl StartPrint {
    /// `__init__(path, **kwargs)` (`:253-255`)
    pub fn new(
        context: CommandContext,
        path: &str,
        command_id: Option<i64>,
        source: Source,
    ) -> StartPrint {
        StartPrint {
            base: CommandBase::new(context, command_id, source),
            path_string: path.to_owned(),
        }
    }

    /// `_run_command()` (`:257-303`): Starts a print using a file path. If the file resides on
    /// the SD, it tells the printer to print it. If it's on the internal storage, the
    /// file_printer component will be used.
    fn start(&self) -> Result<(), CommandError> {
        let context = &self.base.context;
        let state_manager_data = module(&context.model, "state_manager", |m| &m.state_manager)?;

        // No new print jobs while already printing
        // or when there is an Error/Attention state
        let (printing_state, override_state) = {
            let data = state_manager_data.lock().unwrap();
            (data.printing_state, data.override_state)
        };
        if printing_state.is_some() {
            return Err(CommandError::NotStateToPrint("Already printing".to_owned()));
        }

        if override_state.is_some() {
            // `str()` of an `Enum` member in an f-string: `State.ATTENTION`
            return Err(CommandError::NotStateToPrint(format!(
                "Cannot print in State.{} state.",
                context.state_manager.get_state().value()
            )));
        }

        context.state_manager.expect_change(StateChange::new(
            self.base.command_id,
            Some(vec![(State::Printing, Some(self.base.source))]),
            None,
            None,
            None,
            false,
        ));

        let path = PurePath::new(&self.path_string);
        let mut parts: Vec<&str> = vec![];
        if path.absolute {
            parts.push("/");
        }
        parts.extend(path.parts.iter().map(String::as_str));

        if file_is_on_sd(&parts) {
            // Cut the first "/" and "SD Card" off
            let sd_path = format!("/{}", parts[2..].join("/"));
            let sd_path = PurePath::new(&sd_path).to_string();
            let short_path = module(&context.model, "sd_card", |m| &m.sd_card)?
                .lock()
                .unwrap()
                .lfn_to_sfn_paths
                .get(&sd_path)
                .cloned()
                // If this failed, try to use the supplied path as is
                // in hopes it was the short path.
                .unwrap_or(sd_path);

            self.load_file(&short_path)?;
            self.start_print()?;
        } else {
            if context.printer.fs_get(&self.path_string).is_none() {
                return Err(CommandError::FileNotFound(format!(
                    "The file at {} does not exist.",
                    self.path_string
                )));
            }
            self.start_file_print(&self.path_string)?;
        }

        context.job.set_file_path(&path.to_string(), false, false)?;
        context.state_manager.printing()?;
        context.state_manager.stop_expecting_change();
        Ok(())
    }

    /// `_start_file_print(path)` (`:305-311`): Converts connect path to os path
    fn start_file_print(&self, path: &str) -> Result<(), CommandError> {
        let os_path = self.base.context.printer.get_os_path(path)?;
        self.base.context.file_printer.print(&os_path, None)?;
        Ok(())
    }

    /// `_load_file(raw_sd_path)` (`:313-325`): Sends the gcod required to load the file from a
    /// given sd path
    fn load_file(&self, raw_sd_path: &str) -> Result<(), CommandError> {
        let sd_path = raw_sd_path.to_lowercase(); // FW requires lower case

        let instruction = self
            .base
            .do_matchable(&format!("M23 {sd_path}"), &OPEN_RESULT_REGEX)?;
        let opened = instruction
            .r#match(0)
            .is_some_and(|m| m.named("ok").is_some());

        if !opened {
            // Opening failed
            return Err(failed(format!(
                "Wrong file name, or bad file. File name: {sd_path}"
            )));
        }
        Ok(())
    }

    /// `_start_print()` (`:327-329`): Sends a gcode to start the print of an already loaded file
    fn start_print(&self) -> Result<(), CommandError> {
        self.base.do_instruction("M24")?;
        Ok(())
    }
}

impl CommandRun for StartPrint {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        self.start()?;
        Ok(None)
    }
}

command!(
    /// `ExecuteGcode(Command)` (`:332-392`): Class for executing an arbitrary gcode or gcode list
    ExecuteGcode, "execute_gcode", gcode: String
);

impl ExecuteGcode {
    /// `__init__(gcode, **kwargs)` (`:336-342`): If all checks pass, runs the specified gcode.
    /// :param gcode: "\n" separated gcodes to send to the printer
    pub fn new(
        context: CommandContext,
        gcode: &str,
        command_id: Option<i64>,
        source: Source,
    ) -> ExecuteGcode {
        ExecuteGcode {
            base: CommandBase::new(context, command_id, source),
            gcode: gcode.to_owned(),
        }
    }

    /// `_get_state_change(default_source)` (`:390-392`)
    pub fn get_state_change(default_source: Source) -> StateChange {
        StateChange::new(None, None, None, Some(default_source), None, false)
    }
}

impl CommandRun for ExecuteGcode {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Sends the commands set if __init__ if all checks pass. Attributes the first state change
    /// to connect. Doesn't renew the expected state change, so the other state changes will
    /// fall back onto defaults
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        let context = &self.base.context;
        let state = module(&context.model, "state_manager", |m| &m.state_manager)?
            .lock()
            .unwrap()
            .current_state;
        if matches!(state, State::Printing | State::Attention | State::Error) {
            return Err(failed(format!(
                "Can't run '{}' while in {} state.",
                self.gcode,
                state_name(state)
            )));
        }

        context.state_manager.expect_change(StateChange::new(
            self.base.command_id,
            None,
            None,
            Some(self.base.source),
            None,
            false,
        ));

        let line_list: Vec<String> = self
            .gcode
            .split('\n')
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.replace('\r', ""))
            .collect();
        let lines: Vec<&str> = line_list.iter().map(String::as_str).collect();

        // try running every line
        // Do this manually as it's the only place where a list
        // has to be enqueued
        let instruction_list = enqueue_list_from_str(
            context.serial_queue.as_ref(),
            &lines,
            &REJECTION_REGEX,
            true,
            false,
        )?;

        for instruction in &instruction_list {
            self.base.wait_while_running(instruction);

            if !instruction.is_confirmed() {
                return Err(failed("Command interrupted"));
            }

            if let Some(r#match) = instruction.r#match(0) {
                if r#match.named("unknown").is_some() {
                    return Err(failed(format!("Unknown command '{}')", self.gcode)));
                }
                if r#match.named("cold").is_some() {
                    return Err(failed("Cold extrusion prevented"));
                }
            }
        }

        // If the gcode execution did not cause a state change
        // stop expecting it
        context.state_manager.stop_expecting_change();
        Ok(None)
    }
}

/// `state.name`: the enum member's name.
fn state_name(state: State) -> &'static str {
    state.value()
}

/// `SetValue.SETTINGS` (`:400-410`): key -> (gcode template, minimum, maximum)
fn setting(key: &str) -> Option<(&'static str, i64, i64)> {
    let limits = LIMITS_MK3;
    match key {
        "speed" => Some(("M220 S", limits.print_speed_min, limits.print_speed_max)),
        "flow" => Some(("M221 S", limits.print_flow_min, limits.print_flow_max)),
        "nozzle_temperature" => Some(("M104 S", limits.temp_nozzle_min, limits.temp_nozzle_max)),
        "bed_temperature" => Some(("M140 S", limits.temp_bed_min, limits.temp_bed_max)),
        _ => None,
    }
}

/// `SetValue.ALLOWED_STATES` (`:411-413`)
const SET_VALUE_ALLOWED_STATES: [State; 6] = [
    State::Idle,
    State::Paused,
    State::Finished,
    State::Stopped,
    State::Printing,
    State::Ready,
];

command!(
    /// `SetValue(Command)` (`:395-449`): Sets one of the values, that used to be set by forced
    /// gcodes. Runs right away, even during a print, the way a forced gcode did
    SetValue, "set_value", parameters: Option<Map<String, Value>>
);

impl SetValue {
    /// `__init__(parameters, **kwargs)` (`:415-421`)
    pub fn new(
        context: CommandContext,
        parameters: Option<Map<String, Value>>,
        command_id: Option<i64>,
        source: Source,
    ) -> SetValue {
        SetValue {
            base: CommandBase::new(context, command_id, source),
            parameters,
        }
    }
}

impl CommandRun for SetValue {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Validates the value and the state, then sets the value
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        let parameters = match &self.parameters {
            Some(parameters) if parameters.len() == 1 => parameters,
            _ => return Err(failed("SET_VALUE needs exactly one value")),
        };
        let (key, value) = parameters.iter().next().expect("one value");
        let Some((gcode, minimum, maximum)) = setting(key) else {
            return Err(failed(format!("Can't set unknown value '{key}'")));
        };

        // bool is an int, but sending True as a temperature is a mistake
        let Some(value) = value.as_i64().filter(|_| value.is_i64() || value.is_u64()) else {
            return Err(failed(format!("'{key}' has to be an integer")));
        };
        if !(minimum <= value && value <= maximum) {
            return Err(failed(format!(
                "'{key}' has to be between {minimum} and {maximum}"
            )));
        }

        let state = module(&self.base.context.model, "state_manager", |m| {
            &m.state_manager
        })?
        .lock()
        .unwrap()
        .current_state;
        if !SET_VALUE_ALLOWED_STATES.contains(&state) {
            return Err(failed(format!(
                "Can't set '{key}' while in {} state.",
                state_name(state)
            )));
        }
        if key == "nozzle_temperature"
            && state == State::Printing
            && value < LIMITS_MK3.min_temp_nozzle_e
        {
            return Err(failed(format!(
                "Can't set the nozzle below {} while printing.",
                LIMITS_MK3.min_temp_nozzle_e
            )));
        }

        self.base.do_instruction(&format!("{gcode}{value}"))?;
        Ok(None)
    }
}

/// `FilamentCommand.prepare_for_load_unload()` (`:459-492`): Check if the state allows for this
/// operation. Set temperatures for load/unload filament, wait only if it's colder
///
/// Does not block, the assumption being that the command we're preheating for will wait for its
/// completion
pub fn prepare_for_load_unload(
    base: &CommandBase,
    command_name: &str,
    parameters: &Option<Map<String, Value>>,
) -> Result<(), CommandError> {
    let context = &base.context;
    let state = module(&context.model, "state_manager", |m| &m.state_manager)?
        .lock()
        .unwrap()
        .current_state;
    if matches!(state, State::Printing | State::Attention | State::Error) {
        return Err(failed(format!(
            "Can't run {command_name} while in {} state.",
            state_name(state)
        )));
    }

    let get = |key: &str| -> Result<Value, CommandError> {
        parameters
            .as_ref()
            .and_then(|parameters| parameters.get(key).cloned())
            .ok_or_else(|| CommandError::Py(PyErr::KeyError(format!("'{key}'"))))
    };
    let target_bed = get("bed_temperature")?;
    let target_print_temp = get("nozzle_temperature")?;
    let print_temp = target_print_temp.as_f64().ok_or_else(|| {
        CommandError::Py(PyErr::TypeError(
            "can't multiply sequence by non-int of type 'float'".to_owned(),
        ))
    })?;
    // Extrusion temperature = 90% of target nozzle temperature
    let target_extrude_temp = round_to_five(print_temp * 0.9);

    let py = super::controls::py_str;
    let queue = context.serial_queue.as_ref();
    // Heat up the bed
    enqueue_instruction(queue, &format!("M140 S{}", py(&target_bed)), true, false)?;

    // M109 is supposed to wait only for heating
    // when the S argument is given. Since it's broken,
    // let's check ourselves and skip waiting if we're hotter than required
    let temp_nozzle = context.model.lock().unwrap().latest_telemetry.temp_nozzle;
    if temp_nozzle.is_none_or(|temp| temp < target_extrude_temp as f64) {
        enqueue_instruction(queue, &format!("M109 S{target_extrude_temp}"), true, false)?;
    }
    enqueue_instruction(
        queue,
        &format!("M104 S{}", py(&target_print_temp)),
        true,
        false,
    )?;
    Ok(())
}

command!(
    /// `LoadFilament(FilamentCommand)` (`:499-513`): Class for load filament command
    LoadFilament, "load_filament", parameters: Option<Map<String, Value>>
);
command!(
    /// `UnloadFilament(FilamentCommand)` (`:516-525`): Class for unload filament command
    UnloadFilament, "unload_filament", parameters: Option<Map<String, Value>>
);

macro_rules! filament_command {
    ($name:ident) => {
        impl $name {
            /// `FilamentCommand.__init__(parameters, **kwargs)` (`:455-457`)
            pub fn new(
                context: CommandContext,
                parameters: Option<Map<String, Value>>,
                command_id: Option<i64>,
                source: Source,
            ) -> $name {
                $name {
                    base: CommandBase::new(context, command_id, source),
                    parameters,
                }
            }
        }
    };
}
filament_command!(LoadFilament);
filament_command!(UnloadFilament);

impl CommandRun for LoadFilament {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Load filament - see FilamentCommand
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        // The load and unload have the same preheat
        prepare_for_load_unload(&self.base, Self::COMMAND_NAME, &self.parameters)?;
        let queue = self.base.context.serial_queue.as_ref();
        // A little workaround for M701 not actually supporting our use case
        enqueue_instruction(queue, "M300 P500 S1", true, false)?;
        enqueue_instruction(queue, "M0 Insert the filament", true, false)?;
        self.base.do_instruction("M701")?;
        Ok(None)
    }
}

impl CommandRun for UnloadFilament {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Unload filament - see FilamentCommand
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        // The load and unload have the same preheat
        prepare_for_load_unload(&self.base, Self::COMMAND_NAME, &self.parameters)?;
        self.base.do_instruction("M702")?;
        Ok(None)
    }
}

/// `change_reset_mode(...)`'s signature (difference 5)
pub type ChangeResetMode = fn(&CommandContext, &Event, f64, bool) -> Result<(), CommandError>;

command!(
    /// `ResetPrinter(Command)` (`:528-586`): Class for resetting the printer
    ResetPrinter, "reset_printer", timeout: f64, change_reset_mode: ChangeResetMode
);

impl ResetPrinter {
    /// `timeout = 30` (`:532`)
    pub const TIMEOUT: f64 = 30.0;

    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> ResetPrinter {
        // if timeout < PRINTER_BOOT_WAIT or timeout < SERIAL_QUEUE_TIMEOUT: raise RuntimeError
        // (`:533-535`), at class creation: 30 is not
        debug_assert!(
            Self::TIMEOUT >= PRINTER_BOOT_WAIT as f64
                && Self::TIMEOUT >= SERIAL_QUEUE_TIMEOUT as f64
        );
        ResetPrinter {
            base: CommandBase::new(context, command_id, source),
            timeout: Self::TIMEOUT,
            change_reset_mode,
        }
    }
}

impl CommandRun for ResetPrinter {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Checks whether we have pigpio available, if yes, uses the RESET_PIN, if not, uses USB DTR
    /// to reset the printer. Thanks @leptun.
    ///
    /// Waits until the printer boots and checks, if the printer wrote "start" as it shoul do on
    /// every boot.
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        if RESET_PIN == 23 {
            return Err(failed(
                "Pin BCM_23 is by default connected straight to ground. This would destroy your \
                 pin.",
            ));
        }

        let context = &self.base.context;
        let times_out_at = time() + self.timeout;
        let event = Arc::new(Event::new());

        let fired = event.clone();
        let waiter: Handler = Arc::new(move |_: &Fired| {
            // Stops the wait for printer boot
            fired.set();
        });

        context
            .serial_parser
            .add_decoupled_handler(&PRINTER_BOOT_REGEX, &waiter)?;

        context.state_manager.expect_change(StateChange::new(
            self.base.command_id,
            None,
            None,
            Some(self.base.source),
            None,
            false,
        ));

        // Make sure the USB DTR resets are on
        match (self.change_reset_mode)(context, &self.base.quit_evt, self.timeout, true) {
            // If we fail for whatever reason, try and reset the printer anyways
            Err(error) if error.is_command_failed() => {}
            other => other?,
        }

        context.serial_adapter.reset_client()?;

        while !self.base.quit_evt.is_set() && time() < times_out_at {
            if event.wait(Some(QUIT_INTERVAL)) {
                break;
            }
        }

        context
            .serial_parser
            .remove_handler(&PRINTER_BOOT_REGEX, &waiter)?;

        if time() > times_out_at {
            return Err(failed(
                "Your printer has ignored the reset signal, your RPi is broken or you have \
                 configured a wrong pin,or our serial reading component broke..",
            ));
        }
        Ok(None)
    }
}

command!(
    /// `JobInfo(Command)` (`:611-644`): Class for sending/getting the job info
    JobInfo,
    "job_info"
);

impl JobInfo {
    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> JobInfo {
        JobInfo {
            base: CommandBase::new(context, command_id, source),
        }
    }
}

impl CommandRun for JobInfo {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Returns job_info from the job component
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        let context = &self.base.context;
        let job = module(&context.model, "job", |m| &m.job)?
            .lock()
            .unwrap()
            .clone();
        if job.job_state == JobState::Idle {
            return Err(failed(
                "Cannot get job info, when there is no job in progress.",
            ));
        }

        if job.job_id.is_none() {
            return Err(failed("Cannot get job info, don't know the job id yet."));
        }

        // Happens when launching into a paused print
        if job.selected_file_path.is_none() {
            return Err(failed(
                "Cannot get job info, don't know the file details yet.",
            ));
        }

        let data = context
            .job
            .get_job_info_data(self.base.command_id.is_some());

        let current_state = module(&context.model, "state_manager", |m| &m.state_manager)?
            .lock()
            .unwrap()
            .current_state;
        let telemetry = context.model.lock().unwrap().latest_telemetry.clone();
        let mut response = Map::new();
        response.insert("job_id".to_owned(), json!(job.get_job_id_for_api()));
        response.insert("state".to_owned(), json!(current_state.value()));
        response.insert("event".to_owned(), json!(EventConst::JobInfo.value()));
        response.insert("source".to_owned(), json!(Source::Connect.value()));
        response.insert("time_printing".to_owned(), json!(telemetry.time_printing));
        response.insert("time_remaining".to_owned(), json!(telemetry.time_remaining));
        response.insert("progress".to_owned(), json!(telemetry.progress));
        response.extend(data);

        // log.debug("Job Info retrieved: %s", response)
        Ok(Some(response))
    }
}

command!(
    /// `SetReady(Command)` (`:647-661`): Class for setting the printer into READY
    SetReady,
    "set_ready"
);
command!(
    /// `CancelReady(Command)` (`:664-679`): Class for setting the printer into READY
    CancelReady,
    "cancel_ready"
);

impl SetReady {
    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> SetReady {
        SetReady {
            base: CommandBase::new(context, command_id, source),
        }
    }
}

impl CancelReady {
    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> CancelReady {
        CancelReady {
            base: CommandBase::new(context, command_id, source),
        }
    }
}

impl CommandRun for SetReady {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Sets the printer into ready, if it's IDLE
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        let state_manager = &self.base.context.state_manager;
        if !matches!(state_manager.get_state(), State::Idle | State::Ready) {
            return Err(failed(
                "Cannot get into READY from anywhere other than IDLE",
            ));
        }
        state_manager.expect_change(StateChange::new(
            self.base.command_id,
            None,
            None,
            Some(self.base.source),
            None,
            false,
        ));
        state_manager.ready()?;
        state_manager.stop_expecting_change();
        self.base.do_instruction("M72 S1")?;
        Ok(None)
    }
}

impl CommandRun for CancelReady {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Cancels the READY state
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        // Sets the LCD menu to reflect reality even if our state is not READY
        self.base.do_instruction("M72 S0")?;

        let context = &self.base.context;
        let base_state = module(&context.model, "state_manager", |m| &m.state_manager)?
            .lock()
            .unwrap()
            .base_state;
        if base_state != State::Ready {
            return Err(failed("Cannot cancel READY when not actually ready."));
        }
        context.state_manager.expect_change(StateChange::new(
            self.base.command_id,
            None,
            None,
            Some(self.base.source),
            None,
            false,
        ));
        context.state_manager.idle()?;
        context.state_manager.stop_expecting_change();
        Ok(None)
    }
}

/// `RePrint(StartPrint)` (`:682-703`): Class for starting the last job again
pub struct RePrint {
    pub start_print: StartPrint,
}

impl RePrint {
    /// `command_name = "re-print"` (`:684`)
    pub const COMMAND_NAME: &'static str = "re-print";

    /// `__init__(**kwargs)` (`:686-692`): Need to get the model sooner than it's available in
    /// self
    pub fn new(
        context: CommandContext,
        command_id: Option<i64>,
        source: Source,
    ) -> Result<RePrint, CommandError> {
        let path = module(&context.model, "job", |m| &m.job)?
            .lock()
            .unwrap()
            .last_job_path
            .clone()
            .unwrap_or_default();
        Ok(RePrint {
            start_print: StartPrint::new(context, &path, command_id, source),
        })
    }
}

impl CommandRun for RePrint {
    fn base(&self) -> &CommandBase {
        &self.start_print.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Re-prints the last job, makes a noise and sends an LCD message if that fails
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        match self.start_print.start() {
            Err(exception) if exception.is_command_failed() => {
                // Not an ideal way to do this, but less time-consuming
                let queue = self.start_print.base.context.serial_queue.as_ref();
                enqueue_instruction(queue, "M300 P200 S600", false, false)?;
                enqueue_instruction(queue, "M117 \u{7E}Cannot re-print", false, false)?;
                Err(exception)
            }
            other => other.map(|()| None),
        }
    }
}

command!(
    /// `DisableResets(Command)` (`:706-714`): Class for disabling printer USB DTR resets
    DisableResets,
    "disable_resets"
);
command!(
    /// `EnableResets(Command)` (`:717-725`): Class for enabling printer USB DTR resets
    EnableResets,
    "enable_resets"
);

impl DisableResets {
    /// `timeout = 1` (`:709`)
    pub const TIMEOUT: f64 = 1.0;

    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> DisableResets {
        DisableResets {
            base: CommandBase::new(context, command_id, source),
        }
    }
}

impl EnableResets {
    /// `timeout = 1` (`:720`)
    pub const TIMEOUT: f64 = 1.0;

    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> EnableResets {
        EnableResets {
            base: CommandBase::new(context, command_id, source),
        }
    }
}

impl CommandRun for DisableResets {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Disables resets
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        change_reset_mode(
            &self.base.context,
            &self.base.quit_evt,
            Self::TIMEOUT,
            false,
        )?;
        Ok(None)
    }
}

impl CommandRun for EnableResets {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Enables resets
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        change_reset_mode(&self.base.context, &self.base.quit_evt, Self::TIMEOUT, true)?;
        Ok(None)
    }
}

command!(
    /// `PPRecovery(Command)` (`:728-776`): Class for recovering from the host power panic
    PPRecovery,
    "pp_recovery"
);

impl PPRecovery {
    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> PPRecovery {
        PPRecovery {
            base: CommandBase::new(context, command_id, source),
        }
    }

    /// The `try` block of `_run_command` (`:736-764`): the file, the line to go on from and the
    /// Connect path.
    fn recover(&self) -> Result<(String, i64, String), CommandError> {
        let context = &self.base.context;
        if !context.file_printer.pp_exists() {
            return Err(failed("No PP file exists, cannot recover."));
        }

        let d_code = {
            let (address, byte_count) = EEPROMParams::EepromFilePosition.value();
            get_d3_code(address, byte_count)?
        };
        let instruction = self.base.do_matchable(&d_code, &D3_OUTPUT_REGEX)?;
        let Some(r#match) = instruction.r#match(0) else {
            return Err(failed("Failed to get file position"));
        };
        let line_number =
            parse_little_endian_uint32(r#match.named("data").unwrap_or_default())? as i64;
        context.serial_queue.set_message_number(line_number);
        if !context.file_printer.pp_exists() {
            // log.warning("Cannot recover from power panic, no pp state found")
            return Err(CommandError::Py(PyErr::Other(
                "RuntimeError",
                "Cannot recover from power panic, no pp state found".to_owned(),
            )));
        }

        let pp_file_path = module(&context.model, "file_printer", |m| &m.file_printer)?
            .lock()
            .unwrap()
            .pp_file_path
            .clone();
        let text = std::fs::read_to_string(&pp_file_path)
            .map_err(|err| CommandError::Py(PyErr::Other("OSError", err.to_string())))?;
        // PPData(**json.load(pp_file))
        let json: Value = serde_json::from_str(&text)
            .map_err(|err| CommandError::Py(PyErr::Other("JSONDecodeError", err.to_string())))?;
        let pp_data: PPData = PPData::from_json(&json)?;

        let gcode_number = pp_data.gcode_number + (line_number - pp_data.message_number);
        let path = pp_data.file_path;
        let connect_path = pp_data.connect_path;

        if !std::path::Path::new(&path).is_file() {
            return Err(failed(
                "The file we were previously printing from has disappeared.",
            ));
        }
        Ok((path, gcode_number, connect_path))
    }
}

impl CommandRun for PPRecovery {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }
    /// Recovers from host power panic
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        let context = &self.base.context;
        let recovering = module(&context.model, "file_printer", |m| &m.file_printer)?
            .lock()
            .unwrap()
            .recovering;
        if recovering {
            return Ok(None);
        }
        let (path, gcode_number, connect_path) = match self.recover() {
            Err(exception) if exception.is_command_failed() => {
                let queue = context.serial_queue.as_ref();
                enqueue_instruction(queue, "M117 \u{7E}Recovery failed", true, false)?;
                enqueue_instruction(queue, "M603", true, false)?;
                return Err(exception);
            }
            other => other?,
        };

        context.file_printer.print(&path, Some(gcode_number - 1))?;
        context.job.set_file_path(&connect_path, false, false)?;
        Ok(None)
    }
}

/// What `special_commands.rs` uses of the queue: `command_queue.do_command(SetReady())`.
pub struct SetReadyThroughQueue {
    pub command_queue: Arc<super::command::CommandQueue>,
    pub context: CommandContext,
}

impl super::special_commands::SetReadyQueue for SetReadyThroughQueue {
    fn do_set_ready(&self) -> Result<(), String> {
        let command = Arc::new(SetReady::new(self.context.clone(), None, Source::Connect));
        self.command_queue
            .do_command(command)
            .map(|_| ())
            .map_err(|error| error.message())
    }
}

#[cfg(test)]
mod tests;
