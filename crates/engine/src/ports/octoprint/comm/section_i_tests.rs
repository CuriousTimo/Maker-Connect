//! Tests of `comm.rs`, the port of OctoPrint 2.0.2 `src/octoprint/plugins/serial_connector/serial_comm.py`.
//! Section I (serial_comm.py:4621-5845). OctoPrint's tests (`tests/plugins/serial_connector/test_serial_comm.py`,
//! `test_serial_comm_helpers.py`) cover none of it but through `TestSerialCommErrorHandling`, whose
//! `test_other_error_disconnect` (it needs `_trigger_emergency_stop`) is un-ignored in
//! `section_h_tests`. Every test here is OURS (`ours_*`). None opens a serial port or starts
//! `start()`: the serial object is a recording fake.
use super::*;
use std::sync::Mutex;

/// a recording serial object: every `write` is kept; the results are scripted, then all written
struct Wire {
    written: Mutex<Vec<u8>>,
    calls: Mutex<Vec<Vec<u8>>>,
    results: Mutex<std::collections::VecDeque<Result<Option<i64>, SerialError>>>,
}

impl Wire {
    fn new(results: Vec<Result<Option<i64>, SerialError>>) -> Arc<Wire> {
        Arc::new(Wire {
            written: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
            results: Mutex::new(results.into()),
        })
    }
    fn text(&self) -> String {
        String::from_utf8(self.written.lock().unwrap().clone()).unwrap()
    }
}

impl SerialTransport for Wire {
    fn port(&self) -> Option<Option<String>> {
        Some(Some("/dev/ttyFAKE".to_string()))
    }
    fn close(&self) -> Result<(), String> {
        Ok(())
    }
    fn str(&self) -> String {
        "Wire".to_string()
    }
    fn set_timeout(&self, _timeout: f64) {}
    fn timeout(&self) -> Option<f64> {
        None
    }
    fn set_baudrate(&self, _baudrate: i64) {}
    fn readline(&self) -> Result<Vec<u8>, SerialError> {
        Ok(Vec::new())
    }
    fn write(&self, data: &[u8]) -> Result<Option<i64>, SerialError> {
        self.calls.lock().unwrap().push(data.to_vec());
        let result = self
            .results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(Some(data.len() as i64)));
        if let Ok(Some(n)) = &result {
            let n = (*n).clamp(0, data.len() as i64) as usize;
            self.written.lock().unwrap().extend_from_slice(&data[..n]);
        }
        if let Ok(None) = &result {
            self.written.lock().unwrap().extend_from_slice(data);
        }
        result
    }
}

#[allow(non_snake_case)]
fn Profile(bed: bool, extruders: i64) -> PrinterProfileManager {
    PrinterProfileManager::with_current(
        serde_json::json!({"extruder": {"count": extruders}, "heatedBed": bed, "heatedChamber": false}),
    )
}

/// an operational comm that has its firmware info (no checksums unless asked) on a `Wire`
fn comm_on(wire: &Arc<Wire>, configure: impl FnOnce(&mut MachineCom)) -> Arc<MachineCom> {
    let mut c = MachineCom::new(
        Profile(true, 1).get_current_or_default(),
        None,
        None,
        Some(Arc::new(DefaultMachineComPrintCallback)),
    );
    configure(Arc::get_mut(&mut c).expect("nothing else holds the comm yet"));
    c._serial.set(Some(wire.clone()));
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._firmware_info_received.set(true);
    c
}

fn cmd(s: &str) -> QueuedCommand {
    QueuedCommand::Command(s.to_string())
}

fn send(c: &Arc<MachineCom>, s: &str) -> Option<bool> {
    c.send_command(cmd(s), None, false, false, false, None, None)
}

fn enable_emergency_parser(c: &MachineCom) {
    c._capability_support
        .with_mut(|d| d.insert(MachineCom::CAPABILITY_EMERGENCY_PARSER, Some(true)));
    c._firmware_capabilities
        .with_mut(|d| d.insert(MachineCom::CAPABILITY_EMERGENCY_PARSER, true));
}

fn queued_commands(c: &MachineCom) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(entry) = c._send_queue.get(false, None) {
        c._send_queue.task_done().unwrap();
        match entry {
            SendQueueEntry::Line {
                command: QueuedCommand::Command(s),
                ..
            } => out.push(s),
            _ => out.push("<marker>".to_string()),
        }
    }
    out
}

#[test]
fn ours_checksum_line_is_n_number_text_star_xor() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    // N0 M110 N0*125 is the line OctoPrint sends to reset the line number
    c._do_send_with_checksum(b"M110 N0", 0);
    assert_eq!("N0 M110 N0*125\n", wire.text());
}

#[test]
fn ours_emergency_commands_jump_the_queue_and_use_up_an_ok_with_the_emergency_parser() {
    for command in ["M108", "M410"] {
        let wire = Wire::new(vec![]);
        let c = comm_on(&wire, |_| {});
        enable_emergency_parser(&c);
        c._clear_to_send.set();
        assert!(c._enqueue_for_sending(cmd("G1 X1"), None, None, None, false, None));

        // `sendCommand` forces an emergency command (serial_comm.py:1343); `_gcode_..._queuing` does not
        // exist for it, `_command_phase_queuing` sends it at once (serial_comm.py:5774, 5723)
        assert_eq!(
            Some(false),
            send(&c, command),
            "{command}: not enqueued, sent directly"
        );
        assert_eq!(
            format!("{command}\n"),
            wire.text(),
            "{command} written ahead of the queue"
        );
        assert_eq!(0, c._clear_to_send.counter(), "{command} uses up an ok");
        assert_eq!(
            vec!["G1 X1".to_string()],
            queued_commands(&c),
            "{command} is not in the send queue"
        );
    }
}

/// Ours (#239): stopping a card print sends the SD cancel command `M524`, then M108, at once with
/// the emergency parser, also while an `ok` is still owed (no clear to send); M27 and M26 S0 stay
/// waiting. Without the emergency parser, both wait in line as in OctoPrint.
#[test]
fn ours_sd_cancel_m524_jumps_the_queue_with_the_emergency_parser() {
    for parser in [true, false] {
        let wire = Wire::new(vec![]);
        let c = comm_on(&wire, |c| {
            c._sdCancelCommand = Some(Value::String("M524".to_string()));
            c._abort_heatup_on_cancel = Some(true);
            c._log_position_on_cancel = Some(false);
        });
        if parser {
            enable_emergency_parser(&c);
        }
        c._state.set(MachineCom::STATE_PRINTING);
        c._currentFile
            .set(Some(Arc::new(PrintingSdFileInformation::new(
                "a.gco", None, None,
            ))));
        c.cancel_print(None, false, None, None, false);

        // what still waits for an `ok`: the send queue, then the job queue
        let mut jobs = queued_commands(&c);
        while let Ok((QueuedCommand::Command(s), ..)) = c._job_queue.get(false, None) {
            jobs.push(s);
        }
        if parser {
            assert_eq!("M524\nM108\n", wire.text());
            // one `ok` used up, by M108 only: the abort drops what Marlin had queued
            assert_eq!(-1, c._clear_to_send.counter());
            assert_eq!(vec!["M27", "M26 S0"], jobs);
        } else {
            assert_eq!("", wire.text());
            assert_eq!(vec!["M108", "M524", "M27", "M26 S0"], jobs);
        }
        c._currentFile.set(None);
        c._state.set(MachineCom::STATE_NONE);
    }
}

#[test]
fn ours_emergency_commands_are_queued_in_order_without_the_emergency_parser() {
    for command in ["M108", "M410"] {
        let wire = Wire::new(vec![]);
        let c = comm_on(&wire, |_| {});
        c._clear_to_send.set();
        assert!(c._enqueue_for_sending(cmd("G1 X1"), None, None, None, false, None));

        assert_eq!(Some(true), send(&c, command));
        assert_eq!("", wire.text(), "{command}: nothing is written");
        assert_eq!(1, c._clear_to_send.counter(), "{command}: no ok is used up");
        assert_eq!(
            vec!["G1 X1".to_string(), command.to_string()],
            queued_commands(&c)
        );
    }
}

#[test]
fn ours_m112_is_sent_plain_and_with_checksum_then_the_heaters_off_then_closes() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    // M112 needs no EMERGENCY_PARSER (`_gcode_M112_queuing`, serial_comm.py:5638)
    assert_eq!(Some(false), send(&c, "M112"));
    let text = wire.text();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!("M112", lines[0]);
    assert_eq!("N1 M112*32", lines[1]);
    assert!(lines[2].starts_with("N2 M104 T0 S0*"), "{lines:?}");
    assert!(lines[3].starts_with("N3 M140 S0*"), "{lines:?}");
    assert_eq!(4, lines.len());
    assert_eq!(
        "Closing serial port due to emergency stop M112.",
        c.get_error_string()
    );
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
}

#[test]
fn ours_blocked_commands_are_not_sent() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    // M0 is in `serial.blockedCommands`
    assert_eq!(Some(false), send(&c, "M0"));
    assert!(queued_commands(&c).is_empty());
}

#[test]
fn ours_bed_commands_are_suppressed_without_a_heated_bed() {
    let wire = Wire::new(vec![]);
    let c = MachineCom::new(Profile(false, 1).get_current_or_default(), None, None, None);
    c._serial.set(Some(wire.clone()));
    c._state.set(MachineCom::STATE_OPERATIONAL);
    assert_eq!(Some(false), send(&c, "M140 S60"));
    assert_eq!(Some(false), send(&c, "M190 S60"));
    assert!(queued_commands(&c).is_empty());
    assert!(c._terminal_log.with(|l| l.iter().any(|m| {
        m.starts_with("Warn: Not sending \"M140 S60\", printer profile has no heated bed")
    })));
    assert_eq!(Some(true), send(&c, "M104 S200"));
}

#[test]
fn ours_a_tool_the_profile_does_not_have_is_not_queued_and_a_tool_change_is_tracked() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    assert_eq!(Some(false), send(&c, "T3"));
    assert!(c._terminal_log.with(|l| {
        l.iter()
            .any(|m| m.starts_with("Warn: Not queuing T3, that tool doesn't exist"))
    }));
    assert_eq!(Some(true), send(&c, "T0"));
    assert_eq!(vec!["T0".to_string()], queued_commands(&c));

    c._process_command_phase("sent", "T0", None, None, None, None);
    assert_eq!(0, c._currentTool.get());
    assert_eq!(Some(0), c._toolBeforeChange.get());
}

#[test]
fn ours_sent_phase_tracks_z_f_fan_and_targets() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    c.last_temperature
        .with_mut(|t| t.set_tool(0, Some(20.0), None));

    c._process_command_phase("sent", "G1 Z5.5 F3000", None, None, None, None);
    assert_eq!(Some(5.5), c._currentZ.get());
    assert_eq!(Some(3000.0), c._currentF.get());

    c._process_command_phase("sent", "M106 S128", None, None, None, None);
    assert_eq!(Some(128), c.last_fanspeed.get());
    c._process_command_phase("sent", "M107", None, None, None, None);
    assert_eq!(Some(0), c.last_fanspeed.get());

    c._process_command_phase("sent", "M104 S200", None, None, None, None);
    assert_eq!(Some(200.0), c.last_temperature.with(|t| t.tools())[0].1.1);
    c._process_command_phase("sent", "M140 S60", None, None, None, None);
    assert_eq!(Some(60.0), c.last_temperature.with(|t| t.bed()).1);

    c._process_command_phase("sent", "M109 S210", None, None, None, None);
    assert!(
        c._heating.get() && c._long_running_command.get() && c._heatupWaitStartTime.get().is_some()
    );
    assert_eq!(Some(210.0), c.last_temperature.with(|t| t.tools())[0].1.1);
}

/// Ours (#239): while cancelling, a pause's line is dropped at sending; the cancel's own lines
/// and other lines go on.
#[test]
fn ours_a_waiting_pause_is_not_sent_once_cancelling() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    let tagged = |names: &[&str]| -> Option<Tags> {
        Some(Rc::new(RefCell::new(
            names.iter().map(|s| s.to_string()).collect(),
        )))
    };
    let send = |names: &[&str]| {
        c._process_command_phase(
            "sending",
            "M25",
            None,
            Some("M25".to_string()),
            None,
            tagged(names),
        )
    };
    assert_eq!(1, send(&["trigger:pause"]).len(), "not cancelling: sent");
    c._state.set(MachineCom::STATE_CANCELLING);
    assert!(send(&["trigger:pause"]).is_empty(), "the pause's M25");
    assert_eq!(1, send(&["trigger:cancel"]).len(), "the cancel's own M25");
    assert_eq!(1, send(&["source:api"]).len(), "another line");
    c._state.set(MachineCom::STATE_NONE);
}

#[test]
fn ours_g4_extends_the_timeout_and_m110_resets_the_line_number() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    let before = time_monotonic();
    c._process_command_phase("sent", "G4 P2000", None, None, None, None);
    assert!(c._dwelling_until.get().unwrap() >= before + 2.0);
    assert!(c._timeout.get().unwrap() >= before + 2.0);

    c._current_line.set(9);
    c._lastLines.with_mut(|l| l.append(b"x".to_vec()));
    c._resendDelta.set(Some(1));
    c._process_command_phase("sending", "M110 N5", None, None, None, None);
    assert_eq!(5, c._current_line.get());
    assert!(c._lastLines.with(|l| l.is_empty()));
    assert_eq!(None, c._resendDelta.get());
}

#[test]
fn ours_long_running_commands_set_the_flag_when_sending() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    c._process_command_phase("sending", "G28", None, None, None, None);
    assert!(c._long_running_command.get());
}

#[test]
fn ours_a_command_type_that_is_already_queued_is_not_enqueued_again() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    assert!(c._enqueue_for_sending(cmd("M105"), None, Some("temperature"), None, false, None));
    assert!(!c._enqueue_for_sending(cmd("M105"), None, Some("temperature"), None, false, None));
    assert_eq!(1, c._send_queue.qsize());
}

#[test]
fn ours_a_write_that_times_out_is_tried_once_more() {
    let wire = Wire::new(vec![Err(SerialError::new(
        "SerialTimeoutException",
        "Write timeout",
        true,
    ))]);
    let c = comm_on(&wire, |_| {});
    c._do_send_without_checksum(b"M105", true);
    assert_eq!(
        vec![b"M105\n".to_vec(), b"M105\n".to_vec()],
        *wire.calls.lock().unwrap()
    );
    assert_eq!("M105\n", wire.text());
    assert!(c._terminal_log.with(|l| {
        l.iter()
            .any(|m| m == "Serial timeout while writing to serial port, trying again.")
    }));
    assert_eq!(1, c._transmitted_lines.get());
}

#[test]
fn ours_a_partial_write_sends_the_rest() {
    let wire = Wire::new(vec![Ok(Some(2))]);
    let c = comm_on(&wire, |_| {});
    c._do_send_without_checksum(b"M105", true);
    assert_eq!(
        vec![b"M105\n".to_vec(), b"05\n".to_vec()],
        *wire.calls.lock().unwrap()
    );
    assert_eq!("M105\n", wire.text());
}

#[test]
fn ours_a_write_that_gives_no_count_counts_as_everything_written() {
    let wire = Wire::new(vec![Ok(None)]);
    let c = comm_on(&wire, |_| {});
    c._do_send_without_checksum(b"M105", true);
    assert_eq!(1, wire.calls.lock().unwrap().len());
}

#[test]
fn ours_nothing_written_in_too_many_passes_closes_with_an_error() {
    let wire = Wire::new(vec![Ok(Some(0)), Ok(Some(0)), Ok(Some(0))]);
    let c = comm_on(&wire, |c| c._max_write_passes = Some(1));
    c._do_send_without_checksum(b"M105", true);
    assert_eq!(2, wire.calls.lock().unwrap().len());
    assert_eq!("Could not write to serial port", c.get_error_string());
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
    assert_eq!(1, c._transmitted_lines.get());
}

#[test]
fn ours_any_other_write_error_closes_with_the_error_text() {
    let wire = Wire::new(vec![Err(SerialError::serial_exception(
        "write failed: boom",
    ))]);
    let c = comm_on(&wire, |_| {});
    c._do_send_without_checksum(b"M105", true);
    assert_eq!("SerialException: write failed: boom", c.get_error_string());
    assert_eq!(1, wire.calls.lock().unwrap().len());
}

#[test]
fn ours_checksums_are_used_while_the_firmware_has_not_reported_and_for_m110() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    assert!(!c._needs_checksum(Some("G1")));
    assert!(c._needs_checksum(Some("M110")), "checksumRequiringCommands");
    assert!(!c._needs_checksum(None));
    c._firmware_info_received.set(false);
    assert!(c._needs_checksum(Some("G1")));
    assert!(
        !c._needs_checksum(None),
        "unknown commands only with sendChecksumWithUnknownCommands"
    );
    c._do_send("G1 X1", Some("G1"));
    assert!(wire.text().starts_with("N1 G1 X1*"));
    assert_eq!(2, c._current_line.get());
}

#[test]
fn ours_the_send_loop_sends_an_enqueued_command_and_stops_when_it_is_closed_down() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    c._send_queue_active.set(true);
    c._clear_to_send.set();
    assert_eq!(Some(true), send(&c, "G28"));

    let runner = c.clone();
    let handle = std::thread::spawn(move || runner._send_loop());
    let started = std::time::Instant::now();
    while wire.text().is_empty() && started.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!("G28\n", wire.text());
    assert!(
        c._long_running_command.get(),
        "G28 is a long running command"
    );

    // the ok that the loop waits for, then the end: inactive and a marker
    c._send_queue_active.set(false);
    c._send_queue
        .put(
            SendQueueEntry::Marker(SendQueueMarker::new(None)),
            None,
            None,
            true,
            None,
        )
        .unwrap();
    c._clear_to_send.set();
    handle.join().expect("the send loop ends");
}

#[test]
fn ours_an_empty_line_is_not_sent_and_a_marker_runs_its_callback() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    c._send_queue_active.set(true);
    let ran = Arc::new(AtomicBool::new(false));
    let flag = ran.clone();
    assert!(c._enqueue_for_sending(cmd("   "), None, None, None, false, None));
    assert!(c._enqueue_for_sending(
        QueuedCommand::Marker(
            SendQueueMarker::new(Some(Box::new(move || flag.store(true, Ordering::SeqCst)))).0
        ),
        None,
        None,
        None,
        false,
        None
    ));
    c._clear_to_send.set();
    let runner = c.clone();
    let handle = std::thread::spawn(move || runner._send_loop());
    let started = std::time::Instant::now();
    while !ran.load(Ordering::SeqCst) && started.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(ran.load(Ordering::SeqCst));
    assert_eq!("", wire.text());
    c._send_queue_active.set(false);
    c._send_queue
        .put(
            SendQueueEntry::Marker(SendQueueMarker::new(None)),
            None,
            None,
            true,
            None,
        )
        .unwrap();
    c._clear_to_send.set();
    handle.join().expect("the send loop ends");
}

#[test]
fn ours_at_commands_are_split_and_dispatched() {
    let wire = Wire::new(vec![]);
    let c = comm_on(&wire, |_| {});
    // `@pause` with the tag of the script that paused already does nothing; an unknown one neither
    let tags = Some(Rc::new(RefCell::new(
        ["script:afterPrintPaused".to_string()]
            .into_iter()
            .collect::<BTreeSet<_>>(),
    )));
    c._process_atcommand_phase("queuing", "@pause", tags.clone());
    c._process_atcommand_phase("queuing", "@nosuchcommand with parameters", None);
    assert!(queued_commands(&c).is_empty());
    // an `@` command is enqueued like any command (`gcode is None`), not sent as g-code
    assert_eq!(Some(true), send(&c, "@nosuchcommand"));
    assert_eq!(vec!["@nosuchcommand".to_string()], queued_commands(&c));
}

#[test]
fn ours_the_serial_text_is_encoded_with_the_serial_encoding() {
    let ascii = Some(Value::String("ascii".to_string()));
    assert_eq!(
        b"M117 caf?".to_vec(),
        encode_serial_text("M117 caf\u{e9}", &ascii, true)
    );
    assert_eq!(
        "M117 caf\u{e9}".as_bytes().to_vec(),
        encode_serial_text(
            "M117 caf\u{e9}",
            &Some(Value::String("utf-8".to_string())),
            true
        )
    );
    assert_eq!(
        b"M117 caf\xe9".to_vec(),
        encode_serial_text(
            "M117 caf\u{e9}",
            &Some(Value::String("latin-1".to_string())),
            true
        )
    );
    assert!(
        std::panic::catch_unwind(|| encode_serial_text(
            "caf\u{e9}",
            &Some(Value::String("ascii".to_string())),
            false
        ))
        .is_err()
    );
}

#[test]
fn ours_the_test_guard_keeps_tests_off_the_real_devices() {
    // `serial_list()` scans a temp directory, not /dev
    assert!(serial_list().is_empty());
    // `_open_serial` panics on a path outside the temp directory ...
    for port in [
        "/dev/ttyUSB0",
        "/dev/tty.usbmodem1",
        "/tmp/../dev/ttyUSB0",
        "relative",
        "COM3",
        "\\\\.\\COM3",
    ] {
        let c = MachineCom::new(Value::Null, None, None, None);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            c._open_serial(port, 115200, false)
        }));
        let text = result
            .unwrap_err()
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(text.starts_with("test guard:"), "{port}: {text}");
    }
    // ... but not on the nonexistent path every test may use
    let c = MachineCom::new(Value::Null, None, None, None);
    assert!(!c._open_serial("/dev/maker-connect-test-does-not-exist", 115200, false));
}
