//! Tests of `comm.rs`, the port of OctoPrint 1.11.8 `src/octoprint/util/comm.py` (parts at 2.0.2 `plugins/serial_connector/serial_comm.py`, as each names).
//! OURS. No test of `reference/OctoPrint-1.11.8/tests/util/test_comm.py` covers this section:
//! `TestCommErrorHandling` (:12-224) tests `_handle_errors` / `_trigger_error` on a
//! `mock.create_autospec(MachineCom)` (not the class state, and not in section E), and the
//! rest of that file tests `m20_timestamp_to_unix_timestamp`. So every test here is ours.
//! None of them calls `start()` (it would run the stubbed threads).
use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Rec {
    logs: Mutex<Vec<String>>,
    states: Mutex<Vec<i64>>,
    sd_files: Mutex<usize>,
    positions: Mutex<Vec<(String, String, Option<i64>)>>,
}

impl MachineComPrintCallback for Rec {
    fn on_comm_log(&self, message: &str) {
        self.logs.lock().unwrap().push(message.to_string());
    }
    fn on_comm_state_change(&self, state: i64) {
        self.states.lock().unwrap().push(state);
    }
    fn on_comm_sd_files(&self, _files: &[Value]) {
        *self.sd_files.lock().unwrap() += 1;
    }
    fn on_comm_record_fileposition(&self, origin: &str, name: &str, pos: Option<i64>) {
        self.positions
            .lock()
            .unwrap()
            .push((origin.to_string(), name.to_string(), pos));
    }
}

/// A file in the temp dir with `content` (a unique name per call)
fn temp_file(content: &[u8]) -> String {
    use std::sync::atomic::AtomicUsize;
    static N: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "maker-connect-comm-test-{}-{}.gcode",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_string()
}

fn sd_file() -> Arc<PrintingSdFileInformation> {
    let f = PrintingSdFileInformation::new("x.gco", Some(84), None);
    f.set_pos(42);
    Arc::new(f)
}

fn gcode_file() -> Arc<PrintingGcodeFileInformation> {
    Arc::new(PrintingGcodeFileInformation::new(&temp_file(b"G1 X1\n"), None, None, None).unwrap())
}

fn streaming_file() -> Arc<StreamingGcodeFileInformation> {
    Arc::new(
        StreamingGcodeFileInformation::new(
            &temp_file(b"G1 X1\n"),
            "local.gcode",
            "/remote.gco",
            None,
        )
        .unwrap(),
    )
}

struct FakeSerial {
    fail_close: bool,
    closed: Mutex<bool>,
}

impl SerialTransport for FakeSerial {
    fn port(&self) -> Option<Option<String>> {
        Some(Some("/dev/ttyFAKE".to_string()))
    }
    fn close(&self) -> Result<(), String> {
        *self.closed.lock().unwrap() = true;
        if self.fail_close {
            Err("boom".to_string())
        } else {
            Ok(())
        }
    }
    fn str(&self) -> String {
        "FakeSerial".to_string()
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
        Ok(Some(data.len() as i64))
    }
}

fn comm() -> (Arc<MachineCom>, Arc<Rec>) {
    let rec = Arc::new(Rec::default());
    let c = MachineCom::new(Value::Null, None, None, Some(rec.clone()));
    (c, rec)
}

#[test]
fn machinecom_is_shared_between_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<MachineCom>();
}

/// Every `STATE_*`/`CAPABILITY_*` constant and every attribute assigned in `__init__`
/// (`machinecom_attrs.txt`, written by `scripts/octoprint-machinecom-attrs.py` from 2.0.2 serial_comm.py)
/// exists in this file. Mapping rule: the Rust name is the Python name, exactly
/// (`const NAME` for a constant, a `pub NAME:` field of `struct MachineCom` for an
/// attribute); `reassigned` attributes must be `Attr<..>` fields. Not ported (logging,
/// difference 1): `_logger`, `_serialLogger`, `_phaseLogger`.
#[test]
fn machinecom_attrs_exist() {
    let src = include_str!("../comm.rs");
    let st = src
        .find("pub struct MachineCom {")
        .expect("struct MachineCom");
    let body = &src[st..st + src[st..].find("\n}\n").unwrap()];
    let not_ported = ["_logger", "_serialLogger", "_phaseLogger"];
    let mut n = (0, 0);
    for line in include_str!("../machinecom_attrs.txt").lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let name = parts[1];
        match parts[0] {
            "const" => {
                assert!(
                    src.contains(&format!("pub const {name}:")),
                    "constant {name} is missing"
                );
                n.0 += 1;
            }
            "attr" => {
                if not_ported.contains(&name) {
                    continue;
                }
                let field = body
                    .lines()
                    .find(|l| l.trim_start().starts_with(&format!("pub {name}:")))
                    .unwrap_or_else(|| panic!("attribute {name} is missing"));
                if parts.contains(&"reassigned") {
                    assert!(
                        field.contains("Attr<"),
                        "{name} is reassigned in Python, so it must be an Attr"
                    );
                }
                n.1 += 1;
            }
            other => panic!("unknown kind {other}"),
        }
    }
    assert_eq!((30, 159), n);
}

#[test]
fn init_defaults() {
    let (c, _) = comm();
    assert_eq!(MachineCom::STATE_NONE, c.get_state());
    assert_eq!(0, c._baudrate);
    assert_eq!(None, c._port);
    assert_eq!(3, c._detection_retry.get());
    assert_eq!(1, c._current_line.get());
    assert_eq!(Some(1), c._ack_max);
    assert_eq!(Some(1), c._clear_to_send.max());
    assert_eq!(None, c._clear_to_send.min());
    assert_eq!(0.1, c._resend_ratio_threshold);
    assert_eq!(Some(100), c._resend_ratio_start);
    assert_eq!(
        Some(50),
        c._lastLines.with(|l| l.maxlen()).map(|m| m as i64)
    );
    assert_eq!(
        Some(20),
        c._terminal_log.with(|l| l.maxlen()).map(|m| m as i64)
    );
    assert_eq!(
        Some(10.0),
        c._timeout_intervals
            .with(|d| d.get("detectionFirst").copied())
    );
    assert_eq!(
        Some(2),
        c._consecutive_timeout_maximums
            .with(|d| d.get("idle").copied())
    );
    // 2.0.2: capabilities.chamber_temp is True in the defaults (config_schema.py SerialCapabilities)
    assert_eq!(
        Some(Some(true)),
        c._capability_support
            .with(|d| d.get("CHAMBER_TEMPERATURE").copied())
    );
    assert_eq!(
        Some(Some(true)),
        c._capability_support
            .with(|d| d.get("AUTOREPORT_TEMP").copied())
    );
    assert!(c._active());
    assert!(!c.monitoring_thread.is_alive() && !c.sending_thread.is_alive());
    assert!(c._gcode_hooks.get("queuing").unwrap().is_empty());
    assert_eq!(4, c._gcode_hooks.len());
    assert!(!c.job_on_hold());
}

#[test]
fn state_strings() {
    let (c, _) = comm();
    let expected = [
        (0, "Offline"),
        (1, "Opening serial connection"),
        (2, "Detecting serial connection"),
        (3, "Connecting"),
        (4, "Operational"),
        (5, "Starting"),
        (6, "Printing"),
        (7, "Paused"),
        (8, "Pausing"),
        (9, "Resuming"),
        (10, "Finishing"),
        (11, "Offline"),
        (12, "Error"),
        (13, "Offline after error"),
        (14, "Transferring file to SD"),
        (15, "Cancelling"),
    ];
    for (s, text) in expected {
        assert_eq!(text, c.get_state_string(Some(s)), "{s}");
    }
    assert_eq!("Offline", c.get_state_string(None));
    c._state.set(99);
    assert_eq!("Unknown State (99)", c.get_state_string(None));
    assert_eq!("Unknown State (99)", c.get_state_string(Some(98)));
}

#[test]
fn state_strings_with_files() {
    let (c, _) = comm();
    c._currentFile.set(Some(sd_file()));
    assert_eq!("Starting print from SD", c.get_state_string(Some(5)));
    assert_eq!("Printing from SD", c.get_state_string(Some(6)));
    c._currentFile.set(Some(streaming_file()));
    assert_eq!("Starting to send file to SD", c.get_state_string(Some(5)));
    assert_eq!("Sending file to SD", c.get_state_string(Some(6)));
    let f = streaming_file();
    f.set_done(true);
    c._currentFile.set(Some(f));
    assert_eq!("Printing", c.get_state_string(Some(6)));
}

#[test]
fn state_ids() {
    let (c, _) = comm();
    assert_eq!("NONE", c.get_state_id(None));
    assert_eq!("CLOSED_WITH_ERROR", c.get_state_id(Some(13)));
    assert_eq!("CANCELLING", c.get_state_id(Some(15)));
    assert_eq!("UNKNOWN", c.get_state_id(Some(16)));
}

#[test]
fn state_predicates() {
    let (c, _) = comm();
    for s in 0..=15 {
        c._state.set(s);
        assert_eq!(
            MachineCom::OPERATIONAL_STATES.contains(&s),
            c.is_operational()
        );
        assert_eq!(MachineCom::PRINTING_STATES.contains(&s), c.is_printing());
        assert_eq!([11, 12, 13].contains(&s), c.is_closed_or_error());
        assert_eq!([12, 13].contains(&s), c.is_error());
        assert_eq!(s == 15, c.is_cancelling());
        assert_eq!(s == 8, c.is_pausing());
        assert_eq!(s == 9, c.is_resuming());
        assert_eq!(s == 5, c.is_starting());
        assert_eq!(s == 10, c.is_finishing());
        assert_eq!(s == 7, c.is_paused());
        assert_eq!([5, 6, 15, 8, 9, 10, 7].contains(&s), c.is_busy());
    }
    c._state.set(6);
    assert!(!c.is_sd_printing());
    c._currentFile.set(Some(sd_file()));
    assert!(c.is_sd_printing() && c.is_sd_file_selected() && !c.is_streaming());
    c._currentFile.set(Some(streaming_file()));
    assert!(c.is_streaming() && !c.is_sd_file_selected());
    c._currentFile.set(None); // dropping a busy comm records the file position
}

#[test]
fn capability_supported() {
    let (c, _) = comm();
    let t = MachineCom::CAPABILITY_AUTOREPORT_TEMP;
    // supported in the settings, not reported by the firmware
    assert!(!c._capability_supported(t));
    c._firmware_capabilities.with_mut(|d| d.insert(t, true));
    assert!(c._capability_supported(t));
    c._firmware_capabilities.with_mut(|d| d.insert(t, false));
    assert!(!c._capability_supported(t));
    // 2.0.2: enabled in the settings and reported by the firmware
    let ch = MachineCom::CAPABILITY_CHAMBER_TEMP;
    c._firmware_capabilities.with_mut(|d| d.insert(ch, true));
    assert!(c._capability_supported(ch));
    // unknown capability
    assert!(!c._capability_supported("FOO"));
}

#[test]
fn resend_ratio_and_report() {
    let (c, rec) = comm();
    assert_eq!(0.0, c.resend_ratio());
    c._transmitted_lines.set(200);
    c._received_resend_requests.set(10);
    assert_eq!((200, 10), (c.transmitted_lines(), c.received_resends()));
    assert_eq!(0.05, c.resend_ratio());
    c._reevaluate_resend_ratio();
    assert!(!c._resend_ratio_reported.get());
    assert!(rec.logs.lock().unwrap().is_empty());

    c._received_resend_requests.set(40);
    c._reevaluate_resend_ratio();
    assert!(c._resend_ratio_reported.get());
    assert_eq!(
        vec!["Over 10% of transmitted lines have triggered resend requests (20.00%). The communication with the printer is unreliable. Please see https://faq.octoprint.org/communication-errors.".to_string()],
        *rec.logs.lock().unwrap()
    );
    // reported only once
    c._reevaluate_resend_ratio();
    assert_eq!(1, rec.logs.lock().unwrap().len());
}

#[test]
fn resend_ratio_needs_more_than_start_lines() {
    let (c, rec) = comm();
    c._transmitted_lines.set(100); // resendRatioStart is 100: must be exceeded
    c._received_resend_requests.set(100);
    c._reevaluate_resend_ratio();
    assert!(!c._resend_ratio_reported.get() && rec.logs.lock().unwrap().is_empty());
}

#[test]
fn log_feeds_terminal_log_and_callback() {
    let (c, rec) = comm();
    for i in 0..25 {
        c._log(&format!("line {i}"));
    }
    assert_eq!(25, rec.logs.lock().unwrap().len());
    let kept: Vec<String> = c._terminal_log.with(|l| l.iter().cloned().collect());
    assert_eq!(20, kept.len());
    assert_eq!("line 5", kept[0]);
    assert_eq!("line 24", kept[19]);
    c._dual_log("msg", LOGGING_ERROR, "Prefix: ");
    assert_eq!("Prefix: msg", rec.logs.lock().unwrap().last().unwrap());
    c._to_logfile_with_terminal(Some("x"), LOGGING_INFO);
}

#[test]
fn last_lines_keep_fifty() {
    let (c, _) = comm();
    for i in 0..60u8 {
        c._add_to_last_lines(vec![i]);
    }
    assert_eq!(50, c._lastLines.with(|l| l.len()));
    assert_eq!(Some(vec![10u8]), c._lastLines.with(|l| l.get(0).cloned()));
    assert_eq!(Some(vec![59u8]), c._lastLines.with(|l| l.get(-1).cloned()));
}

#[test]
fn change_state() {
    let (c, rec) = comm();
    c._change_state(MachineCom::STATE_NONE);
    assert!(rec.states.lock().unwrap().is_empty());
    c._change_state(MachineCom::STATE_OPERATIONAL);
    assert_eq!(MachineCom::STATE_OPERATIONAL, c.get_state());
    assert_eq!(vec![4], *rec.states.lock().unwrap());
    assert_eq!(
        "Changing monitoring state from \"Offline\" to \"Operational\"",
        rec.logs.lock().unwrap()[0]
    );
    assert_eq!(0, *rec.sd_files.lock().unwrap());
}

#[test]
fn change_state_closed_clears_sd_files_and_closes_file() {
    let (c, rec) = comm();
    c._sdFiles.with_mut(|d| {
        d.insert(
            "a.gco",
            SDFileData {
                name: "a.gco".into(),
                size: None,
                timestamp: None,
                longname: None,
            },
        )
    });
    c._sdFileList.set(true);
    let f = gcode_file();
    f.start().unwrap();
    assert!(f._handle.with(|h| h.is_some()));
    c._currentFile.set(Some(f.clone()));
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c._change_state(MachineCom::STATE_CLOSED);
    // feature.sdSupport is true in the defaults
    assert_eq!(1, *rec.sd_files.lock().unwrap());
    assert!(c._sdFiles.with(|d| d.is_empty()));
    assert!(!c._sdFileList.get());
    assert!(f._handle.with(|h| h.is_none()));
    assert_eq!(vec![11], *rec.states.lock().unwrap());
}

#[test]
fn change_state_closed_while_busy_records_file_position() {
    let (c, rec) = comm();
    c._currentFile.set(Some(sd_file()));
    c._state.set(MachineCom::STATE_PRINTING);
    c._change_state(MachineCom::STATE_CLOSED);
    assert_eq!(
        vec![("printer".to_string(), "x.gco".to_string(), Some(42))],
        *rec.positions.lock().unwrap()
    );
}

#[test]
fn getters() {
    let (c, _) = comm();
    assert_eq!(None, c.get_print_progress());
    assert_eq!(None, c.get_print_filepos());
    assert_eq!(None, c.get_print_time());
    assert_eq!(None, c.get_cleaned_print_time());
    c._currentFile.set(Some(sd_file()));
    assert_eq!(Some(0.5), c.get_print_progress());
    assert_eq!(Some(42), c.get_print_filepos());
    assert_eq!(None, c.get_print_time());
    let f = sd_file();
    f.base()._start_time.set(Some(time_monotonic() - 100.0));
    c._currentFile.set(Some(f));
    c._pauseWaitTimeLost.set(10.0);
    c._heatupWaitTimeLost.set(20.0);
    let t = c.get_print_time().unwrap();
    assert!((t - 90.0).abs() < 1.0, "{t}");
    let ct = c.get_cleaned_print_time().unwrap();
    assert!((ct - 70.0).abs() < 1.0, "{ct}");
    c._heatupWaitTimeLost.set(500.0);
    assert_eq!(Some(0.0), c.get_cleaned_print_time());

    c._tempOffsets.with_mut(|d| d.insert("tool0", 5.0));
    assert_eq!(Some(&5.0), c.get_offsets().get("tool0"));
    c._errorValue.set("oops".into());
    assert_eq!("oops", c.get_error_string());
    assert_eq!(0, c.get_current_tool());
    assert_eq!(Vec::<(i64, TempTuple)>::new(), c.get_temp());
    assert_eq!((None, None), c.get_bed_temp());
    assert!(c.is_sd_ready() == false);
}

#[test]
fn connection_and_transport() {
    let (c, _) = comm();
    assert_eq!((None, Some(0)), c.get_connection());
    assert!(c.get_transport().is_none());
    c._serial.set(Some(Arc::new(FakeSerial {
        fail_close: false,
        closed: Mutex::new(false),
    })));
    // the transport has a port, no baudrate attribute
    assert_eq!(
        (Some("/dev/ttyFAKE".to_string()), Some(0)),
        c.get_connection()
    );
    assert!(c.get_transport().is_some());
}

#[test]
fn job_on_hold() {
    let (c, _) = comm();
    assert!(c.set_job_on_hold(true, true));
    assert!(c.job_on_hold());
    {
        // counter 2 inside, back to 1 afterwards: no _continue_sending
        let _g = c.job_put_on_hold(true).unwrap();
        assert_eq!(2, c._job_on_hold.counter());
    }
    assert_eq!(1, c._job_on_hold.counter());
    assert!(c.job_on_hold());
}

#[test]
fn job_on_hold_release_continues_sending() {
    let (c, _) = comm();
    c.set_job_on_hold(true, true);
    assert!(c.job_on_hold());
    // counter 0: `_continue_sending` runs (nothing is queued, the state is NONE: nothing is sent)
    assert!(c.set_job_on_hold(false, true));
    assert!(!c.job_on_hold());
}

#[test]
fn close_without_serial() {
    let (c, rec) = comm();
    c.close(false, true, Some(10.0));
    assert!(!c._active());
    assert!(c._connection_closing.get());
    assert_eq!(MachineCom::STATE_CLOSED, c.get_state());
    assert_eq!(vec![11], *rec.states.lock().unwrap());
    assert_eq!(1, c._send_queue.qsize());
    // a second close does nothing
    c.close(false, true, Some(10.0));
    assert_eq!(1, c._send_queue.qsize());
    assert_eq!(vec![11], *rec.states.lock().unwrap());
}

#[test]
fn close_with_serial_and_error() {
    let (c, _) = comm();
    let s = Arc::new(FakeSerial {
        fail_close: false,
        closed: Mutex::new(false),
    });
    c._serial.set(Some(s.clone()));
    c.close(true, true, Some(10.0));
    assert!(*s.closed.lock().unwrap());
    assert!(c._serial.get().is_none());
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());

    let (c, _) = comm();
    let s = Arc::new(FakeSerial {
        fail_close: true,
        closed: Mutex::new(false),
    });
    c._serial.set(Some(s));
    c.close(false, true, Some(10.0)); // state NONE is not operational: no script
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());

    let (c, _) = comm();
    c.close_with_legacy(false, true, None, Some(true)); // kwargs["isError"] wins over is_error
    assert_eq!(MachineCom::STATE_CLOSED_WITH_ERROR, c.get_state());
}

#[test]
fn drop_closes() {
    let (c, rec) = comm();
    drop(c);
    assert_eq!(vec![11], *rec.states.lock().unwrap());
}

#[test]
fn callback_defaults_do_nothing() {
    let cb = DefaultMachineComPrintCallback;
    cb.on_comm_log("x");
    cb.on_comm_state_change(1);
    cb.on_comm_error("e", "r", None, None, None);
    cb.on_comm_file_selected(Some("f"), None, false, None, None);
    cb.on_comm_print_job_started(false, None);
}
