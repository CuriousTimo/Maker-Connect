//! The SDK's `tests/test_printer.py` (`c0d7d233`). In the source a command arrives as a
//! WebSocket frame (`ws.simulate_message`, `FakeWS`) and `loop` sends what is queued; here the
//! frame goes to [`Printer::handle_ws_message`] and the test reads [`Printer::queue`], what
//! `loop` would send (there is no fake socket).
//!
//! **Not covered:** `test_loop*`, `test_ws_not_connected` and `test_telemetry_headers`' socket
//! part (a real socket), `test_send_info`, `test_call_*`, `test_register*`, `test_get_token_*`,
//! `test_url_download`, `test_connect_download`, `test_download_aborted*` (over requests_mock or
//! the network), `test_load_lan_settings`, `test_from_lan_settings_not_found`
//! (`connection_from_config` is not ported: the agent gives the connection), `test_inotify`
//! (the inotify thread). Also `test_decorator`: `Printer.handler` is a decorator, which Rust has
//! not; `set_handler` is the same call.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

const FINGERPRINT: &str = "__fingerprint__";
const SN: &str = "SN001002XP003";
const TYPE: TransferType = TransferType::FromWeb;
/// `tests/util.py`
const SERVER: &str = "http://server:8000";
const TOKEN: &str = "a44b552a12d96d3155cb";

/// The `printer` fixture (`conftest.py:7-18`): `software = __version__`, `set_connection(SERVER,
/// TOKEN)`.
fn printer() -> Arc<Printer> {
    let printer =
        Printer::new(Some(PrinterType::I3Mk3S), Some(SN), Some(FINGERPRINT), true).unwrap();
    printer.set_connection(SERVER, TOKEN);
    printer.attrs().software = Some(VERSION.to_owned());
    printer
}

/// The `printer_no_fp` fixture (`:78-85`)
fn printer_no_fp() -> Arc<Printer> {
    let printer = Printer::new(Some(PrinterType::I3Mk3S), Some(SN), None, true).unwrap();
    {
        let mut attrs = printer.attrs();
        attrs.server = Some(SERVER.to_owned());
        attrs.token = Some(TOKEN.to_owned());
    }
    printer
}

/// A new empty folder, as `tempfile.TemporaryDirectory()`.
fn temp_dir(name: &str) -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("printer-test-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_string_lossy().into_owned()
}

/// The `printer_sdcard` fixture (`:88-98`): an empty folder attached as `sdcard`, its
/// MEDIUM_INSERTED event taken.
fn printer_sdcard() -> Arc<Printer> {
    let printer = printer();
    printer
        .attach(&temp_dir("sdcard"), "sdcard", StorageType::Local, None)
        .unwrap();
    printer.queue.get(0.0).unwrap(); // consume MEDIUM_INSERTED event
    printer
}

/// Everything queued, as payloads.
fn sent(printer: &Printer) -> Vec<Value> {
    let mut out = vec![];
    while let Some(item) = printer.queue.get(0.0) {
        out.push(match item {
            LoopObject::Event(event) => event.to_payload(),
            LoopObject::Telemetry(telemetry) => telemetry.to_payload(),
            other => panic!("not an event or telemetry: {other:?}"),
        });
    }
    out
}

/// `ws_json_command(command_id, data)` (`tests/util.py:21-23`)
fn ws_json_command(command_id: i64, data: &Value) -> String {
    format!("J{command_id:08x}{}", crate::util::py_json_dumps(data))
}

/// `printer.ws.simulate_message(ws_json_command(command_id, data))`
fn command(printer: &Printer, command_id: i64, data: Value) {
    printer.handle_ws_message(&ws_json_command(command_id, &data));
}

#[test]
fn test_init() {
    let printer = printer();
    assert!(printer.is_initialised());
    assert!(printer.set_fingerprint("foo").is_err());
}

/// Create a use a printer with no fingerprint
#[test]
fn test_no_fingerprint() {
    let printer = printer_no_fp();
    assert!(!printer.is_initialised());

    // setting fingerprint one time is allowed
    printer.set_fingerprint("foo").unwrap();
    assert_eq!(printer.fingerprint().as_deref(), Some("foo"));

    // twice is not
    assert!(printer.set_fingerprint("bar").is_err());

    assert!(printer.is_initialised());
}

#[test]
fn test_telemetry() {
    let printer = printer();
    printer.telemetry(None, None, Kwargs::new());
    let item = printer.queue.get(0.0).unwrap();
    let LoopObject::Telemetry(item) = item else {
        panic!("not a Telemetry");
    };
    assert_eq!(item.to_payload(), json!({"state": "BUSY"}));
}

/// Without the socket part (a real socket).
#[test]
fn test_telemetry_headers() {
    let printer = printer();
    let headers = printer.make_headers(None);
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .and_then(|(_, value)| value.clone())
    };
    assert_eq!(header("Fingerprint"), printer.fingerprint());
    assert!(
        header("User-Agent")
            .unwrap()
            .starts_with("Prusa-Connect-SDK-Printer/")
    );
    assert_eq!(
        header("User-Agent-Printer"),
        Some(printer.type_().unwrap().to_string())
    );
    assert_eq!(
        header("User-Agent-Version"),
        printer.attrs().software.clone()
    );
    assert_eq!(header("Token").as_deref(), Some(TOKEN));
}

#[test]
fn test_telemetry_no_fingerprint() {
    let printer = printer_no_fp();
    let mut kwargs = Kwargs::new();
    kwargs.insert("temp_bed".into(), json!(1));
    kwargs.insert("temp_nozzle".into(), json!(2));
    printer.telemetry(None, None, kwargs);
    let LoopObject::Telemetry(item) = printer.queue.get(0.0).unwrap() else {
        panic!("not a Telemetry");
    };
    assert_eq!(item.to_payload(), json!({"state": "BUSY"}));
}

#[test]
fn test_event() {
    let printer = printer();
    printer.event_cb(consts::Event::Info, Source::Wui, None, None, Kwargs::new());
    let LoopObject::Event(item) = printer.queue.get(0.0).unwrap() else {
        panic!("not an Event");
    };
    assert_eq!(item.event, consts::Event::Info);
    assert_eq!(item.source, Source::Wui);
}

#[test]
fn test_set_state() {
    let printer = printer();
    printer.set_state(State::Attention, Source::Wui, None, Kwargs::new());
    let event_obj = sent(&printer).remove(0);
    assert_eq!(event_obj["event"], "STATE_CHANGED");
    assert_eq!(event_obj["state"], "ATTENTION");
    assert_eq!(event_obj["source"], "WUI");

    printer.set_state(State::Idle, Source::Hw, Some(true), Kwargs::new());
    assert_eq!(sent(&printer)[0]["state"], "IDLE");

    printer.set_state(State::Printing, Source::Serial, None, Kwargs::new());
    assert_eq!(sent(&printer)[0]["state"], "PRINTING");

    printer.set_state(State::Finished, Source::Firmware, None, Kwargs::new());
    assert_eq!(sent(&printer)[0]["state"], "FINISHED");
}

/// The handler set is the one the command runs (the source compares
/// `printer.command.handlers[...]`, which is private here).
#[test]
fn test_set_handler() {
    let printer = printer();
    let called = Arc::new(AtomicUsize::new(0));
    let count = called.clone();
    let send_info: CommandHandler = Arc::new(move |caller: &Command| {
        assert!(caller.args().is_some());
        count.fetch_add(1, Ordering::SeqCst);
        Ok(Finish::new(Source::Connect))
    });
    printer.set_handler(consts::Command::SendInfo, send_info);
    command(&printer, 1, json!({"command": "SEND_INFO", "args": [1]}));
    printer.command.run();
    assert_eq!(called.load(Ordering::SeqCst), 1);
}

/// The file `test_send_file_info` writes (`:756-772`).
const HELLO_GCODE: &str = "
; thumbnail begin 16x16 524
; iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAABUElEQVR4AZ2Sy0rDUBRF8w2Z+6ji
; B0iUtuQdkpAnCSSEDIKjqvigIBRHDvwg5w4cqSD4VUf3CTdEGjXthU3a3LvX2eeeSNLAUhSFIGnb
; BbOqqqRp2uYgGHRdZ7MQ/o8yCoNhGGSaJj/7sF/TYOP1akpLbW9Nb9czWpkTfgK2BhEXZlkWua5L
; QRBQHMeUpikrSRJ6cA95D2cAQpoOgJjYEKAsy6goCqqqilWWJeV5ziCY0ZqAcBrEchyHK6MizHVd
; 06N/RHfGPj0vTujl4pRNQjCurEmbBAAk8H2fq6MiAE3TMEBImG3b7tK+38xbAGKhxzAMO0i/BbyL
; oojOpztsBOjp7LhtAcR7+6CDiEuECS3h9+Lb2L/EwUl4nsdzBxBjgz6XKhs+bud0OdsdHqNYsixz
; FSTBQSFAodGfNQ4B1P+Uf8x9zAIEd/Fn5LGg/858AcjHJAfMY3ljAAAAAElFTkSuQmCC
; thumbnail end

; temperature = 250
; thin_walls = 0
";

#[test]
fn test_send_file_info() {
    let printer = printer();
    // create directory to be attached with some content
    let dir = temp_dir("file-info");
    std::fs::write(format!("{dir}/hello.gcode"), HELLO_GCODE).unwrap();

    let filename = "/test/hello.gcode";

    // Attach first so MEDIUM_INSERTED is flushed before the command arrives
    printer
        .attach(&dir, "test", StorageType::Local, None)
        .unwrap();
    sent(&printer); // flush MEDIUM_INSERTED

    command(
        &printer,
        42,
        json!({"command": "SEND_FILE_INFO", "kwargs": {"path": filename}}),
    );

    assert_eq!(printer.command.state(), Some(consts::Event::Accepted));

    let accepted = sent(&printer).pop().unwrap();
    assert_eq!(accepted["event"], "ACCEPTED");
    assert_eq!(accepted["source"], "CONNECT");
    assert_eq!(accepted["command_id"], 42);

    printer.command.run(); // exec SEND_FILE_INFO

    let info = sent(&printer).pop().unwrap();
    assert_eq!(info["event"], "FILE_INFO");
    assert_eq!(info["source"], "CONNECT");
    assert_eq!(info["data"]["path"], filename);
    assert_eq!(info["data"]["size"], 628);
    assert!(info["data"].get("m_timestamp").is_some());

    // metadata and thumbnail
    assert_eq!(info["data"]["temperature"], 250);
    assert_eq!(info["data"]["preview"].as_str().unwrap().len(), 524);
}

#[test]
fn test_send_file_info_does_not_exist() {
    let printer = printer();
    let filename = "/N/A/file.txt";

    printer
        .attach(&temp_dir("no-file"), "test", StorageType::Local, None)
        .unwrap();
    sent(&printer); // flush MEDIUM_INSERTED

    command(
        &printer,
        42,
        json!({"command": "SEND_FILE_INFO", "kwargs": {"path": filename}}),
    );
    sent(&printer); // flush ACCEPTED

    assert_eq!(printer.command.state(), Some(consts::Event::Accepted));

    printer.command.run();

    let info = sent(&printer).pop().unwrap();
    assert_eq!(info["event"], "REJECTED");
    assert_eq!(info["source"], "CONNECT");
    assert_eq!(info["reason"], "File not found");
}

/// `download_mgr.start(TYPE, path, url, to_print=False, to_select=...)`
fn start_download(printer: &Printer, path: &str, url: &str, to_select: bool) -> Finish {
    printer
        .download_mgr
        .start(
            TYPE,
            path,
            Some(url),
            Some(false),
            Some(to_select),
            None,
            None,
            None,
        )
        .unwrap()
}

/// `transfer.start_ts = now; transfer.size = 1000; transfer.transferred = 100`
fn pretend_progress(printer: &Printer) {
    {
        let mut data = printer.transfer.data();
        data.start_ts = crate::clock::time() - 1.0;
        data.size = Some(1000);
    }
    printer.transfer.set_transferred(100);
    assert_eq!(printer.transfer.data().stop_ts, 0.0);
}

#[test]
fn test_transfer_info() {
    let printer = printer_sdcard();
    let path = "/sdcard/test-download-info.gcode";
    let url = "http://prusaprinters.org/my.gcode";

    command(&printer, 42, json!({"command": "SEND_TRANSFER_INFO"}));
    sent(&printer);

    // mock printer.download_mgr.current
    start_download(&printer, path, url, true);
    pretend_progress(&printer);

    // exec download info
    printer.command.run();

    let info = sent(&printer).pop().unwrap();
    assert_eq!(info["event"], "TRANSFER_INFO");
    assert_eq!(info["source"], "CONNECT");
    assert_eq!(info["command_id"], 42);
    assert_eq!(info["data"]["size"], 1000);
    assert_eq!(info["data"]["transferred"], 100);
    assert!(info["data"]["time_remaining"].as_f64().unwrap() > 0.0);
    assert_eq!(info["data"]["to_print"], false);
}

/// The source puts `transfer_id` beside `command`, not in `kwargs`, so the command does not see
/// it (`:976-981`).
#[test]
fn test_transfer_info_failed() {
    let printer = printer_sdcard();
    let path = "/sdcard/test-download-info.gcode";
    let url = "http://prusaprinters.org/my.gcode";

    let event = start_download(&printer, path, url, true);
    // printer.event_cb(**event): send initial TRANSFER_INFO
    printer.event_cb(
        event.event.unwrap(),
        event.source,
        None,
        None,
        event.kwargs.clone(),
    );
    pretend_progress(&printer);
    sent(&printer);

    command(
        &printer,
        42,
        json!({"command": "SEND_TRANSFER_INFO", "transfer_id": -1}),
    );
    sent(&printer);

    // exec download info
    printer.command.run();

    let info = sent(&printer).pop().unwrap();
    assert_eq!(info["event"], "TRANSFER_INFO");
    assert_eq!(info["source"], "CONNECT");
    assert_eq!(info["command_id"], 42);
}

#[test]
fn test_download_stop() {
    let printer = printer_sdcard();
    let path = "/sdcard/test-download-stop.gcode";
    let url = "http://prusaprinters.org/my.gcode";

    // pretend we're downloading
    start_download(&printer, path, url, false);
    assert_eq!(printer.transfer.data().stop_ts, 0.0);

    command(&printer, 42, json!({"command": "STOP_TRANSFER"}));
    sent(&printer);

    // exec the command
    printer.command.run();
    assert_ne!(printer.transfer.data().stop_ts, 0.0);
}

#[test]
fn test_download_stop_with_id() {
    let printer = printer_sdcard();
    let path = "/sdcard/test-download-stop.gcode";
    let url = "http://prusaprinters.org/my.gcode";

    start_download(&printer, path, url, false);
    assert_eq!(printer.transfer.data().stop_ts, 0.0);

    let transfer_id = printer.transfer.data().transfer_id;
    command(
        &printer,
        42,
        json!({"command": "STOP_TRANSFER", "kwargs": {"transfer_id": transfer_id}}),
    );
    sent(&printer);

    printer.command.run();
    assert_ne!(printer.transfer.data().stop_ts, 0.0);
}

#[test]
fn test_download_stop_wrong_id() {
    let printer = printer_sdcard();
    let path = "/sdcard/test-download-stop.gcode";
    let url = "http://prusaprinters.org/my.gcode";

    start_download(&printer, path, url, false);
    assert_eq!(printer.transfer.data().stop_ts, 0.0);

    command(
        &printer,
        42,
        json!({"command": "STOP_TRANSFER", "kwargs": {"transfer_id": 666}}),
    );
    sent(&printer); // the source's loop sends the ACCEPTED

    printer.command.run();
    assert_eq!(printer.transfer.data().stop_ts, 0.0);

    let event_obj = sent(&printer).remove(0);
    assert_eq!(event_obj["event"], "FAILED");
    assert_eq!(event_obj["source"], "WUI");
    assert_eq!(
        event_obj["data"]["error"],
        "RuntimeError('Wrong transfer_id')"
    );
}

#[test]
fn test_download_rejected() {
    let printer = printer();
    printer
        .attach(&temp_dir("rejected"), "sdcard", StorageType::Local, None)
        .unwrap();

    printer.queue.get(0.0).unwrap(); // consume

    let url = "http://prusaprinters.org/test-download-rejected.gcode";
    let item = start_download(&printer, "/sdcard/test-download-rejected.gcode", url, false);
    assert_eq!(item.event, Some(consts::Event::TransferInfo));

    // 2nd will get rejected
    let item = printer
        .download_mgr
        .start(
            TYPE,
            url,
            Some("/sdcard/test-download-rejected.gcode"),
            Some(false),
            Some(false),
            None,
            None,
            None,
        )
        .unwrap();

    assert_eq!(item.event, Some(consts::Event::Rejected));
    assert_eq!(item.source, Source::Connect);

    assert!(printer.queue.get(0.0).is_none());
}

#[test]
fn test_set_printer_ready() {
    let printer = printer();
    command(&printer, 42, json!({"command": "SET_PRINTER_READY"}));

    printer.command.run();
    let events = sent(&printer);

    assert_eq!(printer.state(), State::Ready);
    let state_evt = events
        .iter()
        .find(|m| m["event"] == "STATE_CHANGED")
        .unwrap();
    assert_eq!(state_evt["state"], "READY");

    assert!(events.iter().any(|m| m["event"] == "FINISHED"));
}

#[test]
fn test_cancel_printer_ready() {
    let printer = printer();
    command(&printer, 42, json!({"command": "SET_PRINTER_READY"}));

    printer.command.run();
    let events = sent(&printer);

    assert_eq!(printer.state(), State::Ready);
    let state_evt = events
        .iter()
        .find(|m| m["event"] == "STATE_CHANGED")
        .unwrap();
    assert_eq!(state_evt["state"], "READY");

    command(&printer, 43, json!({"command": "CANCEL_PRINTER_READY"}));
    sent(&printer);

    assert_eq!(printer.state(), State::Ready);

    printer.command.run();

    assert_eq!(printer.state(), State::Idle);
}

#[test]
fn test_handle_ws_message_no_fingerprint() {
    let printer_no_fp = printer_no_fp();
    command(&printer_no_fp, 42, json!({"command": "SEND_INFO"}));
    let LoopObject::Event(item) = printer_no_fp.queue.get(0.0).unwrap() else {
        panic!("not an Event");
    };
    let event_obj = item.to_payload();
    assert_eq!(event_obj["event"], "REJECTED");
    assert_eq!(event_obj["source"], "WUI");
    assert_eq!(
        event_obj["reason"],
        "Printer has not been initialized properly"
    );
}

/// `test_gcode` (`:575-599`, prefix `G`) and `test_gcode_force` (`:601-626`, prefix `F`,
/// `ws_gcode_command`/`ws_force_gcode_command` of `tests/util.py`).
#[test]
fn test_gcode() {
    for (prefix, force) in [("G", false), ("F", true)] {
        let printer = printer();
        let gcode: CommandHandler = Arc::new(|_: &Command| Ok(Finish::new(Source::Marlin)));
        printer.set_handler(consts::Command::Gcode, gcode);

        printer.telemetry(None, None, Kwargs::new());
        sent(&printer);

        printer.handle_ws_message(&format!("{prefix}{:08x}{}", 1, "G1 X10.0"));

        let accepted = sent(&printer).pop().unwrap();
        assert_eq!(accepted["event"], "ACCEPTED", "{accepted}");
        assert_eq!(printer.command.force(), force);

        printer.command.run();

        let finished = sent(&printer).pop().unwrap();
        assert_eq!(finished["event"], "FINISHED", "{finished}");
    }
}
