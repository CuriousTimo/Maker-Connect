//! Tests of `comm.rs`, the port of OctoPrint 2.0.2 `src/octoprint/plugins/serial_connector/serial_comm.py`.
//! Section H (serial_comm.py:3427-4620).
//!
//! `TestSerialCommErrorHandling` (`tests/plugins/serial_connector/test_serial_comm.py:14-226`) is ported first, case by case.
//! Python tests `_handle_errors` / `_trigger_error` on `mock.create_autospec(MachineCom)` with
//! only those two methods real. There are no autospec mocks here: the object is a real
//! `MachineCom` (state PRINTING for `isPrinting`, no file for `isSdPrinting`, state ERROR for
//! `isError`) and each mock assertion is read off what the real methods do:
//!   * `_handle_ok` called  = `_ok_timeout` is set (only `_handle_ok` sets it here);
//!   * `_clear_to_send.set` called = `_clear_to_send` is set (the real `_handle_ok` sets it too:
//!     in `assert_recoverable` that is `_handle_ok`'s own, so it is checked to be set once);
//!   * `_changeState(STATE_ERROR)` + `close(is_error=True)` = the states reported are
//!     `[ERROR, CLOSED_WITH_ERROR]` (`close` is real) and `_errorValue` is set;
//!   * `cancelPrint` called = the `on_comm_error` callback was called with consequence
//!     `"cancel"` (`_handle_errors` calls it right before `cancelPrint`, which is real and
//!     returns at once for there is no file);
//!   * `_trigger_emergency_stop(close=False)` = the real method (serial_comm.py:5603) writes M112 to a
//!     recording serial object.
//! Every other test here is ours (`ours_*`): OctoPrint has none for these methods. None of them
//! opens a serial port, reaches a stub or starts a thread.
use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Rec {
    states: Mutex<Vec<i64>>,
    errors: Mutex<
        Vec<(
            String,
            String,
            Option<String>,
            Option<String>,
            Option<Vec<String>>,
        )>,
    >,
    logs: Mutex<Vec<String>>,
    progress: Mutex<usize>,
    job_done: Mutex<usize>,
}

impl MachineComPrintCallback for Rec {
    fn on_comm_state_change(&self, state: i64) {
        self.states.lock().unwrap().push(state);
    }
    fn on_comm_error(
        &self,
        error: &str,
        reason: &str,
        consequence: Option<&str>,
        faq: Option<&str>,
        logs: Option<&[String]>,
    ) {
        self.errors.lock().unwrap().push((
            error.to_string(),
            reason.to_string(),
            consequence.map(str::to_string),
            faq.map(str::to_string),
            logs.map(<[String]>::to_vec),
        ));
    }
    fn on_comm_log(&self, message: &str) {
        self.logs.lock().unwrap().push(message.to_string());
    }
    fn on_comm_progress(&self) {
        *self.progress.lock().unwrap() += 1;
    }
    fn on_comm_print_job_done(&self, _suppress_script: bool) {
        *self.job_done.lock().unwrap() += 1;
    }
}

/// what `EventManager::fire` got, from every test (filter by what the test sent)
static EVENTS: Mutex<Vec<(String, Option<Value>)>> = Mutex::new(Vec::new());

struct Sink;

impl super::super::events::EventSink for Sink {
    fn fire(&self, event: &str, payload: Option<Value>) {
        EVENTS.plock().push((event.to_string(), payload));
    }
}

fn install_sink() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| event_manager().set_sink(Arc::new(Sink)));
}

/// a scripted serial object: `readline` returns the queued results, then `b""`
struct Scripted {
    lines: Mutex<std::collections::VecDeque<Result<Vec<u8>, SerialError>>>,
    closed: Mutex<bool>,
    written: Mutex<Vec<u8>>,
}

impl Scripted {
    fn new(lines: Vec<Result<&[u8], SerialError>>) -> Arc<Self> {
        Arc::new(Scripted {
            lines: Mutex::new(lines.into_iter().map(|l| l.map(<[u8]>::to_vec)).collect()),
            closed: Mutex::new(false),
            written: Mutex::new(Vec::new()),
        })
    }
}

impl SerialTransport for Scripted {
    fn port(&self) -> Option<Option<String>> {
        Some(Some("/dev/ttyFAKE".to_string()))
    }
    fn close(&self) -> Result<(), String> {
        *self.closed.lock().unwrap() = true;
        Ok(())
    }
    fn str(&self) -> String {
        "Scripted".to_string()
    }
    fn set_timeout(&self, _timeout: f64) {}
    fn timeout(&self) -> Option<f64> {
        None
    }
    fn set_baudrate(&self, _baudrate: i64) {}
    fn readline(&self) -> Result<Vec<u8>, SerialError> {
        self.lines
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(Vec::new()))
    }
    fn write(&self, data: &[u8]) -> Result<Option<i64>, SerialError> {
        self.written.lock().unwrap().extend_from_slice(data);
        Ok(Some(data.len() as i64))
    }
}

/// the printer profile `_trigger_emergency_stop` reads (OURS)
#[allow(non_snake_case)]
fn StaticProfile() -> PrinterProfileManager {
    PrinterProfileManager::with_current(
        serde_json::json!({"extruder": {"count": 1}, "heatedBed": true, "heatedChamber": false}),
    )
}

fn new_comm(configure: impl FnOnce(&mut MachineCom)) -> (Arc<MachineCom>, Arc<Rec>) {
    install_sink();
    let rec = Arc::new(Rec::default());
    let mut c = MachineCom::new(Value::Null, None, None, Some(rec.clone()));
    configure(Arc::get_mut(&mut c).expect("nothing else holds the comm yet"));
    (c, rec)
}

// ---- tests/plugins/serial_connector/test_serial_comm.py TestSerialCommErrorHandling ----

/// `TestSerialCommErrorHandling.setUp`
fn set_up(configure: impl FnOnce(&mut MachineCom)) -> (Arc<MachineCom>, Arc<Rec>) {
    let (c, rec) = new_comm(|c| {
        // 2.0.2 tests/plugins/serial_connector/test_serial_comm.py:44
        c._error_handling = Some(json!("disconnect"));
        c._send_m112_on_error = Some(true);
        configure(c);
    });
    c._state.set(MachineCom::STATE_PRINTING); // isPrinting True (isSdPrinting False, isError False)
    (c, rec)
}

fn assert_handle_ok(c: &MachineCom) {
    assert!(c._ok_timeout.get().is_some());
    assert_eq!(1, c._clear_to_send.counter()); // the real `_handle_ok` sets it, once
}

fn assert_not_handle_ok(c: &MachineCom) {
    assert!(c._ok_timeout.get().is_none());
}

fn assert_last_comm_error(c: &MachineCom) {
    assert!(c._lastCommError.get().is_some());
}

fn assert_not_last_comm_error(c: &MachineCom) {
    assert!(c._lastCommError.get().is_none());
}

fn assert_disconnected(c: &MachineCom, rec: &Rec) {
    assert!(!c.get_error_string().is_empty());
    assert_eq!(
        vec![MachineCom::STATE_ERROR, MachineCom::STATE_CLOSED_WITH_ERROR],
        *rec.states.lock().unwrap()
    );
}

fn assert_not_disconnected(c: &MachineCom, rec: &Rec) {
    assert!(c.get_error_string().is_empty());
    assert!(rec.states.lock().unwrap().is_empty());
}

fn assert_print_cancelled(rec: &Rec) {
    let errors = rec.errors.lock().unwrap();
    assert_eq!(
        1,
        errors
            .iter()
            .filter(|e| e.2.as_deref() == Some("cancel"))
            .count()
    );
}

fn assert_not_print_cancelled(rec: &Rec) {
    assert_eq!(
        0,
        rec.errors
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.2.as_deref() == Some("cancel"))
            .count()
    );
}

fn assert_cleared_to_send(c: &MachineCom) {
    assert_eq!(1, c._clear_to_send.counter());
}

fn assert_not_cleared_to_send(c: &MachineCom) {
    assert_eq!(0, c._clear_to_send.counter());
}

fn assert_nop(c: &MachineCom, rec: &Rec) {
    assert_not_handle_ok(c);
    assert_not_last_comm_error(c);
    assert_not_disconnected(c, rec);
    assert_not_print_cancelled(rec);
    assert_not_cleared_to_send(c);
}

fn assert_recoverable(c: &MachineCom, rec: &Rec) {
    assert_handle_ok(c);

    assert_not_last_comm_error(c);
    assert_not_disconnected(c, rec);
    assert_not_print_cancelled(rec);
}

fn assert_resend(c: &MachineCom, rec: &Rec) {
    assert_last_comm_error(c);

    assert_not_handle_ok(c);
    assert_not_disconnected(c, rec);
    assert_not_print_cancelled(rec);
    assert_not_cleared_to_send(c);
}

#[test]
fn test_lineno_mismatch() {
    for line in [
        // Marlin
        "Error: Line Number is not Last Line Number+1, Last Line: 1",
        // Repetier
        "Error: Expected Line 1 got 2",
        // !! error type for good measure
        "!! expected line 1 got 2",
    ] {
        let (c, rec) = set_up(|_| {});
        let result = c._handle_errors(Some(line));
        assert_eq!(Some(line.to_string()), result);
        assert_resend(&c, &rec);
    }
}

#[test]
fn test_lineno_missing() {
    // Should simulate OK to force resend request
    for line in [
        // Marlin
        "Error: No Line Number with checksum, Last Line: 1",
    ] {
        let (c, rec) = set_up(|_| {});
        let result = c._handle_errors(Some(line));
        assert_eq!(Some(line.to_string()), result);
        assert_recoverable(&c, &rec);
    }
}

#[test]
fn test_checksum_mismatch() {
    // Should prepare receiving resend request
    for line in [
        // Marlin
        "Error: checksum mismatch",
        // Repetier
        "Error: Wrong checksum",
    ] {
        let (c, rec) = set_up(|_| {});
        let result = c._handle_errors(Some(line));
        assert_eq!(Some(line.to_string()), result);
        assert_resend(&c, &rec);
    }
}

#[test]
fn test_checksum_missing() {
    // Should prepare receiving resend request
    for line in [
        // Marlin
        "Error: No Checksum with line number, Last Line: 1",
        // Repetier
        "Error: Missing checksum",
    ] {
        let (c, rec) = set_up(|_| {});
        let result = c._handle_errors(Some(line));
        assert_eq!(Some(line.to_string()), result);
        assert_resend(&c, &rec);
    }
}

#[test]
fn test_sd_error() {
    // Should pass
    for line in [
        // Marlin
        "Error: volume.init failed",
        "Error: openRoot failed",
        "Error: workDir open failed",
        "Error: Cannot enter subdir: folder",
        // Repetier
        "Error: file.open failed",
        // Marlin & Repetier (halleluja!)
        "Error: error writing to file",
        "Error: open failed, File: foo.gco",
        // Legacy?
        "Error: Cannot open foo.gco",
    ] {
        let (c, rec) = set_up(|_| {});
        let result = c._handle_errors(Some(line));
        assert_eq!(Some(line.to_string()), result);
        assert_nop(&c, &rec);
    }
}

#[test]
fn test_unknown_command() {
    // Should pass
    for line in [
        // Marlin
        "Error: Unknown command: \"ABC\"",
        // Repetier
        "Error: Unknown command:ABC",
    ] {
        let (c, rec) = set_up(|_| {});
        let result = c._handle_errors(Some(line));
        assert_eq!(Some(line.to_string()), result);
        assert_nop(&c, &rec);
    }
}

#[test]
fn test_unknown_handled() {
    // Should pass
    for line in [
        "Error: This should get handled",
        "!! This should also get handled",
    ] {
        let (c, rec) = set_up(|c| {
            // def handler(comm, message, *args, **kwargs): return "handled" in message
            let handler: super::super::plugin::HookFn =
                Arc::new(|args| Value::Bool(args[0].as_str().unwrap().contains("handled")));
            c._error_message_hooks.insert("test", handler);
        });
        let result = c._handle_errors(Some(line));
        assert_eq!(Some(line.to_string()), result);
        assert_nop(&c, &rec);
    }
}

#[test]
fn test_other_error_disconnect() {
    // Should trigger escalation
    let (c, rec) = set_up(|c| {
        // `_trigger_emergency_stop` reads the printer profile (the Python test mocks the method)
        c._printer_profile = StaticProfile().get_current_or_default();
    });
    let serial = Scripted::new(vec![]);
    c._serial.set(Some(serial.clone()));
    let result = c._handle_errors(Some("Error: Printer on fire"));
    assert_eq!(Some("Error: Printer on fire".to_string()), result);

    // what should have happened
    // assert_m112_sent: `_trigger_emergency_stop(close=False)` sent M112 (without and with checksum)
    // and then switched the heaters off, without closing in `_trigger_emergency_stop` itself
    let written = String::from_utf8(serial.written.lock().unwrap().clone()).unwrap();
    assert!(written.starts_with("M112\nN1 M112*32\n"), "{written:?}");
    assert!(written.contains("M104 T0 S0*"), "{written:?}");
    assert!(written.contains("M140 S0*"), "{written:?}");
    assert_disconnected(&c, &rec);

    // what should not have happened
    assert_not_handle_ok(&c);
    assert_not_last_comm_error(&c);
    assert_not_print_cancelled(&rec);
    assert_not_cleared_to_send(&c);
}

#[test]
fn test_other_error_no_m112() {
    // Should trigger escalation
    let (c, rec) = set_up(|c| c._send_m112_on_error = Some(false));
    let serial = Scripted::new(vec![]);
    c._serial.set(Some(serial.clone()));

    let result = c._handle_errors(Some("Error: Printer on fire"));
    assert_eq!(Some("Error: Printer on fire".to_string()), result);

    // what should have happened
    assert_disconnected(&c, &rec);

    // what should not have happened
    assert_not_handle_ok(&c);
    assert_not_last_comm_error(&c);
    assert_not_print_cancelled(&rec);
    assert_not_cleared_to_send(&c);
    // assert_not_m112_sent: nothing was written to the serial object
    assert!(serial.written.lock().unwrap().is_empty());
}

#[test]
fn test_other_error_cancel() {
    // Should trigger print cancel
    let (c, rec) = set_up(|c| {
        c._error_handling = Some(json!("cancel")); // test_serial_comm.py:178
        c._printer_profile = StaticProfile().get_current_or_default();
    });
    let serial = Scripted::new(vec![]);
    c._serial.set(Some(serial.clone()));

    let result = c._handle_errors(Some("Error: Printer on fire"));
    assert_eq!(Some("Error: Printer on fire".to_string()), result);

    // what should have happened
    assert_print_cancelled(&rec);
    assert_cleared_to_send(&c);

    // what should not have happened
    assert_not_handle_ok(&c);
    assert_not_last_comm_error(&c);
    // assert_not_m112_sent: nothing was written to the serial object
    assert!(serial.written.lock().unwrap().is_empty());
    assert_not_disconnected(&c, &rec);
}

#[test]
fn test_other_error_ignored() {
    // Should only log
    let (c, rec) = set_up(|c| {
        c._error_handling = Some(json!("ignore")); // test_serial_comm.py:196
        c._printer_profile = StaticProfile().get_current_or_default();
    });
    let serial = Scripted::new(vec![]);
    c._serial.set(Some(serial.clone()));

    let result = c._handle_errors(Some("Error: Printer on fire"));
    assert_eq!(Some("Error: Printer on fire".to_string()), result);

    // what should have happened
    assert_cleared_to_send(&c);

    // what should not have happened
    assert_not_handle_ok(&c);
    assert_not_last_comm_error(&c);
    assert_not_print_cancelled(&rec);
    // assert_not_m112_sent: nothing was written to the serial object
    assert!(serial.written.lock().unwrap().is_empty());
    assert_not_disconnected(&c, &rec);
}

#[test]
fn test_not_an_error() {
    // Should pass
    let (c, rec) = set_up(|_| {});
    let result = c._handle_errors(Some("Not an error"));
    assert_eq!(Some("Not an error".to_string()), result);
    assert_nop(&c, &rec);
}

#[test]
fn test_already_error() {
    // Should pass
    let (c, rec) = set_up(|_| {});
    c._state.set(MachineCom::STATE_ERROR); // isError.return_value = True

    let result = c._handle_errors(Some("Error: Printer on fire"));
    assert_eq!(Some("Error: Printer on fire".to_string()), result);
    assert_nop(&c, &rec);
}

#[test]
fn test_line_none() {
    // Should pass
    let (c, _) = set_up(|_| {});
    assert_eq!(None, c._handle_errors(None));
}

// ---- ours -------------------------------------------------------------------------------

#[test]
fn ours_handle_errors_fatal_is_made_an_error_line() {
    // "fatal:" (Repetier): handled as "Error:fatal:..."; the line is returned changed
    let (c, rec) = set_up(|c| {
        c._error_handling = Some(json!("cancel"));
        c._send_m112_on_error = Some(false);
    });
    // "fatal:" is in `_fatal_errors`, so it disconnects although `errorHandling` is not "disconnect"
    let result = c._handle_errors(Some("fatal: out of cheese"));
    assert_eq!(Some("Error:fatal: out of cheese".to_string()), result);
    assert_eq!("fatal: out of cheese", c.get_error_string());
    assert_eq!(
        vec![MachineCom::STATE_ERROR, MachineCom::STATE_CLOSED_WITH_ERROR],
        *rec.states.lock().unwrap()
    );
    let errors = rec.errors.lock().unwrap();
    assert_eq!(
        (
            "fatal: out of cheese".to_string(),
            "firmware".to_string(),
            Some("disconnect".to_string())
        ),
        (
            errors[0].0.clone(),
            errors[0].1.clone(),
            errors[0].2.clone()
        )
    );
}

#[test]
fn ours_handle_errors_joins_split_min_max_and_kill_errors() {
    // regex_minMaxError: "Error:x\n" and the next line is the rest
    let (c, _) = set_up(|c| c._send_m112_on_error = Some(false));
    c._serial.set(Some(Scripted::new(vec![Ok(
        b": Extruder switched off. MAXTEMP triggered !\n",
    )])));
    let result = c._handle_errors(Some("Error:0\n"));
    assert_eq!(
        Some("Error:0: Extruder switched off. MAXTEMP triggered !\n".to_string()),
        result
    );
    assert_eq!(
        "0: Extruder switched off. MAXTEMP triggered !",
        c.get_error_string()
    );

    // regex_marlinKillError: the next line, without its "Error:", is appended after " - "
    let (c, rec) = set_up(|c| c._send_m112_on_error = Some(false));
    c._serial.set(Some(Scripted::new(vec![Ok(
        b"Error:Printer halted. kill() called!\n",
    )])));
    let result = c._handle_errors(Some(
        "Error:Heating failed, system stopped! Heater_ID: bed\n",
    ));
    assert_eq!(
        Some(
            "Error:Heating failed, system stopped! Heater_ID: bed - Printer halted. kill() called!"
                .to_string()
        ),
        result
    );
    let errors = rec.errors.lock().unwrap();
    assert_eq!(
        "Heating failed, system stopped! Heater_ID: bed - Printer halted. kill() called!",
        errors[0].0
    );
    assert_eq!(Some("firmware-heating-failed".to_string()), errors[0].3);
    assert!(errors[0].4.is_some());
}

#[test]
fn ours_payload_for_error() {
    let (c, _) = set_up(|_| {});
    c._log("one");
    c._log("two");
    c._errorValue.set("boom".to_string());
    let p = c._payload_for_error("connection", None, None);
    assert_eq!(
        ErrorPayload {
            error: "boom".to_string(),
            reason: "connection".to_string(),
            consequence: None,
            logs: None,
            faq: None
        },
        p
    );
    assert_eq!(
        serde_json::json!({"error": "boom", "reason": "connection", "connector": "serial"}),
        p.to_json()
    );
    assert_eq!(
        vec!["error", "reason", "connector"],
        p.to_json().as_object().unwrap().keys().collect::<Vec<_>>()
    );

    let p = c._payload_for_error("firmware", Some("cancel"), Some("MINTEMP triggered"));
    assert_eq!(Some("firmware-mintemp".to_string()), p.faq);
    assert_eq!(Some(vec!["one".to_string(), "two".to_string()]), p.logs);
    assert_eq!(Some("cancel".to_string()), p.consequence);
    assert_eq!(
        vec!["error", "reason", "connector", "consequence", "logs", "faq"],
        p.to_json().as_object().unwrap().keys().collect::<Vec<_>>()
    );

    for (error, faq) in [
        ("MAXTEMP triggered", Some("firmware-maxtemp")),
        (
            "Thermal Runaway, system stopped",
            Some("firmware-thermal-runaway"),
        ),
        ("Probing failed", Some("firmware-probing-failed")),
        ("BLTouch error", Some("firmware-probing-failed")),
        ("Printer on fire", None),
    ] {
        assert_eq!(
            faq.map(str::to_string),
            c._payload_for_error("firmware", None, Some(error)).faq,
            "{error}"
        );
    }
    // an empty consequence is no consequence
    assert_eq!(
        None,
        c._payload_for_error("firmware", Some(""), Some("x"))
            .consequence
    );
}

#[test]
fn ours_trigger_error_variants() {
    // "connection" and "autodetect" never send M112
    for reason in ["connection", "autodetect"] {
        let (c, rec) = new_comm(|c| c._send_m112_on_error = Some(true));
        c._trigger_error("no luck", reason, true);
        assert_eq!("no luck", c.get_error_string());
        assert_eq!(
            vec![MachineCom::STATE_ERROR, MachineCom::STATE_CLOSED_WITH_ERROR],
            *rec.states.lock().unwrap()
        );
        assert_eq!(
            Some("disconnect".to_string()),
            rec.errors.lock().unwrap()[0].2
        );
    }
    // close=False: no consequence, the connection stays
    let (c, rec) = new_comm(|c| c._send_m112_on_error = Some(true));
    c._trigger_error("minor", "firmware", false);
    assert_eq!(vec![MachineCom::STATE_ERROR], *rec.states.lock().unwrap());
    assert_eq!(None, rec.errors.lock().unwrap()[0].2);
    // 2.0.2: comm fires no Error event (serial_comm.py:4255 removed it); the printer layer does
    super::super::events::wait_idle(); // the events are delivered by the worker thread
    let events = EVENTS.plock();
    assert!(
        !events
            .iter()
            .any(|(e, p)| e == "Error" && p.as_ref().is_some_and(|p| p["error"] == "minor"))
    );
}

#[test]
fn ours_handle_ok() {
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._long_running_command.set(true);
    c._toolBeforeHeatup.set(Some(1));
    c._resendActive.set(true);
    c._heating.set(true);
    c._heatupWaitStartTime.set(Some(time_monotonic() - 5.0));
    let timer = Arc::new(Timer::new(100.0, || panic!("never"), true));
    c._resend_ok_timer.set(Some(timer.clone()));

    c._handle_ok();

    assert!(timer.finished.is_set()); // cancelled
    assert!(c._resend_ok_timer.get().is_none());
    assert!(c._ok_timeout.get().unwrap() > time_monotonic());
    assert!(c._clear_to_send.is_set());
    assert!(!c._long_running_command.get());
    assert_eq!(1, c._currentTool.get());
    assert_eq!(None, c._toolBeforeHeatup.get());
    assert!(!c._heating.get());
    assert!(c._heatupWaitTimeLost.get() >= 5.0);
    assert_eq!(None, c._heatupWaitStartTime.get());
    assert!(!c._resendActive.get());

    // not operational: returns after the heatup, `_resendActive` stays
    let (c, _) = new_comm(|_| {});
    c._resendActive.set(true);
    c._handle_ok();
    assert!(c._resendActive.get());
    assert!(c._clear_to_send.is_set());
}

#[test]
fn ours_finish_heatup() {
    let (c, _) = new_comm(|_| {});
    c._finish_heatup(); // not heating: nothing
    assert_eq!(0.0, c._heatupWaitTimeLost.get());
    c._heating.set(true);
    c._heatupWaitStartTime.set(Some(0.0)); // falsy start time: only the flag is cleared
    c._finish_heatup();
    assert!(!c._heating.get());
    assert_eq!(0.0, c._heatupWaitTimeLost.get());
    assert_eq!(Some(0.0), c._heatupWaitStartTime.get());
}

#[test]
fn ours_handle_timeout() {
    // not operational: nothing
    let (c, _) = new_comm(|_| {});
    c._handle_timeout();
    assert_eq!(0, c._consecutive_timeouts.get());

    // idle, nothing clear to send: tickle
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._clear_to_send.clear(true);
    c._handle_timeout();
    assert_eq!(1, c._consecutive_timeouts.get());
    assert!(c._clear_to_send.is_set());

    // heating: heatup is over
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._heating.set(true);
    c._handle_timeout();
    assert!(!c._heating.get());

    // a long running command: ignored (and 'long' counts)
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._long_running_command.set(true);
    c._handle_timeout();
    assert!(c._long_running_command.get());
    assert_eq!(1, c._consecutive_timeouts.get());

    // too many consecutive timeouts (idle maximum 2): give up
    let (c, rec) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._consecutive_timeouts.set(2);
    c._handle_timeout();
    assert_eq!(
        "Too many consecutive timeouts, printer still connected and alive?",
        c.get_error_string()
    );
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
    assert!(rec.logs.lock().unwrap().iter().any(|l| l.starts_with(
        "No response from printer after 3 consecutive communication timeouts, considering it dead. Configure long running commands"
    )));
    super::super::events::wait_idle(); // the events are delivered by the worker thread
    let events = EVENTS.plock();
    assert!(events.iter().any(|(e, p)| e == "Error"
        && p.as_ref().is_some_and(|p| p["reason"] == "timeout"
            && p["error"] == "Too many consecutive timeouts, printer still connected and alive?")));
}

#[test]
fn ours_perform_detection_step() {
    let none = "/dev/maker-connect-test-does-not-exist";
    // init with a port and a baud rate: one candidate; not in DETECT_SERIAL, so no step
    let (c, rec) = new_comm(|_| {});
    c._detection_retry.set(0);
    let mut port_c = MachineCom::new(
        Value::Null,
        Some(none.to_string()),
        Some(250000),
        Some(rec.clone()),
    );
    let c2 = Arc::get_mut(&mut port_c).unwrap();
    c2._detection_retry.set(0);
    port_c._perform_detection_step(true);
    assert_eq!(
        vec![(none.to_string(), 250000)],
        port_c._detection_candidates.get()
    );
    assert_eq!(MachineCom::DETECTION_RETRIES, port_c._detection_retry.get());
    assert!(rec.logs.lock().unwrap().contains(&format!(
        "Performing autodetection with 1 port/baudrate candidates: {none}@250000"
    )));

    // a step with a candidate that cannot be opened is skipped, and with no candidate left it is an error
    let (c, rec) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_DETECT_SERIAL);
    c._detection_retry.set(MachineCom::DETECTION_RETRIES);
    c._detection_candidates
        .set(vec![(none.to_string(), 115200)]);
    c._perform_detection_step(false);
    let logs = rec.logs.lock().unwrap();
    assert!(logs.contains(&format!("Trying port {none}, baudrate 115200")));
    assert!(logs.contains(&format!(
        "Could not open port {none}, baudrate 115200, skipping"
    )));
    assert_eq!(
        "No more candidates to test, and no working port/baudrate combination detected.",
        c.get_error_string()
    );
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
    assert_eq!(
        Some("disconnect".to_string()),
        rec.errors.lock().unwrap()[0].2
    );
    assert_eq!("autodetect", rec.errors.lock().unwrap()[0].1);

    // not in DETECT_SERIAL: the loop returns at once
    let (c, rec) = new_comm(|_| {});
    c._detection_candidates
        .set(vec![(none.to_string(), 115200)]);
    c._perform_detection_step(false);
    assert_eq!(1, c._detection_candidates.get().len());
    assert!(rec.states.lock().unwrap().is_empty());

    // a detection retry with no serial object ends the retries (then the candidates are tried)
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_DETECT_SERIAL);
    c._detection_retry.set(0);
    c._detection_candidates.set(vec![]);
    c._perform_detection_step(false);
    assert_eq!(MachineCom::DETECTION_RETRIES, c._detection_retry.get());
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
}

#[test]
fn ours_continue_sending_and_the_queues() {
    let (c, _) = new_comm(|_| {});
    // nothing to send, not printing: `Some(false)`
    assert_eq!(Some(false), c._continue_sending());
    assert!(!c._send_from_command_queue());
    assert!(!c._send_from_job_queue());
    // not active: the loop is not entered
    c._monitoring_active.set(false);
    assert_eq!(None, c._continue_sending());
    // streaming: the command queue is irrelevant
    let (c, _) = new_comm(|_| {});
    let file = StreamingGcodeFileInformation::new(
        &temp_gcode(b"G1 X1\n"),
        "local.gcode",
        "/remote.gco",
        None,
    )
    .unwrap();
    c._currentFile.set(Some(Arc::new(file)));
    c._command_queue
        .put(
            (
                QueuedCommand::Command("G28".to_string()),
                None,
                None,
                BTreeSet::new(),
            ),
            None,
            true,
            None,
        )
        .unwrap_or_else(|_| panic!("put"));
    assert!(!c._send_from_command_queue());
    assert_eq!(1, c._command_queue.qsize());
    // a job on hold sends nothing
    let (c, _) = new_comm(|_| {});
    c.set_job_on_hold(true, true);
    assert_eq!(Some(false), c._continue_sending());
}

fn temp_gcode(content: &[u8]) -> String {
    use std::sync::atomic::AtomicUsize;
    static N: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "maker-connect-comm-h-test-{}-{}.gcode",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_string()
}

fn queued(c: &MachineCom) -> Vec<(String, Option<String>, BTreeSet<String>)> {
    let mut out = Vec::new();
    while let Ok((cmd, cmd_type, _, tags)) = c._command_queue.get(false, None) {
        let QueuedCommand::Command(cmd) = cmd else {
            panic!("a marker")
        };
        out.push((cmd, cmd_type, tags));
        c._command_queue.task_done().unwrap();
    }
    out
}

fn tagset(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn ours_polls() {
    // printing: the commands land in the command queue
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_PRINTING);
    c._poll_temperature();
    assert_eq!(
        vec![(
            "M105".to_string(),
            Some("temperature_poll".to_string()),
            tagset(&["trigger:comm.poll_temperature"])
        )],
        queued(&c)
    );
    // each condition of the poll stops it
    for stop in [
        Box::new(|c: &MachineCom| c._temperature_autoreporting.set(true))
            as Box<dyn Fn(&MachineCom)>,
        Box::new(|c| c._connection_closing.set(true)),
        Box::new(|c| c._long_running_command.set(true)),
        Box::new(|c| c._heating.set(true)),
        Box::new(|c| c._dwelling_until.set(Some(time_monotonic() + 100.0))),
        Box::new(|c| c._manualStreaming.set(true)),
        Box::new(|c| c._state.set(MachineCom::STATE_NONE)),
    ] {
        let (c, _) = new_comm(|_| {});
        c._state.set(MachineCom::STATE_PRINTING);
        stop(&c);
        c._poll_temperature();
        assert!(queued(&c).is_empty());
    }

    // sd status: needs an SD file selected (or sd printing)
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_PRINTING);
    c._poll_sd_status();
    assert!(queued(&c).is_empty());
    c._currentFile
        .set(Some(Arc::new(PrintingSdFileInformation::new(
            "x.gco",
            Some(84),
            None,
        ))));
    // (with an SD file selected the poll would be sent with `_sendCommand`, serial_comm.py:4621: not
    // reachable yet; operational and idle, `isSdPrinting` is false)
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._disable_sd_printing_detection.set(Some(true));
    c._poll_sd_status();
    assert!(queued(&c).is_empty());
    c._sdstatus_autoreporting.set(true);
    c._disable_sd_printing_detection.set(None);
    c._poll_sd_status();
    assert!(queued(&c).is_empty());
}

#[test]
fn ours_set_autoreport_intervals() {
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_PRINTING);
    c._set_autoreport_temperature_interval(None);
    c._set_autoreport_temperature_interval(Some(7));
    c._set_autoreport_sdstatus_interval(None);
    c._set_autoreport_sdstatus_interval(Some(0));
    c._set_autoreport_pos_interval(None, false, Some(tagset(&["a"])));
    c._set_autoreport_pos_interval(Some(0), true, None);
    c._set_busy_protocol_interval(None, None);
    c._set_busy_protocol_interval(Some(4), None);
    // temperatureAutoreport 2, sdStatusAutoreport 1, posAutoreport 5, communicationBusy 3 - 1
    let got = queued(&c);
    let texts: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    // `part_of_job=True` goes to the job queue
    assert_eq!(
        vec![
            "M155 S2", "M155 S7", "M27 S1", "M27 S0", "M154 S5", "M113 S2", "M113 S4"
        ],
        texts
    );
    assert_eq!(
        tagset(&["a", "trigger:comm.set_autoreport_pos_interval"]),
        got[4].2
    );
    let (line, _, _, tags) = c._job_queue.get_nowait().unwrap();
    assert!(matches!(line, QueuedCommand::Command(l) if l == "M154 S0"));
    assert_eq!(
        tagset(&["source:job", "trigger:comm.set_autoreport_pos_interval"]),
        tags
    );

    // an interval that is no int falls back to the default
    let (c, _) = new_comm(|_| {});
    c._state.set(MachineCom::STATE_PRINTING);
    c._timeout_intervals.with_mut(|d| {
        d.insert("temperatureAutoreport", f64::NAN);
        d.insert("sdStatusAutoreport", f64::INFINITY);
        d.insert("posAutoreport", 9.9);
        d.insert("communicationBusy", f64::NAN);
    });
    c._set_autoreport_temperature_interval(None);
    c._set_autoreport_sdstatus_interval(None);
    c._set_autoreport_pos_interval(None, false, None);
    c._set_busy_protocol_interval(None, None);
    let texts: Vec<String> = queued(&c).into_iter().map(|g| g.0).collect();
    assert_eq!(vec!["M155 S2", "M27 S1", "M154 S9", "M113 S2"], texts);
}

#[test]
fn ours_intervals() {
    let (c, _) = new_comm(|_| {});
    // sd status
    assert_eq!(1.0, c._get_sd_status_timer_interval());
    c._timeout_intervals
        .with_mut(|d| d.insert("sdStatus", -3.0));
    assert_eq!(1.0, c._get_sd_status_timer_interval());
    c._timeout_intervals.with_mut(|d| d.insert("sdStatus", 2.5));
    assert_eq!(2.5, c._get_sd_status_timer_interval());

    // temperature: temperature 5 (default settings), temperatureTargetSet 2
    let (c, _) = new_comm(|_| {});
    assert_eq!(5.0, c._get_temperature_timer_interval());
    c.last_temperature
        .with_mut(|t| t.set_tool(0, Some(20.0), Some(0.0)));
    assert_eq!(5.0, c._get_temperature_timer_interval());
    c.last_temperature
        .with_mut(|t| t.set_tool(0, Some(20.0), Some(200.0)));
    assert_eq!(2.0, c._get_temperature_timer_interval());
    c.last_temperature
        .with_mut(|t| t.set_tool(0, Some(20.0), Some(0.0)));
    c.last_temperature
        .with_mut(|t| t.set_bed(Some(20.0), Some(60.0)));
    assert_eq!(2.0, c._get_temperature_timer_interval());
    // busy: always `temperature`
    c._state.set(MachineCom::STATE_PRINTING);
    assert_eq!(5.0, c._get_temperature_timer_interval());
    // an interval <= 0 is 1.0
    c._timeout_intervals
        .with_mut(|d| d.insert("temperature", 0.0));
    assert_eq!(1.0, c._get_temperature_timer_interval());

    // communication timeout: max(communication 30, temperature + 1)
    let (c, _) = new_comm(|_| {});
    assert_eq!(30.0, c._get_communication_timeout_interval());
    c._timeout_intervals
        .with_mut(|d| d.insert("temperature", 40.0));
    assert_eq!(41.0, c._get_communication_timeout_interval());
    c._temperature_autoreporting.set(true); // temperatureAutoreport 2: 3
    assert_eq!(30.0, c._get_communication_timeout_interval());
    c._busy_protocol_support.set(true); // communicationBusy 3.0 (default settings)
    assert_eq!(3.0, c._get_communication_timeout_interval());
    c._state.set(MachineCom::STATE_DETECT_SERIAL);
    c._detection_retry.set(0);
    assert_eq!(10.0, c._get_communication_timeout_interval());
    c._detection_retry.set(1);
    assert_eq!(2.0, c._get_communication_timeout_interval());

    let before = time_monotonic();
    let t = c._get_new_communication_timeout();
    assert!(t >= before + 2.0 && t < before + 3.0);
}

#[test]
fn ours_get_next_from_job_and_send_from_job() {
    // no file
    let (c, _) = new_comm(|_| {});
    let (line, pos, lineno) = c._get_next_from_job();
    assert!(line.is_none() && pos.is_none() && lineno.is_none());

    // a file: the line, its position and line number; then the end: M400, the job is done,
    // the marker finishes the print
    let (c, rec) = new_comm(|_| {});
    c._currentFile.set(Some(Arc::new(
        PrintingGcodeFileInformation::new(&temp_gcode(b"G1 X1\n"), None, None, None).unwrap(),
    )));
    c._currentFile.get().unwrap().start().unwrap();
    c._state.set(MachineCom::STATE_PRINTING);
    let (line, pos, lineno) = c._get_next_from_job();
    assert!(matches!(line, Some(QueuedCommand::Command(l)) if l == "G1 X1"));
    assert_eq!((Some(6), Some(1)), (pos, lineno));
    let (line, pos, lineno) = c._get_next_from_job();
    assert!(matches!(line, Some(QueuedCommand::Marker(_))));
    assert_eq!((None, None), (pos, lineno));
    assert_eq!(MachineCom::STATE_FINISHING, c.get_state());
    assert_eq!(1, *rec.job_done.lock().unwrap());
    let (m400, _, _, tags) = c._job_queue.get_nowait().unwrap();
    assert!(matches!(m400, QueuedCommand::Command(l) if l == "M400"));
    assert_eq!(tagset(&["source:job"]), tags);
    // the marker's callback: finalize
    let QueuedCommand::Marker(marker) = line.unwrap() else {
        unreachable!()
    };
    marker.run();
    assert_eq!(MachineCom::STATE_OPERATIONAL, c.get_state());

    // `_send_from_job`: not printing, on hold
    let (c, _) = new_comm(|_| {});
    assert!(!c._send_from_job());
    c._state.set(MachineCom::STATE_PRINTING);
    c.set_job_on_hold(true, true);
    assert!(!c._send_from_job());
    // at the end of the file: the marker is queued for the job and the loop returns false
    let (c, rec) = new_comm(|_| {});
    c._currentFile.set(Some(Arc::new(
        PrintingGcodeFileInformation::new(&temp_gcode(b""), None, None, None).unwrap(),
    )));
    c._currentFile.get().unwrap().start().unwrap();
    c._state.set(MachineCom::STATE_PRINTING);
    assert!(!c._send_from_job());
    assert_eq!(1, *rec.progress.lock().unwrap());
    let (a, _, _, _) = c._job_queue.get_nowait().unwrap();
    assert!(matches!(a, QueuedCommand::Command(l) if l == "M400"));
    let (b, _, _, _) = c._job_queue.get_nowait().unwrap();
    assert!(matches!(b, QueuedCommand::Marker(_)));
}

#[test]
fn ours_open_serial_of_a_missing_port() {
    let (c, rec) = new_comm(|_| {});
    let none = "/dev/maker-connect-test-does-not-exist";
    assert!(!c._open_serial(none, 115200, true));
    assert!(c._serial.get().is_none());
    assert!(
        rec.logs
            .lock()
            .unwrap()
            .contains(&format!("Connecting to port {none}, baudrate 115200"))
    );
    // no error was triggered: the default factory returned None
    assert!(rec.errors.lock().unwrap().is_empty());
    assert_eq!(MachineCom::STATE_NONE, c.get_state());
}

#[test]
fn ours_readline() {
    let (c, rec) = new_comm(|_| {});
    // no serial object
    assert_eq!(None, c._readline());

    // a line, a timeout, latin1 after invalid utf-8, a null byte
    c._serial.set(Some(Scripted::new(vec![
        Ok(b"ok T:20.0\n"),
        Ok(b""),
        Ok(b"caf\xe9\n"),
        Ok(b"a\x00b\n"),
    ])));
    assert_eq!(Some("ok T:20.0\n".to_string()), c._readline());
    assert_eq!(Some("".to_string()), c._readline());
    assert_eq!(Some("caf\u{e9}\n".to_string()), c._readline());
    assert_eq!(Some("a\0b\n".to_string()), c._readline());
    let logs = rec.logs.lock().unwrap();
    assert!(logs.contains(&"<<< ok T:20.0".to_string()));
    assert!(logs.contains(&"<<< caf\u{e9}".to_string()));
    assert!(logs.iter().any(|l| l == "WARNThe received line contains at least one null byte character at position 1, this hints at some data corruption going on"));
    drop(logs);

    // an exception: logged, the error value is `type: message`, the connection is closed
    let (c, rec) = new_comm(|_| {});
    c._serial.set(Some(Scripted::new(vec![Err(
        SerialError::serial_exception("device reports readiness"),
    )])));
    assert_eq!(None, c._readline());
    assert_eq!(
        "SerialException: device reports readiness",
        c.get_error_string()
    );
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
    let logs = rec.logs.lock().unwrap();
    assert!(logs.iter().any(|l| l.starts_with(
        "Unexpected error while reading serial port, please consult octoprint.log for details: SerialException: 'device reports readiness' @ comm.rs:_readline:"
    )));
    assert!(
        logs.contains(
            &"Please see https://faq.octoprint.org/serialerror for possible reasons of this."
                .to_string()
        )
    );
    drop(logs);

    // an exception that is no SerialException: no hint; while closing: nothing at all
    let (c, rec) = new_comm(|_| {});
    c._serial.set(Some(Scripted::new(vec![
        Err(SerialError::other("OSError", "x")),
        Err(SerialError::other("OSError", "y")),
    ])));
    assert_eq!(None, c._readline());
    assert!(
        !rec.logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.starts_with("Please see"))
    );
    let (c, rec) = new_comm(|_| {});
    c._connection_closing.set(true);
    c._serial
        .set(Some(Scripted::new(vec![Err(SerialError::other(
            "OSError", "y",
        ))])));
    assert_eq!(None, c._readline());
    assert!(rec.logs.lock().unwrap().is_empty());
    assert_eq!("", c.get_error_string());
}

fn resend_comm(configure: impl FnOnce(&mut MachineCom)) -> (Arc<MachineCom>, Arc<Rec>) {
    let (c, rec) = new_comm(|c| {
        c._send_m112_on_error = Some(false);
        // the timer of `detect` would run `_resendSimulateOk` after its interval
        c._trigger_ok_after_resend = Some(Value::Null);
        configure(c);
    });
    (c, rec)
}

#[test]
fn ours_handle_resend_request() {
    // not a resend line
    let (c, _) = resend_comm(|_| {});
    assert!(!c._handle_resend_request("ok"));
    assert_eq!(1, c.received_resends());

    // line 1 while at line 1 (a left over of a reset), and a line we have not sent yet
    let (c, _) = resend_comm(|_| {});
    c._current_line.set(1);
    assert!(!c._handle_resend_request("Resend: 1"));
    let (c, _) = resend_comm(|_| {});
    c._current_line.set(5);
    assert!(!c._handle_resend_request("Resend: 5"));
    assert!(!c._resendActive.get());

    // a regular request
    let (c, _) = resend_comm(|_| {});
    c._current_line.set(10);
    for i in 5..10 {
        c._add_to_last_lines(format!("N{i} G1*1").into_bytes());
    }
    c._lastCommError.set(Some("checksum".to_string()));
    assert!(c._handle_resend_request("Resend: 8"));
    assert!(c._resendActive.get());
    assert_eq!(Some(2), c._resendDelta.get());
    assert_eq!(Some(8), c._lastResendNumber.get());
    assert_eq!(0, c._currentResendCount.get());
    assert_eq!(None, c._lastCommError.get());
    assert!(c._send_queue.resend_active());
    assert_eq!(Some(8), c._currentConsecutiveResendNumber.get());
    assert_eq!(1, c._log_resends_rate_count.get());
    assert!(c._log_resends_rate_start.get().is_some());

    // the same line again after a "line number" error, while the first request is handled:
    // ignored but true
    c._lastCommError
        .set(Some("Line Number is not Last Line Number+1".to_string()));
    assert!(c._handle_resend_request("Resend: 8"));
    assert_eq!(1, c._currentResendCount.get());

    // the printer keeps asking for the same line
    let (c, rec) = resend_comm(|_| {});
    c._current_line.set(10);
    for i in 5..10 {
        c._add_to_last_lines(format!("N{i} G1*1").into_bytes());
    }
    c._currentConsecutiveResendNumber.set(Some(8));
    c._currentConsecutiveResendCount.set(9);
    c._handle_resend_request("Resend: 8");
    assert_eq!(
        "Printer keeps requesting line 8 again and again, communication stuck",
        c.get_error_string()
    );
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
    assert_eq!("resend_loop", rec.errors.lock().unwrap()[0].1);

    // no history: not printing, the delta is reset; printing, it is an error
    let (c, _) = resend_comm(|_| {});
    c._current_line.set(10);
    assert!(c._handle_resend_request("Resend: 8"));
    assert_eq!(None, c._resendDelta.get());
    let (c, rec) = resend_comm(|_| {});
    c._current_line.set(10);
    c._state.set(MachineCom::STATE_PRINTING);
    c._handle_resend_request("Resend: 8");
    assert_eq!(
        "Should resend line 8 but no sufficient history is available, can't resend",
        c.get_error_string()
    );
    assert_eq!("resend", rec.errors.lock().unwrap()[0].1);
}

#[test]
fn ours_handle_resend_request_timer_and_ok() {
    // supportResendsWithoutOk "always": an ok at once
    let (c, _) =
        resend_comm(|c| c._trigger_ok_after_resend = Some(Value::String("always".to_string())));
    assert!(!c._handle_resend_request("ok"));
    assert!(c._ok_timeout.get().is_some());

    // "detect": a timer that simulates the ok; cancelled here so that it never runs
    let (c, _) =
        resend_comm(|c| c._trigger_ok_after_resend = Some(Value::String("detect".to_string())));
    assert!(!c._handle_resend_request("ok"));
    let timer = c._resend_ok_timer.get().expect("the timer");
    timer.cancel();
    timer.join(None).unwrap();
    assert!(c._ok_timeout.get().is_none());

    // `_resendSimulateOk` clears the timer and handles the ok
    c._resend_simulate_ok();
    assert!(c._resend_ok_timer.get().is_none());
    assert!(c._ok_timeout.get().is_some());
}

#[test]
fn ours_resend_next_command_and_possibility() {
    // no resend delta: nothing to do
    let (c, _) = resend_comm(|_| {});
    c._lastCommError.set(Some("x".to_string()));
    assert!(!c._resend_next_command(false));
    assert_eq!(None, c._lastCommError.get());

    // a delta that the history cannot satisfy: not possible, the delta is reset
    c._resendDelta.set(Some(3));
    assert!(!c._resend_next_command(false));
    assert_eq!(None, c._resendDelta.get());

    // `_resend_check_possibility`
    let (c, rec) = resend_comm(|_| {});
    c._add_to_last_lines(b"N1 G1*1".to_vec());
    c._resendDelta.set(Some(1));
    assert!(c._resend_check_possibility(1));
    c._resendDelta.set(Some(2));
    assert!(!c._resend_check_possibility(1));
    assert!(rec.logs.lock().unwrap().contains(
        &"Should resend line 1 but no sufficient history is available, can't resend".to_string()
    ));
    assert_eq!(None, c._resendDelta.get());
    c._resendDelta.set(Some(-1));
    assert!(!c._resend_check_possibility(1));
}

#[test]
fn ours_on_resend_failure_a_timeout_during_active_resend_needs_the_stub() {
    // `_resend_same_command` runs `_resend_next_command(again=True)`, which ends in
    // `_enqueue_for_sending` (serial_comm.py:4714): not reachable yet; what comes before it is tested here
    let (c, _) = resend_comm(|_| {});
    // again with no history: delta 0 -> 1, check fails (empty history), delta reset
    assert!(!c._resend_same_command());
    assert_eq!(None, c._resendDelta.get());
}

#[test]
fn ours_process_registered_message() {
    install_sink();
    let controls = vec![
        FeedbackControl {
            key: Some("k1".to_string()),
            regex: Some(PyText::Str("Temp: (\\d+)/(?P<target>\\d+)".to_string())),
            template: Some(PyText::Str("now {0} of {1}".to_string())),
            template_key: Some("t1".to_string()),
            children: None,
        },
        FeedbackControl {
            key: Some("k1".to_string()),
            regex: Some(PyText::Str("Temp: (\\d+)/(?P<target>\\d+)".to_string())),
            template: Some(PyText::Str("goal {target}".to_string())),
            template_key: Some("t2".to_string()),
            children: None,
        },
        FeedbackControl {
            key: Some("k1".to_string()),
            regex: Some(PyText::Str("Temp: (\\d+)/(?P<target>\\d+)".to_string())),
            template: Some(PyText::Str("{9}".to_string())),
            template_key: Some("t3".to_string()),
            children: None,
        },
    ];
    let (feedback_controls, matcher) = convert_feedback_controls(&controls).unwrap();
    let matcher = matcher.unwrap();
    let (c, _) = new_comm(|_| {});
    let mut errors: Vec<String> = Vec::new();

    c._process_registered_message("no match here", &matcher, &feedback_controls, &mut errors);
    c._process_registered_message("Temp: 21/200", &matcher, &feedback_controls, &mut errors);
    assert!(errors.is_empty());
    super::super::events::wait_idle(); // the events are delivered by the worker thread
    let events = EVENTS.plock();
    let ev = events
        .iter()
        .rev()
        .find(|(e, p)| {
            e == "RegisteredMessageReceived" && p.as_ref().is_some_and(|p| p["key"] == "k1")
        })
        .expect("the event");
    let p = ev.1.as_ref().unwrap();
    assert_eq!("Temp: 21/200", p["matched"]);
    // `{0} {1}` positional, `{target}` is a KeyError and retried with the names, `{9}` is an
    // IndexError: no output for that key
    assert_eq!(
        serde_json::json!({"t1": "now 21 of 200", "t2": "goal 200"}),
        p["outputs"]
    );
    assert_eq!(
        vec!["t1", "t2"],
        p["outputs"].as_object().unwrap().keys().collect::<Vec<_>>()
    );
    drop(events);

    // a key that is in feedback_errors is skipped
    // (EVENTS is shared with the tests running in parallel: count only the events of this test's key)
    let count_k1 = || {
        super::super::events::wait_idle(); // the events are delivered by the worker thread
        EVENTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(e, p)| {
                e == "RegisteredMessageReceived" && p.as_ref().is_some_and(|p| p["key"] == "k1")
            })
            .count()
    };
    let before = count_k1();
    let mut errors = vec!["k1".to_string()];
    c._process_registered_message("Temp: 21/200", &matcher, &feedback_controls, &mut errors);
    assert_eq!(before, count_k1());
}

#[test]
fn ours_serial_list_and_baudrate_list() {
    let dir =
        std::env::temp_dir().join(format!("maker-connect-serial-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in [
        "ttyUSB0",
        "ttyACM1",
        "cu.usbserial-1",
        "tty.usbmodem2",
        "ttyS0",
        "rfcomm0",
        "null",
        "tty",
        "zero",
    ] {
        std::fs::write(dir.join(f), b"").unwrap();
    }
    let d = dir.to_str().unwrap();
    // the "/dev" scan itself, on every platform; `serial_list_in` takes it only off Windows
    let mut got = scan_dev(d);
    got.sort();
    let mut expected: Vec<String> = [
        "ttyUSB0",
        "ttyACM1",
        "cu.usbserial-1",
        "tty.usbmodem2",
        "ttyS0",
        "rfcomm0",
    ]
    .iter()
    .map(|f| dir.join(f).to_string_lossy().into_owned())
    .collect();
    expected.sort();
    assert_eq!(expected, got);
    #[cfg(not(windows))]
    {
        let mut listed = serial_list_in(d);
        listed.sort();
        assert_eq!(expected, listed);
    }
    assert!(serial_list_in("/maker-connect-test-does-not-exist").is_empty());
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(
        vec![115200, 250000, 230400, 57600, 38400, 19200, 9600],
        baudrate_list(None)
    );
    assert_eq!(
        vec![115200, 250000],
        baudrate_list(Some(vec![115200, 250000]))
    );
}

/// serial_comm.py:198-218 run by CPython itself (`winreg`, the code of `serialList`'s `nt` branch) and
/// ours on the same machine's registry: the same port names in the same order.
#[cfg(windows)]
#[test]
fn winreg_serialcomm_is_pythons() {
    let script = "import winreg\ncandidates = []\ntry:\n    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, 'HARDWARE\\\\DEVICEMAP\\\\SERIALCOMM') as key:\n        i = 0\n        try:\n            while True:\n                candidates += [winreg.EnumValue(key, i)[1]]\n                i += 1\n        except OSError:\n            pass\nexcept FileNotFoundError:\n    pass\nexcept Exception:\n    pass\nprint('\\n'.join(candidates))\n";
    let out = std::process::Command::new("python")
        .args(["-I", "-c", script])
        .output()
        .expect("python (CPython with winreg) on the Windows test machine");
    assert!(out.status.success(), "{out:?}");
    let python: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(python, winreg_serialcomm());
}

#[test]
fn ours_get_exception_string_of() {
    let info = ExceptionInfo {
        type_name: "ValueError",
        message: "bad {file}",
        file: "comm.rs",
        function: "f",
        line: 12,
    };
    assert_eq!(
        "ValueError: 'bad {file}' @ comm.rs:f:12",
        get_exception_string_of(&info, EXCEPTION_STRING_FMT)
    );
    assert_eq!(
        "ValueError: bad {file}",
        get_exception_string_of(&info, "{type}: {message}")
    );
    assert_eq!(
        "Exception: 'plain' @ comm.rs:g:1",
        exception_string_of_panic("plain", EXCEPTION_STRING_FMT, "g", 1)
    );
    assert_eq!(
        "TypeError: 'x: y' @ comm.rs:g:1",
        exception_string_of_panic("TypeError: x: y", EXCEPTION_STRING_FMT, "g", 1)
    );
}

#[test]
fn ours_decode_serial_bytes() {
    let enc = |s: &str| Some(Value::String(s.to_string()));
    assert_eq!("N3 G1*1", decode_serial_bytes(b"N3 G1*1", &enc("ascii")));
    assert_eq!("\u{e9}", decode_serial_bytes(b"\xe9", &enc("latin-1")));
    assert_eq!(
        "\u{e9}",
        decode_serial_bytes("\u{e9}".as_bytes(), &enc("UTF-8"))
    );
    assert!(
        std::panic::catch_unwind(|| decode_serial_bytes(
            b"\xe9",
            &Some(Value::String("ascii".to_string()))
        ))
        .is_err()
    );
}

// ---- the three fixes of Section G, decided -------------------------------------------------

#[test]
fn ours_non_list_controls_and_triggers_panic() {
    // falsy values: `convert_feedback_controls` / `convert_pause_triggers` return early
    for v in [
        None,
        Some(Value::Null),
        Some(serde_json::json!([])),
        Some(serde_json::json!({})),
        Some(serde_json::json!(0)),
        Some(serde_json::json!("")),
    ] {
        assert!(feedback_controls_from_value(&v).is_empty());
        assert!(pause_triggers_from_value(&v).is_empty());
    }
    // anything else that is no list is a panic, not an empty list
    for v in [
        serde_json::json!({"a": 1}),
        serde_json::json!("text"),
        serde_json::json!(3),
        serde_json::json!(true),
    ] {
        assert!(
            std::panic::catch_unwind(|| feedback_controls_from_value(&Some(v.clone()))).is_err(),
            "{v}"
        );
        assert!(
            std::panic::catch_unwind(|| pause_triggers_from_value(&Some(v.clone()))).is_err(),
            "{v}"
        );
    }
}

#[test]
fn ours_parse_firmware_line_keeps_the_order_of_the_line() {
    let d = parse_firmware_line("NAME: Malyan VER: 2.9 MODEL: M200 HW: HA02");
    assert_eq!(
        vec!["NAME", "VER", "MODEL", "HW"],
        d.keys().map(String::as_str).collect::<Vec<_>>()
    );
    let d = parse_firmware_line("ZZZ:1 AAA:2 FIRMWARE_NAME:Marlin MMM:3");
    assert_eq!(
        vec!["ZZZ", "AAA", "FIRMWARE_NAME", "MMM"],
        d.keys().map(String::as_str).collect::<Vec<_>>()
    );
    // a repeated key keeps its first place and takes the last value
    let d = parse_firmware_line("B:1 A:2 B:3");
    assert_eq!(
        vec!["B", "A"],
        d.keys().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(Some(&"3".to_string()), d.get("B"));
    // the FIRMWARE_DATA payload follows it
    assert_eq!(
        vec!["B", "A"],
        py_dict_to_json(&d)
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>()
    );
}

#[test]
fn ours_py_try_returns_the_panic_text() {
    assert_eq!(
        Err("TypeError: boom".to_string()),
        py_try(|| -> i32 { panic!("TypeError: boom") })
    );
    assert_eq!(
        Err("with 7".to_string()),
        py_try(|| -> i32 { panic!("with {}", 7) })
    );
    assert_eq!(
        Err(String::new()),
        py_try(|| -> i32 { std::panic::panic_any(5i32) })
    );
}
