//! PrusaLink's `tests/test_command_handlers.py` (`3eb1917`), test by test, on the fakes of
//! `command/fakes.rs`. Where the source patches a command's `do_instruction`, `do_matchable` or
//! `wait_while_running`, the fake queue answers the instruction (and runs a hook on it).
//!
//! **Not covered:** `test_check_update`, `test_update` and the `UpgradeLink` tests (module
//! doc); `test_execute_gcode_cannot_be_forced` (no `force` argument exists to pass);
//! `test_reset_printer_dangerous_pin` (`RESET_PIN` is a constant, 22, not patched here);
//! `test_reset_commands`' patch of `change_reset_mode` (the real one runs, its effect is checked).

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use maker_connect_sdk::consts::{Source, State};
use serde_json::{Map, Value, json};

use super::*;
use crate::ports::prusalink::command::fakes::{Components, groups};
use crate::ports::prusalink::module_data_classes::Port;

// --- change_reset_mode ---

/// The `reset_parts` fixture (`:108-114`): reset disabling on, resets enabled, a USB port
fn reset_parts() -> Components {
    let c = Components::new();
    {
        let data = c.serial_adapter_data();
        let mut data = data.lock().unwrap();
        data.reset_disabling = true;
        data.resets_enabled = Some(true);
        data.using_port = Some(Arc::new(Mutex::new(Port::default())));
    }
    c
}

fn run_change(c: &Components, enable: bool, timeout: f64) -> Result<(), CommandError> {
    change_reset_mode(&c.context(), &Event::new(), timeout, enable)
}

/// The feature is off, nothing happens (`:125-129`)
#[test]
fn test_reset_mode_disabled_in_config() {
    let c = reset_parts();
    c.serial_adapter_data().lock().unwrap().reset_disabling = false;
    run_change(&c, false, 1.0).unwrap();
    assert_eq!(c.adapter.disabled.load(Ordering::SeqCst), 0);
}

/// Nothing to change (`:132-136`)
#[test]
fn test_reset_mode_already_set() {
    let c = reset_parts();
    run_change(&c, true, 1.0).unwrap();
    assert_eq!(c.adapter.enabled.load(Ordering::SeqCst), 0);
}

/// The resets cannot be changed through the GPIO port (`:139-143`)
#[test]
fn test_reset_mode_without_usable_port() {
    for port in [
        None,
        Some(Arc::new(Mutex::new(Port {
            is_rpi_port: true,
            ..Port::default()
        }))),
    ] {
        let c = reset_parts();
        c.serial_adapter_data().lock().unwrap().using_port = port;
        run_change(&c, false, 1.0).unwrap();
        assert_eq!(c.adapter.disabled.load(Ordering::SeqCst), 0);
    }
}

/// The confirmation from the printer ends the wait (`:146-158`)
#[test]
fn test_reset_mode_changed() {
    let c = reset_parts();
    c.parser.fire_on(&RESET_DEACTIVATED_REGEX);
    run_change(&c, false, 1.0).unwrap();
    assert_eq!(c.adapter.disabled.load(Ordering::SeqCst), 1);
    assert_eq!(c.parser.removed.lock().unwrap().len(), 1);
    assert_eq!(
        c.serial_adapter_data().lock().unwrap().resets_enabled,
        Some(false)
    );
}

/// Enabling uses the other regular expression (`:161-170`)
#[test]
fn test_reset_mode_enabled() {
    let c = reset_parts();
    c.serial_adapter_data().lock().unwrap().resets_enabled = Some(false);
    c.parser.fire_on(&RESET_ACTIVATED_REGEX);
    run_change(&c, true, 1.0).unwrap();
    assert_eq!(c.adapter.enabled.load(Ordering::SeqCst), 1);
    assert_eq!(
        c.parser.added.lock().unwrap().last().unwrap(),
        RESET_ACTIVATED_REGEX.as_str()
    );
}

/// No confirmation fails the command (`:173-177`)
#[test]
fn test_reset_mode_times_out() {
    let c = reset_parts();
    let error = run_change(&c, false, 0.01).unwrap_err();
    assert!(error.is_command_failed());
}

/// The commands change the resets the right way (`:180-186`)
#[test]
fn test_reset_commands() {
    let c = reset_parts();
    c.parser.fire_on(&RESET_DEACTIVATED_REGEX);
    DisableResets::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap();
    assert_eq!(c.adapter.disabled.load(Ordering::SeqCst), 1);
    c.parser.fire_on(&RESET_ACTIVATED_REGEX);
    EnableResets::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap();
    assert_eq!(c.adapter.enabled.load(Ordering::SeqCst), 1);
}

// --- stop, pause, resume ---

/// `reaching_state(command)` (`:191-194`): the instruction sets the event as the state change
/// would.
fn reaching_state(c: &Components, right_state: &Arc<Event>) {
    let right_state = right_state.clone();
    *c.queue.on_enqueue.lock().unwrap() = Some(Box::new(move |_| right_state.set()));
}

/// The pause goes through the file printer when it prints (`:197-210`)
#[test]
fn test_pause_print() {
    let c = Components::new();
    *c.state_manager.state.lock().unwrap() = State::Printing;
    c.file_printer_data().lock().unwrap().printing = true;
    let command = PausePrint::new(c.context(), Some(3), Source::Connect);
    reaching_state(&c, &command.right_state);
    command.run_command().unwrap();
    assert_eq!(c.queue.messages(), vec!["M601"]);
    assert_eq!(c.file_printer.pauses.load(Ordering::SeqCst), 1);
    let expected = c.state_manager.expected.lock().unwrap()[0].clone();
    assert_eq!(expected.command_id, Some(3));
    assert_eq!(
        expected.to_states,
        vec![(State::Paused, Some(Source::Connect))]
    );
    assert_eq!(c.state_manager.stops.load(Ordering::SeqCst), 1);
    assert_eq!(c.state_manager.signal.receivers_len(), 0);
}

/// Only a print can be paused (`:213-217`)
#[test]
fn test_pause_when_not_printing() {
    let c = Components::new();
    let error = PausePrint::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap_err();
    assert!(error.is_command_failed());
}

/// Resume sends M602 (`:220-226`)
#[test]
fn test_resume_print() {
    let c = Components::new();
    *c.state_manager.state.lock().unwrap() = State::Paused;
    let command = ResumePrint::new(c.context(), None, Source::Connect);
    reaching_state(&c, &command.right_state);
    command.run_command().unwrap();
    assert_eq!(c.queue.messages(), vec!["M602"]);
}

/// Only a paused print can be resumed (`:229-233`)
#[test]
fn test_resume_when_not_paused() {
    let c = Components::new();
    *c.state_manager.state.lock().unwrap() = State::Printing;
    let error = ResumePrint::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap_err();
    assert!(error.is_command_failed());
}

/// The file printer stops first (`:236-244`)
#[test]
fn test_stop_print_of_a_file_print() {
    let c = Components::new();
    *c.state_manager.state.lock().unwrap() = State::Printing;
    c.file_printer_data().lock().unwrap().printing = true;
    let command = StopPrint::new(c.context(), None, Source::Connect);
    reaching_state(&c, &command.right_state);
    command.run_command().unwrap();
    assert_eq!(c.file_printer.stops.load(Ordering::SeqCst), 1);
    assert_eq!(c.queue.messages(), vec!["M603"]);
}

/// The desired state might already be there (`:247-254`)
#[test]
fn test_state_already_reached() {
    let c = Components::new();
    StopPrint::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap();
    assert!(c.state_manager.expected.lock().unwrap().is_empty());
}

/// Failing to get to the state fails the command (`:257-267`): the source patches
/// `STATE_CHANGE_TIMEOUT` to 0.01; here the command is stopped, which ends the wait the same way.
#[test]
fn test_state_not_reached() {
    let c = Components::new();
    *c.state_manager.state.lock().unwrap() = State::Printing;
    c.state_data().lock().unwrap().current_state = State::Printing;
    let command = StopPrint::new(c.context(), None, Source::Connect);
    command.base.quit_evt.set();
    let error = command.run_command().unwrap_err();
    assert!(error.is_command_failed());
    assert_eq!(c.state_manager.stops.load(Ordering::SeqCst), 1);
}

/// The callback reacts only to the desired states (`:270-290`)
#[test]
fn test_state_change_callback_sets_the_event() {
    let c = Components::new();
    *c.state_manager.state.lock().unwrap() = State::Paused;
    c.state_data().lock().unwrap().current_state = State::Paused;
    let command = Arc::new(ResumePrint::new(c.context(), None, Source::Connect));
    let state_manager = c.state_manager.clone();
    let right_state = command.right_state.clone();
    *c.queue.on_enqueue.lock().unwrap() = Some(Box::new(move |_| {
        let change = |to_state| StateChanged {
            from_state: State::Paused,
            to_state,
            command_id: None,
            source: None,
            reason: None,
            ready: false,
        };
        state_manager.signal.send(&change(State::Idle));
        assert!(!right_state.is_set());
        state_manager.signal.send(&change(State::Printing));
    }));
    command.run_command().unwrap();
    assert!(command.right_state.is_set());
}

// --- start print ---

/// Only one print at a time (`:295-299`)
#[test]
fn test_start_refused_while_printing() {
    let c = Components::new();
    c.state_data().lock().unwrap().printing_state = Some(State::Printing);
    let error = StartPrint::new(c.context(), "/local/a.gcode", None, Source::Connect)
        .run_command()
        .unwrap_err();
    assert!(matches!(error, CommandError::NotStateToPrint(_)));
}

/// ATTENTION and ERROR block the print (`:302-307`)
#[test]
fn test_start_refused_in_override_state() {
    let c = Components::new();
    c.state_data().lock().unwrap().override_state = Some(State::Attention);
    *c.state_manager.state.lock().unwrap() = State::Attention;
    let error = StartPrint::new(c.context(), "/local/a.gcode", None, Source::Connect)
        .run_command()
        .unwrap_err();
    assert!(matches!(error, CommandError::NotStateToPrint(_)));
}

/// A local file is printed by the file printer (`:310-323`)
#[test]
fn test_start_local_file() {
    let c = Components::new();
    c.printer
        .existing
        .lock()
        .unwrap()
        .insert("/local/a.gcode".to_owned());
    *c.printer.os_path.lock().unwrap() = "/home/pi/a.gcode".to_owned();
    StartPrint::new(c.context(), "/local/a.gcode", Some(4), Source::Connect)
        .run_command()
        .unwrap();
    assert_eq!(
        *c.file_printer.printed.lock().unwrap(),
        vec![("/home/pi/a.gcode".to_owned(), None)]
    );
    assert_eq!(
        *c.job.paths.lock().unwrap(),
        vec![("/local/a.gcode".to_owned(), false, false)]
    );
    assert_eq!(c.state_manager.printing.load(Ordering::SeqCst), 1);
    assert_eq!(
        c.state_manager.expected.lock().unwrap()[0].command_id,
        Some(4)
    );
    assert_eq!(c.state_manager.stops.load(Ordering::SeqCst), 1);
}

/// The file has to exist (`:326-330`)
#[test]
fn test_start_missing_local_file() {
    let c = Components::new();
    let error = StartPrint::new(c.context(), "/local/a.gcode", None, Source::Connect)
        .run_command()
        .unwrap_err();
    assert!(matches!(error, CommandError::FileNotFound(_)));
}

/// The `sd_card` fixture (`:333-338`): the SD card knows the short name
fn with_sd_card(c: &Components) {
    let mut model = c.model.lock().unwrap();
    model.sd_card = Some(Arc::new(Mutex::new(
        crate::ports::prusalink::module_data_classes::SDCardData {
            expecting_insertion: false,
            invalidated: false,
            is_flash_air: false,
            last_updated: 0.0,
            last_checked_flash_air: 0.0,
            sd_state: crate::ports::prusalink::model_classes::SDState::Present,
            files: None,
            sfn_to_lfn_paths: Default::default(),
            lfn_to_sfn_paths: indexmap::IndexMap::from([(
                "/Dir/long name.gcode".to_owned(),
                "/DIR~1/LON~1.GCO".to_owned(),
            )]),
            mixed_to_lfn_paths: Default::default(),
        },
    )));
}

/// The file on the SD card is loaded by its short name and started (`:341-352`)
#[test]
fn test_start_sd_file() {
    let c = Components::new();
    with_sd_card(&c);
    c.queue
        .answer(vec![groups(&[("ok", Some("File opened"))])], true);
    StartPrint::new(
        c.context(),
        "/SD Card/Dir/long name.gcode",
        None,
        Source::Connect,
    )
    .run_command()
    .unwrap();
    assert_eq!(c.queue.messages(), vec!["M23 /dir~1/lon~1.gco", "M24"]);
    assert_eq!(c.state_manager.printing.load(Ordering::SeqCst), 1);
}

/// An unknown path is tried as it is (`:355-363`)
#[test]
fn test_start_sd_file_with_short_path() {
    let c = Components::new();
    with_sd_card(&c);
    c.queue
        .answer(vec![groups(&[("ok", Some("File opened"))])], true);
    StartPrint::new(
        c.context(),
        "/SD Card/DIR~1/FILE~1.GCO",
        None,
        Source::Connect,
    )
    .run_command()
    .unwrap();
    assert_eq!(c.queue.messages()[0], "M23 /dir~1/file~1.gco");
}

/// Printer refuses the file (`:366-375`)
#[test]
fn test_start_sd_file_cannot_be_opened() {
    let c = Components::new();
    with_sd_card(&c);
    c.queue.answer(vec![groups(&[("ok", None)])], true);
    let error = StartPrint::new(
        c.context(),
        "/SD Card/Dir/long name.gcode",
        None,
        Source::Connect,
    )
    .run_command()
    .unwrap_err();
    assert!(error.is_command_failed());
    assert!(c.job.paths.lock().unwrap().is_empty());
}

/// No match at all means a failure too (`:378-384`)
#[test]
fn test_start_sd_file_no_answer() {
    let c = Components::new();
    with_sd_card(&c);
    let error = StartPrint::new(
        c.context(),
        "/SD Card/Dir/long name.gcode",
        None,
        Source::Connect,
    )
    .run_command()
    .unwrap_err();
    assert!(error.is_command_failed());
}

// --- re-print ---

/// The last job path is printed again (`:389-396`)
#[test]
fn test_reprint_uses_the_last_path() {
    let c = Components::new();
    c.job_data().lock().unwrap().last_job_path = Some("/local/a.gcode".to_owned());
    let command = RePrint::new(c.context(), None, Source::Connect).unwrap();
    assert_eq!(command.start_print.path_string, "/local/a.gcode");
}

/// No last job means an empty path (`:399-402`)
#[test]
fn test_reprint_without_a_job() {
    let c = Components::new();
    let command = RePrint::new(c.context(), None, Source::Connect).unwrap();
    assert_eq!(command.start_print.path_string, "");
}

/// The failure is announced on the printer (`:405-417`)
#[test]
fn test_reprint_failure_beeps() {
    let c = Components::new();
    c.job_data().lock().unwrap().last_job_path = Some("/local/a.gcode".to_owned());
    let command = RePrint::new(c.context(), None, Source::Connect).unwrap();
    let error = command.run().unwrap_err();
    assert!(error.is_command_failed());
    assert_eq!(
        c.queue.messages(),
        vec!["M300 P200 S600", "M117 \u{7E}Cannot re-print"]
    );
}

// --- gcode ---

/// Every non empty line is run, the first state change is expected (`:420-432`)
#[test]
fn test_execute_gcode() {
    let c = Components::new();
    ExecuteGcode::new(
        c.context(),
        "G28\r\n\nM105\n   \n",
        Some(2),
        Source::Connect,
    )
    .run_command()
    .unwrap();
    assert_eq!(
        *c.queue.sent.lock().unwrap(),
        vec![("G28".to_owned(), true), ("M105".to_owned(), true)]
    );
    assert_eq!(c.state_manager.stops.load(Ordering::SeqCst), 1);
}

/// Gcodes are never run in these states (`:435-439`)
#[test]
fn test_execute_gcode_in_wrong_state() {
    for state in [State::Printing, State::Attention, State::Error] {
        let c = Components::new();
        c.state_data().lock().unwrap().current_state = state;
        let error = ExecuteGcode::new(c.context(), "G28", None, Source::Connect)
            .run_command()
            .unwrap_err();
        assert!(error.is_command_failed());
    }
}

/// The printer rejects the line (`:449-460`)
#[test]
fn test_execute_gcode_rejected() {
    for (group, message) in [("unknown", "Unknown command"), ("cold", "Cold extrusion")] {
        let c = Components::new();
        let other = if group == "unknown" {
            "cold"
        } else {
            "unknown"
        };
        c.queue
            .answer(vec![groups(&[(group, Some("x")), (other, None)])], true);
        let error = ExecuteGcode::new(c.context(), "G28", None, Source::Connect)
            .run_command()
            .unwrap_err();
        assert!(error.message().contains(message), "{error:?}");
    }
}

/// An unconfirmed instruction means the interruption (`:463-470`)
#[test]
fn test_execute_gcode_interrupted() {
    let c = Components::new();
    c.queue.answer(vec![], false);
    let command = ExecuteGcode::new(c.context(), "G28", None, Source::Connect);
    command.base.quit_evt.set();
    let error = command.run_command().unwrap_err();
    assert!(error.message().contains("interrupted"));
}

/// The helper makes a change with the default source (`:473-476`)
#[test]
fn test_execute_gcode_state_change_helper() {
    assert_eq!(
        ExecuteGcode::get_state_change(Source::Wui).default_source,
        Some(Source::Wui)
    );
}

// --- filament ---

/// `PARAMETERS` (`:481`)
fn parameters() -> Option<Map<String, Value>> {
    json!({"bed_temperature": 60, "nozzle_temperature": 215})
        .as_object()
        .cloned()
}

/// `filament_enqueued(command_class, nozzle_temp)` (`:484-492`): the messages, in order (the
/// source's `do_instruction` is the last one).
fn filament_enqueued(load: bool, nozzle_temp: Option<f64>) -> Vec<String> {
    let c = Components::new();
    c.model.lock().unwrap().latest_telemetry.temp_nozzle = nozzle_temp;
    if load {
        LoadFilament::new(c.context(), parameters(), None, Source::Connect)
            .run_command()
            .unwrap();
    } else {
        UnloadFilament::new(c.context(), parameters(), None, Source::Connect)
            .run_command()
            .unwrap();
    }
    c.queue.messages()
}

/// The nozzle is heated and waited for (`:495-500`)
#[test]
fn test_load_filament_when_cold() {
    let enqueued = filament_enqueued(true, Some(25.0));
    assert_eq!(enqueued[..3], ["M140 S60", "M109 S195", "M104 S215"]);
    assert_eq!(enqueued[3..5], ["M300 P500 S1", "M0 Insert the filament"]);
    assert_eq!(enqueued[5..], ["M701"]);
}

/// No waiting when the nozzle is hot enough (`:503-506`)
#[test]
fn test_load_filament_when_hot() {
    let enqueued = filament_enqueued(true, Some(215.0));
    assert!(!enqueued.iter().any(|line| line.starts_with("M109")));
}

/// Unknown temperature means waiting (`:509-512`)
#[test]
fn test_load_filament_unknown_temperature() {
    let enqueued = filament_enqueued(true, None);
    assert!(enqueued.contains(&"M109 S195".to_owned()));
}

/// Unload preheats and runs M702 (`:515-519`)
#[test]
fn test_unload_filament() {
    let enqueued = filament_enqueued(false, Some(25.0));
    assert_eq!(enqueued[0], "M140 S60");
    assert_eq!(enqueued.last().unwrap(), "M702");
}

/// Not while printing (`:522-527`)
#[test]
fn test_filament_in_wrong_state() {
    for state in [State::Printing, State::Attention, State::Error] {
        let c = Components::new();
        c.state_data().lock().unwrap().current_state = state;
        let error = LoadFilament::new(c.context(), parameters(), None, Source::Connect)
            .run_command()
            .unwrap_err();
        assert!(error.is_command_failed());
    }
}

// --- reset ---

/// The `reset` fixture (`:532-544`): the boot is confirmed at once
fn reset() -> (ResetPrinter, Components) {
    let c = Components::new();
    c.parser.fire_on(&PRINTER_BOOT_REGEX);
    let mut command = ResetPrinter::new(c.context(), None, Source::Connect);
    command.timeout = 0.05;
    (command, c)
}

/// The printer is reset and the boot message awaited (`:547-552`)
#[test]
fn test_reset_printer() {
    let (command, c) = reset();
    command.run_command().unwrap();
    assert_eq!(c.adapter.resets.load(Ordering::SeqCst), 1);
    assert_eq!(c.parser.removed.lock().unwrap().len(), 1);
    assert_eq!(c.state_manager.expected.lock().unwrap().len(), 1);
}

/// The reset is attempted anyway (`:555-559`)
#[test]
fn test_reset_printer_ignores_failing_reset_mode() {
    let (mut command, c) = reset();
    // reset.change.side_effect = CommandFailed
    command.change_reset_mode = |_, _, _, _| Err(CommandError::Failed(String::new()));
    command.run_command().unwrap();
    assert_eq!(c.adapter.resets.load(Ordering::SeqCst), 1);
}

/// The printer does not boot (`:567-577`)
#[test]
fn test_reset_printer_ignored() {
    let c = Components::new();
    let mut command = ResetPrinter::new(c.context(), None, Source::Connect);
    command.timeout = 0.02;
    let error = command.run_command().unwrap_err();
    assert!(error.is_command_failed());
}

// --- job info ---

/// `job_ready(model)` (`:608-618`): The job which can be described
fn job_ready(c: &Components) {
    {
        let data = c.job_data();
        let mut job = data.lock().unwrap();
        job.job_state = JobState::InProgress;
        job.job_id = Some(5);
        job.selected_file_path = Some("/local/a.gcode".to_owned());
    }
    {
        let mut model = c.model.lock().unwrap();
        model.latest_telemetry.time_printing = Some(10);
        model.latest_telemetry.time_remaining = Some(20);
        model.latest_telemetry.progress = Some(30);
    }
    c.state_data().lock().unwrap().current_state = State::Printing;
}

/// The info is available only for a known job (`:621-629`)
#[test]
fn test_job_info_unavailable() {
    for attribute in ["job_state", "job_id", "selected_file_path"] {
        let c = Components::new();
        job_ready(&c);
        {
            let data = c.job_data();
            let mut job = data.lock().unwrap();
            match attribute {
                "job_state" => job.job_state = JobState::Idle,
                "job_id" => job.job_id = None,
                _ => job.selected_file_path = None,
            }
        }
        let error = JobInfo::new(c.context(), None, Source::Connect)
            .run_command()
            .unwrap_err();
        assert!(error.is_command_failed(), "{attribute}");
    }
}

/// The info is compiled from the job and telemetry (`:632-647`)
#[test]
fn test_job_info() {
    for (command_id, for_connect) in [(None, false), (Some(4), true)] {
        let c = Components::new();
        job_ready(&c);
        *c.job.info.lock().unwrap() = json!({"path": "/x"}).as_object().unwrap().clone();
        let response = JobInfo::new(c.context(), command_id, Source::Connect)
            .run_command()
            .unwrap();
        assert_eq!(*c.job.for_connect.lock().unwrap(), vec![for_connect]);
        assert_eq!(response["job_id"], 5);
        assert_eq!(response["event"], "JOB_INFO");
        assert_eq!(response["state"], "PRINTING");
        assert_eq!(
            (
                &response["time_printing"],
                &response["time_remaining"],
                &response["progress"],
                &response["path"]
            ),
            (&json!(10), &json!(20), &json!(30), &json!("/x"))
        );
        assert_eq!(response["source"], "CONNECT");
    }
}

// --- ready ---

/// The ready state is set from the idle ones (`:650-661`)
#[test]
fn test_set_ready() {
    for state in [State::Idle, State::Ready] {
        let c = Components::new();
        *c.state_manager.state.lock().unwrap() = state;
        SetReady::new(c.context(), Some(1), Source::Connect)
            .run_command()
            .unwrap();
        assert_eq!(c.state_manager.ready.load(Ordering::SeqCst), 1);
        assert_eq!(c.queue.messages(), vec!["M72 S1"]);
    }
}

/// Only an idle printer (`:664-668`)
#[test]
fn test_set_ready_in_wrong_state() {
    let c = Components::new();
    *c.state_manager.state.lock().unwrap() = State::Printing;
    let error = SetReady::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap_err();
    assert!(error.is_command_failed());
}

/// Back to idle (`:671-678`)
#[test]
fn test_cancel_ready() {
    let c = Components::new();
    c.state_data().lock().unwrap().base_state = State::Ready;
    CancelReady::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap();
    assert_eq!(c.queue.messages(), vec!["M72 S0"]);
    assert_eq!(c.state_manager.idle.load(Ordering::SeqCst), 1);
}

/// The LCD is reset even then (`:681-689`)
#[test]
fn test_cancel_ready_when_not_ready() {
    let c = Components::new();
    let error = CancelReady::new(c.context(), None, Source::Connect)
        .run_command()
        .unwrap_err();
    assert!(error.is_command_failed());
    assert_eq!(c.queue.messages(), vec!["M72 S0"]);
    assert_eq!(c.state_manager.idle.load(Ordering::SeqCst), 0);
}

// --- power panic recovery ---

/// The `recovery` fixture (`:687-707`): a real pp file and its G-code file
fn recovery(name: &str) -> (PPRecovery, Components, std::path::PathBuf) {
    let c = Components::new();
    let dir = std::env::temp_dir().join(format!("pp-recovery-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let gcode = dir.join("a.gcode");
    std::fs::write(&gcode, "G28").unwrap();
    let pp_file = dir.join("pp.json");
    std::fs::write(
        &pp_file,
        json!({
            "file_path": gcode.to_string_lossy(), "connect_path": "/local/a.gcode",
            "message_number": 100, "gcode_number": 50})
        .to_string(),
    )
    .unwrap();
    c.file_printer_data().lock().unwrap().pp_file_path = pp_file.to_string_lossy().into_owned();
    c.file_printer.pp_exists.store(true, Ordering::SeqCst);
    c.queue
        .answer(vec![groups(&[("data", Some("05 00 00 00"))])], true);
    (
        PPRecovery::new(c.context(), None, Source::Connect),
        c,
        gcode,
    )
}

/// The print continues from the right line (`:710-718`)
#[test]
fn test_pp_recovery() {
    let (command, c, gcode) = recovery("ok");
    command.run_command().unwrap();
    assert_eq!(*c.queue.message_numbers.lock().unwrap(), vec![5]);
    // gcode number + (line number from the printer - message number)
    assert_eq!(
        *c.file_printer.printed.lock().unwrap(),
        vec![(
            gcode.to_string_lossy().into_owned(),
            Some(50 + (5 - 100) - 1)
        )]
    );
    assert_eq!(
        *c.job.paths.lock().unwrap(),
        vec![("/local/a.gcode".to_owned(), false, false)]
    );
}

/// Nothing to do while recovering (`:721-725`)
#[test]
fn test_pp_recovery_already_running() {
    let (command, c, _) = recovery("running");
    c.file_printer_data().lock().unwrap().recovering = true;
    command.run_command().unwrap();
    assert!(c.file_printer.printed.lock().unwrap().is_empty());
}

/// The failure is shown on the printer, which is stopped (`:728-734`)
#[test]
fn test_pp_recovery_without_pp_file() {
    let (command, c, _) = recovery("no-file");
    c.file_printer.pp_exists.store(false, Ordering::SeqCst);
    let error = command.run_command().unwrap_err();
    assert!(error.is_command_failed());
    assert_eq!(
        c.queue.messages(),
        vec!["M117 \u{7E}Recovery failed", "M603"]
    );
}

/// A corrupted pp file fails the recovery like a missing one (#1015) (`:737-747`)
#[test]
fn test_pp_recovery_invalid_pp_file() {
    for (i, content) in ["", "{", "[]"].into_iter().enumerate() {
        let (command, c, _) = recovery(&format!("invalid-{i}"));
        let pp_file = c.file_printer_data().lock().unwrap().pp_file_path.clone();
        std::fs::write(&pp_file, content).unwrap();
        let error = command.run_command().unwrap_err();
        assert!(error.is_command_failed());
        assert!(error.message().contains("invalid"));
        assert!(!std::path::Path::new(&pp_file).exists());
        assert!(c.file_printer.printed.lock().unwrap().is_empty());
        // `enqueue.call_args_list`: the D3 read goes through `do_matchable`, which the source
        // patches apart; here the fake queue has both
        assert_eq!(
            c.queue.messages(),
            vec!["D3 AxF91 C4", "M117 \u{7E}Recovery failed", "M603"]
        );
    }
}

/// The printer did not tell the line number (`:750-754`)
#[test]
fn test_pp_recovery_without_position() {
    let (command, c, _) = recovery("no-position");
    c.queue.answers.lock().unwrap().clear();
    let error = command.run_command().unwrap_err();
    assert!(error.message().contains("file position"));
}

/// The file disappeared (`:757-762`)
#[test]
fn test_pp_recovery_file_gone() {
    let (command, c, gcode) = recovery("gone");
    std::fs::remove_file(&gcode).unwrap();
    let error = command.run_command().unwrap_err();
    assert!(error.message().contains("disappeared"));
    assert!(c.file_printer.printed.lock().unwrap().is_empty());
}
