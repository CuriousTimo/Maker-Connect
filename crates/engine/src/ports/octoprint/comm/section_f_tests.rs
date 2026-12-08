//! Tests of `comm.rs`, the port of OctoPrint 1.11.8 `src/octoprint/util/comm.py` (parts at 2.0.2 `plugins/serial_connector/serial_comm.py`, as each names).
//! `tests/` of OctoPrint 1.11.8 has no test of `PrintingGcodeFileInformation` and the like, of
//! `sendCommand` or of the methods of comm.py:1273-2259 (`tests/util/test_comm.py` mocks
//! `MachineCom`), so every test here is ours. None of them calls `start()` (it would run the
//! stubbed threads) or reaches a stub: states and arguments are chosen so that every command
//! lands in a queue.
use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Rec {
    selected: Mutex<Vec<(Option<String>, Option<i64>, bool, Option<String>)>>,
    sd_files: Mutex<Vec<Vec<Value>>>,
    sd_state: Mutex<Vec<bool>>,
    positions: Mutex<Vec<(String, String, Option<i64>)>>,
    logs: Mutex<Vec<String>>,
}

impl MachineComPrintCallback for Rec {
    fn on_comm_file_selected(
        &self,
        f: Option<&str>,
        size: Option<i64>,
        sd: bool,
        user: Option<&str>,
        _data: Option<&Value>,
    ) {
        self.selected.lock().unwrap().push((
            f.map(str::to_string),
            size,
            sd,
            user.map(str::to_string),
        ));
    }
    fn on_comm_sd_files(&self, files: &[Value]) {
        self.sd_files.lock().unwrap().push(files.to_vec());
    }
    fn on_comm_sd_state_change(&self, ready: bool) {
        self.sd_state.lock().unwrap().push(ready);
    }
    fn on_comm_record_fileposition(&self, origin: &str, name: &str, pos: Option<i64>) {
        self.positions
            .lock()
            .unwrap()
            .push((origin.to_string(), name.to_string(), pos));
    }
    fn on_comm_log(&self, message: &str) {
        self.logs.lock().unwrap().push(message.to_string());
    }
}

/// OURS: the profile of these tests (a `PrinterProfileManager` whose current profile it is)
#[allow(non_snake_case)]
fn Profile() -> PrinterProfileManager {
    PrinterProfileManager::with_current(serde_json::json!({
        "extruder": {"count": 2, "sharedNozzle": false},
        "heatedBed": true,
        "heatedChamber": true
    }))
}

fn comm() -> (Arc<MachineCom>, Arc<Rec>) {
    let rec = Arc::new(Rec::default());
    let c = MachineCom::new(
        Profile().get_current_or_default(),
        None,
        None,
        Some(rec.clone()),
    );
    (c, rec)
}

fn temp_file(content: &[u8]) -> String {
    use std::sync::atomic::AtomicUsize;
    static N: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "maker-connect-comm-f-test-{}-{}.gcode",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_string()
}

fn tags(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn cmd_text(item: &CommandQueueItem) -> String {
    match &item.0 {
        QueuedCommand::Command(c) => c.clone(),
        QueuedCommand::Marker(_) => "<marker>".to_string(),
    }
}

fn drain_job(c: &MachineCom) -> Vec<CommandQueueItem> {
    let mut r = Vec::new();
    while let Ok(i) = c._job_queue.get(false, None) {
        r.push(i);
    }
    r
}

// ---- file information classes

fn all_lines(f: &dyn PrintingFileInformation) -> Vec<(String, i64, i64)> {
    let mut r = Vec::new();
    loop {
        match f.get_next().unwrap() {
            (Some(l), Some(p), Some(n)) => r.push((l, p, n)),
            other => {
                assert_eq!((None, None, None), other);
                return r;
            }
        }
    }
}

#[test]
fn ours_gcode_file_reads_lines() {
    let path = temp_file(b"G1 X1 ; move\r\n; comment\r\n\r\nM104 S200\nG28");
    let f = PrintingGcodeFileInformation::new(&path, None, None, Some("alice")).unwrap();
    assert_eq!(Some(40), f.get_filesize());
    assert_eq!(0, f.get_filepos());
    assert_eq!(0.0, f.get_progress());
    assert_eq!(None, f.get_start_time());
    assert_eq!("local", f.get_file_location());
    assert_eq!(Some("alice".to_string()), f.get_user());
    assert!(
        f.checksum()
            && !f.is_printing_sd_file_information()
            && !f.is_streaming_gcode_file_information()
    );
    // not open: nothing
    assert_eq!((None, None, None), f.get_next().unwrap());
    f.start().unwrap();
    assert!(f.get_start_time().is_some() && !f.done());
    let lines = all_lines(&f);
    assert_eq!(
        vec![
            ("G1 X1".to_string(), 14, 1),
            ("M104 S200".to_string(), 37, 2),
            ("G28".to_string(), 40, 3)
        ],
        lines
    );
    assert!(f.done());
    assert_eq!(1.0, f.get_progress());
    f.reset();
    assert_eq!(0, f.get_filepos());
}

#[test]
fn ours_gcode_file_bom_and_cr_and_invalid_utf8() {
    let mut content = vec![0xef, 0xbb, 0xbf];
    content.extend_from_slice(b"G1\rG2\n\xffG3\n");
    let path = temp_file(&content);
    let f = PrintingGcodeFileInformation::new(&path, None, None, None).unwrap();
    f.start().unwrap();
    assert_eq!(3, f.get_filepos()); // the BOM is counted
    let lines = all_lines(&f);
    // \xff is U+FFFD (3 bytes) after the replacement
    assert_eq!(
        vec![
            ("G1".to_string(), 6, 1),
            ("G2".to_string(), 9, 2),
            ("\u{fffd}G3".to_string(), 15, 3)
        ],
        lines
    );
}

/// The bytes of the file `scripts/octoprint-file-read-check.py` reads with CPython 3.13.
const BOM_FILE: &[u8] = b"\xef\xbb\xbfG28\r\n; caf\xc3\xa9\nG1 X10\rM104 S200\r\nG1 X20\n\nM84";

/// OURS (the reference has no such test): a file with a UTF-8 BOM is opened and read, then a
/// new handle seeks to the resume position (`startPrint` with `pos`). The expected lines and
/// positions are what CPython 3.13.12's `open(f, encoding="utf-8-sig", errors="replace",
/// newline="")`, `readline()` and `seek()` give for the same file
/// (`scripts/octoprint-file-read-check.py`, output copied below).
#[test]
fn ours_gcode_file_bom_read_then_resume_seek() {
    let path = temp_file(BOM_FILE);

    // Python: first_three [`["G28\r\n", 8], ["; café\n", 16], ["G1 X10\r", 23]]`, with `_pos` = 3 (the
    // BOM) + `len(line.encode("utf-8"))` per line, as getNext keeps it
    let mut h = TextHandle::open(&path).unwrap();
    let mut pos = 3;
    for (line, want_pos) in [("G28\r\n", 8), ("; caf\u{e9}\n", 16), ("G1 X10\r", 23)] {
        let got = h.readline().unwrap();
        pos += got.len() as i64;
        assert_eq!((line, want_pos), (got.as_str(), pos));
    }

    // Python: resume_pos 23, tell_after_seek 23, after_seek `[["M104 S200\r\n", 34], ["G1 X20\n", 41],
    // ["\n", 42], ["M84", 45], ["", 45]]` (a new handle, `seek(23)`, `_pos = tell()`)
    let mut h = TextHandle::open(&path).unwrap();
    h.seek(23).unwrap();
    let mut pos = 23;
    for (line, want_pos) in [
        ("M104 S200\r\n", 34),
        ("G1 X20\n", 41),
        ("\n", 42),
        ("M84", 45),
        ("", 45),
    ] {
        let got = h.readline().unwrap();
        pos += got.len() as i64;
        assert_eq!((line, want_pos), (got.as_str(), pos));
    }

    // Python: after_seek0 ["G28\r\n", 5] (the BOM is dropped again, `_pos` = 0 + 5)
    let mut h = TextHandle::open(&path).unwrap();
    h.readline().unwrap();
    h.seek(0).unwrap();
    assert_eq!("G28\r\n", h.readline().unwrap());
}

/// OURS: the same file through `PrintingGcodeFileInformation` (`start`, `getNext`, then a new
/// object with `seek(resume)` as `startPrint` does); positions are those of the Python values
/// in `ours_gcode_file_bom_read_then_resume_seek`. Comment and blank lines give no gcode, so
/// `getNext` goes on to the next line.
#[test]
fn ours_gcode_file_bom_start_print_with_pos() {
    let path = temp_file(BOM_FILE);
    let f = PrintingGcodeFileInformation::new(&path, None, None, None).unwrap();
    f.start().unwrap();
    assert_eq!(3, f.get_filepos());
    assert_eq!(
        (Some("G28".to_string()), Some(8), Some(1)),
        f.get_next().unwrap()
    );
    // `"; café\n"` ends at 16 and is skipped, `"G1 X10\r"` ends at 23
    assert_eq!(
        (Some("G1 X10".to_string()), Some(23), Some(2)),
        f.get_next().unwrap()
    );
    f.close();

    let f = PrintingGcodeFileInformation::new(&path, None, None, None).unwrap();
    f.start().unwrap();
    f.seek(23).unwrap();
    assert_eq!(23, f.get_filepos());
    // "\n" (42) is skipped
    assert_eq!(
        vec![
            ("M104 S200".to_string(), 34, 1),
            ("G1 X20".to_string(), 41, 2),
            ("M84".to_string(), 45, 3)
        ],
        all_lines(&f)
    );
    assert_eq!(45, f.get_filepos());
}

#[test]
fn ours_gcode_file_offsets_and_tool() {
    let path = temp_file(b"M104 S200\nM140 S60\n");
    let offsets: OffsetsCallback = Arc::new(|| {
        [("tool0".to_string(), 5.0), ("bed".to_string(), -10.0)]
            .into_iter()
            .collect()
    });
    let tool: CurrentToolCallback = Arc::new(|| 0);
    let f = PrintingGcodeFileInformation::new(&path, Some(offsets), Some(tool), None).unwrap();
    f.start().unwrap();
    let lines: Vec<String> = all_lines(&f).into_iter().map(|l| l.0).collect();
    assert_eq!(
        vec![
            "M104 S205.000000".to_string(),
            "M140 S50.000000".to_string()
        ],
        lines
    );
}

#[test]
fn ours_gcode_file_seek_close_missing() {
    let path = temp_file(b"G1\nG2\nG3\n");
    let f = PrintingGcodeFileInformation::new(&path, None, None, None).unwrap();
    f.seek(3).unwrap(); // not open: nothing
    assert_eq!(0, f.get_filepos());
    f.start().unwrap();
    f.seek(3).unwrap();
    assert_eq!(3, f.get_filepos());
    assert_eq!(
        vec![("G2".to_string(), 6, 1), ("G3".to_string(), 9, 2)],
        all_lines(&f)
    );
    f.start().unwrap();
    f.close();
    assert_eq!((None, None, None), f.get_next().unwrap());

    assert_eq!(
        Err(OSError(
            "File /nonexistent/x.gcode does not exist".to_string()
        )),
        PrintingGcodeFileInformation::new("/nonexistent/x.gcode", None, None, None).map(|_| ())
    );
    // a directory is not a file
    assert!(
        PrintingGcodeFileInformation::new(std::env::temp_dir().to_str().unwrap(), None, None, None)
            .is_err()
    );
}

#[test]
fn ours_streaming_and_special_files() {
    let path = temp_file(b"G1 X1 ; c\n\n  raw line  \n");
    let s = StreamingGcodeFileInformation::new(&path, "local.gcode", "/remote.gco", None).unwrap();
    assert!(s.is_streaming_gcode_file_information() && s.checksum());
    assert_eq!("local.gcode", s.get_local_filename());
    assert_eq!("/remote.gco", s.get_remote_filename());
    s.start().unwrap();
    let lines: Vec<String> = all_lines(&s).into_iter().map(|l| l.0).collect();
    assert_eq!(vec!["G1 X1".to_string(), "raw line".to_string()], lines);

    let sp =
        SpecialStreamingGcodeFileInformation::new(&path, "local.bin", "/remote.bin", None).unwrap();
    assert!(sp.is_streaming_gcode_file_information() && !sp.checksum());
    assert_eq!("/remote.bin", sp.get_remote_filename());
    sp.start().unwrap();
    let lines: Vec<String> = all_lines(&sp).into_iter().map(|l| l.0).collect();
    assert_eq!(
        vec!["G1 X1 ; c".to_string(), "  raw line".to_string()],
        lines
    );
}

#[test]
fn ours_sd_file_information() {
    let f = PrintingSdFileInformation::new("a.gco", Some(200), Some("bob"));
    assert!(!f.checksum() && f.is_printing_sd_file_information());
    assert_eq!("printer", f.get_file_location());
    assert_eq!(Some(200), f.size());
    f.set_pos(50);
    assert_eq!(50, f.get_filepos());
    assert_eq!(0.25, f.get_progress());
    f.set_size(Some(0));
    assert_eq!(-1.0, f.get_progress());
    f.set_size(None);
    assert_eq!(-1.0, f.get_progress());
    f.set_done(true);
    assert!(f.done());
    f.start().unwrap();
    assert!(!f.done());
}

#[test]
#[should_panic(expected = "AttributeError")]
fn ours_sd_file_has_no_get_next() {
    let _ = PrintingSdFileInformation::new("a.gco", None, None).get_next();
}

// ---- sendCommand and scripts

fn cmd(s: &str) -> QueuedCommand {
    QueuedCommand::Command(s.to_string())
}

#[test]
fn ours_send_command_to_job_queue() {
    let (c, _) = comm();
    assert_eq!(
        Some(true),
        c.send_command(
            cmd("G1 X1 ; c"),
            None,
            true,
            false,
            false,
            None,
            Some(tags(&["a"]))
        )
    );
    assert_eq!(
        Some(false),
        c.send_command(
            cmd("; only a comment"),
            None,
            true,
            false,
            false,
            None,
            None
        )
    );
    // processed: no stripping
    assert_eq!(
        Some(true),
        c.send_command(cmd("G1 ; c"), Some("t"), true, true, false, None, None)
    );
    let items = drain_job(&c);
    assert_eq!(2, items.len());
    assert_eq!("G1 X1", cmd_text(&items[0]));
    assert_eq!(tags(&["a", "source:job"]), items[0].3);
    assert_eq!("G1 ; c", cmd_text(&items[1]));
    assert_eq!(Some("t".to_string()), items[1].1);
}

#[test]
fn ours_send_command_while_printing_goes_to_command_queue() {
    let (c, _) = comm();
    // not operational, not forced: nothing
    assert_eq!(
        None,
        c.send_command(cmd("G1"), None, false, false, false, None, None)
    );
    c._state.set(MachineCom::STATE_PRINTING);
    assert_eq!(
        Some(true),
        c.send_command(
            cmd("M105"),
            Some("temperature"),
            false,
            false,
            false,
            None,
            None
        )
    );
    // the same type twice: TypeAlreadyInQueue
    assert_eq!(
        Some(false),
        c.send_command(
            cmd("M105"),
            Some("temperature"),
            false,
            false,
            false,
            None,
            None
        )
    );
    assert_eq!(
        Some(true),
        c.send_command(
            cmd("G1"),
            None,
            false,
            false,
            false,
            None,
            Some(tags(&["x"]))
        )
    );
    let first = c._command_queue.get(false, None).unwrap();
    assert_eq!("M105", cmd_text(&first));
    let second = c._command_queue.get(false, None).unwrap();
    assert_eq!(tags(&["x"]), second.3);
    assert!(c._command_queue.get(false, None).is_err());
    c._state.set(MachineCom::STATE_NONE);
}

#[test]
fn ours_send_command_marker_goes_to_queue_untouched() {
    let (c, _) = comm();
    let marker = QueuedCommand::Marker(SendQueueMarker::new(None).0);
    assert_eq!(
        Some(true),
        c.send_command(marker, None, true, false, false, None, None)
    );
    assert_eq!("<marker>", cmd_text(&drain_job(&c)[0]));
}

#[test]
fn ours_get_gcode_script_cancel() {
    let (c, _) = comm();
    assert_eq!(
        Vec::<(String, BTreeSet<String>)>::new(),
        c._get_gcode_script("nonexistent", None)
    );
    let lines: Vec<String> = c
        ._get_gcode_script("afterPrintCancelled", None)
        .into_iter()
        .map(|l| l.0)
        .collect();
    assert_eq!(
        vec!["M84", "M104 T0 S0", "M104 T1 S0", "M140 S0", "M106 S0"]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>(),
        lines
    );
}

#[test]
fn ours_send_gcode_script_queues_with_tags() {
    let (c, _) = comm();
    let text = c.send_gcode_script("afterPrintCancelled", None, Some(tags(&["t"])), true);
    assert_eq!("M84\nM104 T0 S0\nM104 T1 S0\nM140 S0\nM106 S0", text);
    let items = drain_job(&c);
    assert_eq!(5, items.len());
    assert_eq!(
        tags(&[
            "t",
            "trigger:comm.send_gcode_script",
            "source:script",
            "script:afterPrintCancelled",
            "source:job"
        ]),
        items[0].3
    );
    assert_eq!("", c.send_gcode_script("nonexistent", None, None, true));
}

/// OURS (the reference has no such test): `_getGcodeScript` gives the template
/// `last_temperature` with int tool keys, then "b", "c", then the custom ones in insertion
/// order. The expected text is what the real OctoPrint 1.11.8 renders for the same script and
/// the same `TemperatureRecord` (`scripts/octoprint-script-context-check.py`).
#[test]
fn ours_get_gcode_script_int_keys() {
    let (c, _) = comm();
    c.last_temperature.with_mut(|t| {
        t.set_tool(0, Some(21.5), Some(0.0));
        t.set_tool(1, Some(30.0), Some(210.0));
        t.set_bed(Some(22.0), Some(60.0));
        t.set_custom("zz", Some(1.0), None).unwrap();
        t.set_custom("aa", Some(2.0), None).unwrap();
    });
    let settings = Settings::with_gcode_script(
        "t_int_keys",
        "{{ last_temperature[0].actual }} {{ last_temperature[1].target }} {{ last_temperature.b.actual }}\n\
         {% for k in last_temperature %}{{ k }},{% endfor %}",
    );
    let lines: Vec<String> = c
        .get_gcode_script_in(&settings, "t_int_keys", None)
        .into_iter()
        .map(|l| l.0)
        .collect();
    // Python's output: `"21.5 210.0 22.0\n0,1,b,c,zz,aa,"`
    assert_eq!(vec!["21.5 210.0 22.0", "0,1,b,c,zz,aa,"], lines);
}

#[test]
fn ours_script_context_replacements() {
    let (c, _) = comm();
    assert!(c._printer_profile.is_object()); // the profile is in the context
    // a replacement is visible to the template; the comm's own entries win over it
    let lines = c._get_gcode_script(
        "afterPrintCancelled",
        Some(&serde_json::json!({"x": 1, "printer_profile": 5})),
    );
    assert_eq!(5, lines.len());
}

// ---- selectFile & co

#[test]
fn ours_select_and_unselect_file() {
    let (c, rec) = comm();
    let path = temp_file(b"G1 X1\n");
    c.select_file(&path, false, Some("u"), None).unwrap();
    assert_eq!(
        vec![(Some(path.clone()), Some(6), false, Some("u".to_string()))],
        *rec.selected.lock().unwrap()
    );
    let f = c._currentFile.get().unwrap();
    assert_eq!(path, f.get_filename());
    c.unselect_file();
    assert!(c._currentFile.get().is_none());
    assert_eq!((None, None, false, None), rec.selected.lock().unwrap()[1]);
    assert!(
        c.select_file("/nonexistent.gcode", false, None, None)
            .is_err()
    );
    // not operational: SD is not used
    assert!(c.select_file("a.gco", true, None, None).is_ok());
    assert!(c._sdFileToSelect.get().is_none());
}

#[test]
fn ours_select_file_callbacks_read_the_comm() {
    let (c, _) = comm();
    let path = temp_file(b"M104 S100\n");
    c._tempOffsets.with_mut(|d| d.insert("tool0", 10.0));
    c.select_file(&path, false, None, None).unwrap();
    let f = c._currentFile.get().unwrap();
    f.start().unwrap();
    assert_eq!("M104 S110.000000", f.get_next().unwrap().0.unwrap());
}

#[test]
fn ours_select_sd_file() {
    let (c, _) = comm();
    c._sdRelativePath.set(Some(true));
    // operational and not busy: `_sendCommand` would run (a stub): only test the busy return
    c._state.set(MachineCom::STATE_PRINTING);
    c.select_file("/a.gco", true, Some("u"), None).unwrap();
    assert!(c._sdFileToSelect.get().is_none());
    c._state.set(MachineCom::STATE_NONE);
}

#[test]
fn ours_unselect_while_busy_does_nothing() {
    let (c, rec) = comm();
    c._currentFile
        .set(Some(Arc::new(PrintingSdFileInformation::new(
            "a", None, None,
        ))));
    c._state.set(MachineCom::STATE_PRINTING);
    c.unselect_file();
    assert!(c._currentFile.get().is_some());
    assert!(rec.selected.lock().unwrap().is_empty());
    c._currentFile.set(None);
    c._state.set(MachineCom::STATE_NONE);
}

// ---- SD card

#[test]
fn ours_get_sd_files() {
    let (c, _) = comm();
    c._sdFiles.with_mut(|d| {
        d.insert(
            "a.gco",
            SDFileData {
                name: "a.gco".into(),
                size: Some(10),
                timestamp: Some(5),
                longname: None,
            },
        );
        d.insert(
            "B",
            SDFileData {
                name: "B".into(),
                size: None,
                timestamp: None,
                longname: Some("Long B.gcode".into()),
            },
        );
    });
    assert_eq!(
        vec![
            ("a.gco".to_string(), Some(10), "a.gco".to_string(), Some(5)),
            ("B".to_string(), None, "Long B.gcode".to_string(), None)
        ],
        c.get_sd_files()
    );
}

#[test]
fn ours_sd_card_commands_while_printing() {
    let (c, rec) = comm();
    c._state.set(MachineCom::STATE_PRINTING);
    c.init_sd_card(Some(tags(&["t"])));
    c.release_sd_card(None);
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
    c.delete_sd_file("DIR/File.GCO", None);
    c.refresh_sd_files(None, false, Some(10.0)); // busy: nothing
    let mut texts = Vec::new();
    let mut all_tags = Vec::new();
    while let Ok(i) = c._command_queue.get(false, None) {
        texts.push(cmd_text(&i));
        all_tags.push(i.3);
    }
    assert_eq!(vec!["M21", "M22", "M30 dir/file.gco"], texts);
    assert_eq!(tags(&["t", "trigger:comm.init_sd_card"]), all_tags[0]);
    assert_eq!(tags(&["trigger:comm.delete_sd_file"]), all_tags[2]);
    assert_eq!(vec![false], *rec.sd_state.lock().unwrap());
    assert_eq!(vec![Vec::<Value>::new()], *rec.sd_files.lock().unwrap());
    c._state.set(MachineCom::STATE_NONE);
}

#[test]
fn ours_sd_card_commands_do_nothing_when_not_operational() {
    let (c, rec) = comm();
    c.init_sd_card(None);
    c.release_sd_card(None);
    c.delete_sd_file("a.gco", None);
    c.refresh_sd_files(None, true, Some(0.0));
    assert!(rec.sd_state.lock().unwrap().is_empty());
    assert!(c._command_queue.get(false, None).is_err());
}

#[test]
fn ours_reset_line_numbers_and_hello_tags() {
    let (c, _) = comm();
    c.reset_line_numbers(0, true, None); // not operational
    assert!(drain_job(&c).is_empty());
    c._state.set(MachineCom::STATE_PRINTING);
    c.reset_line_numbers(7, true, Some(tags(&["t"])));
    let items = drain_job(&c);
    assert_eq!("M110 N7", cmd_text(&items[0]));
    assert_eq!(
        tags(&["t", "trigger:comm.reset_line_numbers", "source:job"]),
        items[0].3
    );
    c._state.set(MachineCom::STATE_NONE);
}

// ---- print control

#[test]
fn ours_start_print_guards() {
    let (c, _) = comm();
    assert_eq!(Ok(()), c.start_print(None, None, false, None)); // not operational
    c._state.set(MachineCom::STATE_OPERATIONAL);
    assert_eq!(
        Err(ValueError("No file selected for printing")),
        c.start_print(None, None, false, None)
    );
    c._state.set(MachineCom::STATE_PRINTING);
    assert_eq!(Ok(()), c.start_print(None, None, false, None)); // already printing
    c._state.set(MachineCom::STATE_NONE);
}

#[test]
fn ours_cancel_pause_and_transfer_guards() {
    let (c, _) = comm();
    c.cancel_print(None, false, None, None, false); // not operational
    c._state.set(MachineCom::STATE_OPERATIONAL);
    c.cancel_print(None, false, None, None, false); // not busy
    c.cancel_file_transfer(None); // not streaming
    c.set_pause(true, true, None, None); // no file
    c._currentFile
        .set(Some(Arc::new(PrintingSdFileInformation::new(
            "a", None, None,
        ))));
    c.set_pause(true, true, None, None); // not in a pausable state
    assert_eq!(MachineCom::STATE_OPERATIONAL, c.get_state());
    c._state.set(MachineCom::STATE_CANCELLING);
    c.cancel_print(None, false, None, None, false); // already cancelling
    c._state.set(MachineCom::STATE_PRINTING);
    c._currentFile.set(Some(Arc::new(
        StreamingGcodeFileInformation::new(&temp_file(b""), "l", "/r", None).unwrap(),
    )));
    c.set_pause(true, true, None, None); // streaming
    assert_eq!(MachineCom::STATE_PRINTING, c.get_state());
    c._currentFile.set(None);
    c._state.set(MachineCom::STATE_NONE);
}

#[test]
fn ours_start_file_transfer_not_operational() {
    let (c, _) = comm();
    assert_eq!(
        Ok(None),
        c.start_file_transfer("p", "f.gcode", None, false, None)
    );
}

#[test]
fn ours_preparation_done_without_timer_pops_the_user_and_returns() {
    let (c, _) = comm();
    c._action_users.with_mut(|d| {
        d.insert("cancel", Some("u".to_string()));
        d.insert("pause", Some("v".to_string()));
    });
    c._cancel_preparation_done(true, None);
    c._pause_preparation_done(true, false, None);
    assert!(c._action_users.with(|d| d.is_empty()));
}

#[test]
fn ours_preparation_failed_logs_and_clears_the_record_flag() {
    let (c, rec) = comm();
    c._record_cancel_data.set(true);
    c._cancel_preparation_failed(); // no timer: returns after the log
    assert!(!c._record_cancel_data.get());
    c._record_pause_data.set(true);
    c._pause_preparation_failed();
    assert!(!c._record_pause_data.get());
    let logs = rec.logs.lock().unwrap();
    assert_eq!(
        "Did not receive parseable position data from printer within 10.0s, continuing without it",
        logs[0]
    );
    assert_eq!(2, logs.len());
}

#[test]
fn ours_file_position() {
    let (c, rec) = comm();
    assert_eq!(None, c.get_file_position());
    c._record_file_position(); // no file: nothing
    assert!(rec.positions.lock().unwrap().is_empty());
    let f = PrintingSdFileInformation::new("a.gco", Some(10), None);
    f.set_pos(4);
    c._currentFile.set(Some(Arc::new(f)));
    assert_eq!(
        Some(FilePosition {
            origin: "printer",
            filename: "a.gco".to_string(),
            pos: 4
        }),
        c.get_file_position()
    );
    c._record_file_position();
    assert_eq!(
        vec![("printer".to_string(), "a.gco".to_string(), Some(4))],
        *rec.positions.lock().unwrap()
    );
}

#[test]
fn ours_set_temperature_offset() {
    let (c, _) = comm();
    c.set_temperature_offset([("tool0".to_string(), 5.0), ("bed".to_string(), -2.0)]);
    c.set_temperature_offset([("tool0".to_string(), 6.0)]);
    assert_eq!(Some(&6.0), c.get_offsets().get("tool0"));
    assert_eq!(Some(&-2.0), c.get_offsets().get("bed"));
}

// ---- _processTemperatures

#[test]
fn ours_process_temperatures() {
    let (c, _) = comm();
    c._process_temperatures("ok T:21.3 /0.0 B:22.1 /60.0 C:30 /0 X:5");
    assert_eq!(vec![(0, (Some(21.3), Some(0.0)))], c.get_temp());
    assert_eq!((Some(22.1), Some(60.0)), c.get_bed_temp());
    assert_eq!(
        (Some(30.0), Some(0.0)),
        c.last_temperature.with(|t| t.chamber())
    );
}

/// The custom temperatures are recorded in the order the line gave them (Python's dict order).
#[test]
fn ours_process_temperatures_custom_in_line_order() {
    let (c, _) = comm();
    c._process_temperatures("T:20 /0 Z:1 /0 A:2 /0 M:3 /0");
    assert_eq!(
        vec!["Z", "A", "M"],
        c.last_temperature
            .with(|t| t.custom().into_iter().map(|(k, _)| k).collect::<Vec<_>>())
    );
    let (_, parsed) = parse_temperature_line("T:20 Z:1 A:2 B:3", 0);
    // `T` becomes `T0` at the end (`result["T0"] = result["T"]; del result["T"]`)
    assert_eq!(
        vec!["Z", "A", "B", "T0"],
        parsed.keys().map(|k| k.as_str()).collect::<Vec<_>>()
    );
}

#[test]
fn ours_process_temperatures_tools_and_current_tool() {
    let (c, _) = comm();
    c._process_temperatures("T0:20 /0 T1:30 /210");
    assert_eq!(
        vec![(0, (Some(20.0), Some(0.0))), (1, (Some(30.0), Some(210.0)))],
        c.get_temp()
    );
    // current tool 1: a bare `T:` is tool 1's
    c._currentTool.set(1);
    c._process_temperatures("T:40 /220");
    assert_eq!(
        vec![(0, (Some(20.0), Some(0.0))), (1, (Some(40.0), Some(220.0)))],
        c.get_temp()
    );
}

#[test]
fn ours_process_temperatures_chamber_needs_support_or_profile() {
    // Profile says heatedChamber is true; with a profile that says false and no capability the
    // chamber is not set: the same code with another manager
    let no_chamber = PrinterProfileManager::with_current(
        serde_json::json!({"extruder": {"count": 1, "sharedNozzle": true}, "heatedChamber": false}),
    );
    let c = MachineCom::new(no_chamber.get_current_or_default(), None, None, None);
    c._process_temperatures("T0:20 /0 C:30 /0");
    assert_eq!((None, None), c.last_temperature.with(|t| t.chamber()));
    // shared nozzle: T0's value is every tool's up to the profile's count
    assert_eq!(vec![(0, (Some(20.0), Some(0.0)))], c.get_temp());
}

#[test]
fn ours_py_float_repr() {
    for (x, s) in [
        (10.0, "10.0"),
        (0.5, "0.5"),
        (0.0, "0.0"),
        (-1.25, "-1.25"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (1e16, "1e+16"),
        (1e15, "1000000000000000.0"),
        (123456.789, "123456.789"),
        (1.5e-7, "1.5e-07"),
    ] {
        assert_eq!(s, py_float_repr(x));
    }
}
