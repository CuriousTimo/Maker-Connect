//! PrusaLink's `tests/test_sdk_printer.py`, the `CommandHandler` tests of
//! `tests/test_sdk_augmentation.py` and `test_file_to_dict_legacy` of `tests/test_file_tree.py`
//! (`171148ce`). The SDK printer is the port's own.
//!
//! **Not covered:** `test_start_and_stop_threads` (it replaces the threads with mocks),
//! `test_loop_sets_thread_name` (`prctl_name()`), and the snapshot part of
//! `test_download_and_snapshot_loops` (difference 3). The tests that patch `FDMMetaData` with `{"layer_height": "0.2"}` check the
//! merge with the real metadata of the name here (a name gives none of it).

use std::sync::atomic::AtomicUsize;

use maker_connect_sdk::consts::{PrinterType, StorageType};
use maker_connect_sdk::models::LoopObject;

use super::*;
use crate::ports::prusalink::consts::SD_STORAGE_NAME;
use crate::ports::prusalink::helpers::SerialQueue;
use crate::ports::prusalink::instruction::Instruction;
use crate::ports::prusalink::sd_card::{add_directory, add_file};

struct NoQueue;

impl SerialQueue for NoQueue {
    fn enqueue_one(&self, _: Arc<Instruction>, _: bool) {}
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {}
}

/// `sd_tree()` (`:20-26`): A tree of the SD card with a file and a folder with a file
fn sd_tree() -> File {
    let root = File::new(SD_STORAGE_NAME, true, None, Map::new());
    let at = |path: &str| PurePath::new(path);
    add_file(
        &root,
        &at("/"),
        "a.gcode",
        "A~1.GCO",
        vec![("size", json!(5))],
    )
    .unwrap();
    add_directory(&root, &at("/"), "folder", "FOLDER~1", vec![]).unwrap();
    add_file(
        &root,
        &at("/folder"),
        "b.gcode",
        "B~1.GCO",
        vec![("size", json!(7))],
    )
    .unwrap();
    root
}

/// The `printer` fixture (`:29-38`): `CommandHandler` patched, so not started.
fn printer() -> Arc<MyPrinter> {
    let sdk = Printer::new(
        Some(PrinterType::I3Mk3S),
        Some("CZPX1234X567XK89012"),
        None,
        true,
    )
    .unwrap();
    // events reach the queue only with a token (the SDK's `event_cb`, `__init__.py:319-321`)
    sdk.set_connection("http://server:8000", "token");
    MyPrinter::new(
        sdk,
        Keepalive::new(Arc::new(NoQueue)),
        Arc::new(Mutex::new(Model::new())),
        false,
    )
    .unwrap()
}

fn attach(printer: &MyPrinter, tree: File, storage_type: StorageType) {
    printer
        .printer
        .fs
        .attach(SD_STORAGE_NAME, tree, "", false, storage_type, None)
        .unwrap();
}

/// A command with these kwargs, as `MagicMock(kwargs=...)`.
fn caller(_printer: &MyPrinter, kwargs: Option<Value>) -> Command {
    // `MagicMock(kwargs=...)`: a new command each time, as the source's tests make one
    let command = Command::new(Arc::new(|_, _, _, _, _| {}));
    let name = "SEND_FILE_INFO";
    if command.check_state(1, name) {
        command.accept(1, name, None, kwargs, false);
    }
    command
}

/// Info has the diameter, storages without files and the version (`:41-54`)
#[test]
fn test_get_info() {
    let printer = printer();
    printer.set_nozzle_diameter(Some(0.4));
    attach(&printer, sd_tree(), StorageType::SdCard);
    let info = printer.get_info().unwrap().kwargs;
    assert_eq!(info["nozzle_diameter"], 0.4);
    assert!(!info.contains_key("files"));
    assert_eq!(
        info["storages"],
        json!(printer.printer.fs.storages().unwrap())
    );
    assert_eq!(
        info["storages"][0]["mountpoint"],
        format!("/{SD_STORAGE_NAME}")
    );
    assert_eq!(info["storages"][0]["type"], StorageType::SdCard.value());
    assert_eq!(info["prusalink"], PRUSALINK_VERSION);
    assert_eq!(info["prusa_link"], PRUSALINK_VERSION);
}

/// A file path is needed (`:76-80`)
#[test]
fn test_file_info_requires_kwargs() {
    let printer = printer();
    let error = printer.get_file_info(&caller(&printer, None)).unwrap_err();
    assert!(matches!(error, HandlerError::Failed(text) if text.starts_with("ValueError")));
}

/// SD card files are described by the tree and by their names (`:83-96`)
#[test]
fn test_file_info_on_sd_file() {
    let printer = printer();
    attach(&printer, sd_tree(), StorageType::Local);
    let data = printer
        .get_file_info(&caller(&printer, Some(json!({"path": "/SD Card/a.gcode"}))))
        .unwrap();
    assert_eq!(data.source, Source::Connect);
    assert_eq!(data.event, Some(Event::FileInfo));
    assert_eq!(data.kwargs["path"], "/SD Card/a.gcode");
    assert_eq!(data.kwargs["size"], 5);
    assert!(!data.kwargs.contains_key("children"));
}

/// An SD card folder lists its direct children, without their children (`:99-115`)
#[test]
fn test_file_info_on_sd_folder() {
    let printer = printer();
    attach(&printer, sd_tree(), StorageType::Local);
    for path in ["/SD Card", "/SD Card/folder"] {
        let data = printer
            .get_file_info(&caller(&printer, Some(json!({"path": path}))))
            .unwrap();
        assert_eq!(data.source, Source::Connect);
        assert_eq!(data.event, Some(Event::FileInfo));
        assert_eq!(data.kwargs["path"], path);
    }
    let root = printer
        .get_file_info(&caller(&printer, Some(json!({"path": "/SD Card"}))))
        .unwrap();
    let names: std::collections::HashSet<String> = root.kwargs["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|child| child["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        ["a.gcode", "folder"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    );
    assert!(
        root.kwargs["children"]
            .as_array()
            .unwrap()
            .iter()
            .all(|child| child.get("children").is_none())
    );
    let folder = printer
        .get_file_info(&caller(&printer, Some(json!({"path": "/SD Card/folder"}))))
        .unwrap();
    assert_eq!(folder.kwargs["children"][0]["name"], "b.gcode");
    assert_eq!(folder.kwargs["children"].as_array().unwrap().len(), 1);
}

/// The exact reason is passed on, not wrapped into another error (`:118-129`)
#[test]
fn test_file_info_on_missing_sd_path() {
    for (path, reason) in [
        ("/SD Card/missing.gcode", "File not found"),
        ("/SD Card/folder/missing.gcode", "File not found"),
        ("/SD Card/../etc", "Forbidden path"),
    ] {
        let printer = printer();
        attach(&printer, sd_tree(), StorageType::Local);
        let error = printer
            .get_file_info(&caller(&printer, Some(json!({"path": path}))))
            .unwrap_err();
        assert_eq!(error, HandlerError::Rejected(reason.to_owned()), "{path}");
    }
}

/// Metadata, data of the file and the event are merged (`:141-151`)
#[test]
fn test_from_path() {
    let mut info = Map::new();
    info.insert("size".to_owned(), json!(5));
    let data = MyPrinter::from_path(&PurePath::new("/SD Card/a.gcode"), Some(info)).unwrap();
    assert_eq!(data.source, Source::Connect);
    assert_eq!(data.kwargs["path"], "/SD Card/a.gcode");
    assert_eq!(data.kwargs["size"], 5);
}

/// The data from the SDK filesystem are optional (`:154-159`)
#[test]
fn test_from_path_without_info() {
    let data = MyPrinter::from_path(&PurePath::new("/SD Card/missing.gcode"), None).unwrap();
    assert!(!data.kwargs.contains_key("size"));
}

/// An exception in the handler does not end the loop (`:202-221`)
#[test]
fn test_inotify_loop_survives_errors() {
    let printer = printer();
    printer.set_inotify_running(true);
    let calls = AtomicUsize::new(0);
    let sleeps = Mutex::new(vec![]);
    printer.inotify_loop_with(
        &|| {
            if calls.load(Ordering::SeqCst) > 0 {
                printer.set_inotify_running(false);
                return Ok(());
            }
            calls.fetch_add(1, Ordering::SeqCst);
            Err("boom".to_owned())
        },
        &|seconds| sleeps.lock().unwrap().push(seconds),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(*sleeps.lock().unwrap(), vec![0.2]);
}

/// The printer type has the configuration name (`:236-240`)
#[test]
fn test_type_string() {
    let printer = printer();
    assert_eq!(printer.type_string(), Ok(Some("MK3S")));
}

fn events(printer: &MyPrinter) -> Vec<Value> {
    let mut out = vec![];
    while let Some(item) = printer.printer.queue.get(0.0) {
        if let LoopObject::Event(event) = item {
            out.push(event.to_payload());
        }
    }
    out
}

/// The SDK answers from the new tree, then Connect is told to rescan (`:243-257`)
#[test]
fn test_replace_sd_tree() {
    let printer = printer();
    attach(&printer, sd_tree(), StorageType::Local);
    events(&printer);
    let new_tree = File::new(SD_STORAGE_NAME, true, None, Map::new());
    add_file(
        &new_tree,
        &PurePath::new("/"),
        "new.gcode",
        "NEW~1.GCO",
        vec![("size", json!(1))],
    )
    .unwrap();
    printer.replace_sd_tree(SD_STORAGE_NAME, &new_tree).unwrap();
    let sent = events(&printer);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["event"], "FILE_CHANGED");
    assert_eq!(sent[0]["source"], "WUI");
    assert_eq!(sent[0]["data"]["new_path"], "/SD Card");
    assert_eq!(sent[0]["data"]["rescan"], true);
    let info = printer.printer.fs.file_info("/SD Card").unwrap();
    assert_eq!(info["children"][0]["name"], "new.gcode");
}

/// Nothing changed, so Connect is left alone (`:260-266`)
#[test]
fn test_replace_sd_tree_with_the_same_tree() {
    let printer = printer();
    let tree = sd_tree();
    attach(&printer, tree.clone(), StorageType::Local);
    events(&printer);
    printer.replace_sd_tree(SD_STORAGE_NAME, &tree).unwrap();
    assert!(events(&printer).is_empty());
}

/// No card attached, nothing to replace (`:269-274`)
#[test]
fn test_replace_sd_tree_without_card() {
    let printer = printer();
    printer
        .replace_sd_tree(SD_STORAGE_NAME, &sd_tree())
        .unwrap();
    assert!(events(&printer).is_empty());
    assert!(printer.printer.fs.storages().unwrap().is_empty());
}

/// A repeated listing of an unchanged card is not worth a rescan (`:277-284`)
#[test]
fn test_replace_sd_tree_with_the_same_content() {
    let printer = printer();
    attach(&printer, sd_tree(), StorageType::Local);
    events(&printer);
    let new_tree = sd_tree();
    printer.replace_sd_tree(SD_STORAGE_NAME, &new_tree).unwrap();
    assert!(events(&printer).is_empty());
    assert!(
        printer.printer.fs.storage_dict()[SD_STORAGE_NAME]
            .tree()
            .ptr_eq(&new_tree)
    );
}

// --- test_sdk_augmentation.py: CommandHandler ---

/// The command is called as long as the event is set (`:55-67`)
#[test]
fn test_command_handler_runs_commands() {
    let sdk = Printer::new(Some(PrinterType::I3Mk3S), Some("SN"), Some("FP"), true).unwrap();
    let called = Arc::new(AtomicUsize::new(0));
    let count = called.clone();
    let handler: SdkHandler = Arc::new(move |_: &Command| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(Finish::new(Source::Connect))
    });
    sdk.set_handler(consts::Command::SendInfo, handler);
    let command_handler = CommandHandler::new(&sdk).unwrap();
    if sdk.command.check_state(1, "SEND_INFO") {
        sdk.command.accept(1, "SEND_INFO", None, None, false);
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while called.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    command_handler.stop();
    command_handler.command_thread.join(Some(2.0)).unwrap();
    assert_eq!(called.load(Ordering::SeqCst), 1);
    assert!(!command_handler.command_thread.is_alive());
}

/// Without the event, nothing is called (`:70-77`)
#[test]
fn test_command_handler_waits_for_event() {
    let sdk = Printer::new(Some(PrinterType::I3Mk3S), Some("SN"), Some("FP"), true).unwrap();
    let command_handler = CommandHandler::new(&sdk).unwrap();
    command_handler.stop();
    command_handler.command_thread.join(Some(2.0)).unwrap();
    assert!(!command_handler.running());
}

// --- test_file_tree.py ---

/// The whole tree is described, folders are DIR and files are FILE (`test_file_tree.py:21-33`)
#[test]
fn test_file_to_dict_legacy() {
    let root = File::new("storage", true, None, Map::new());
    let a = root.add("a.gcode", false).unwrap();
    a.set_attrs(Map::from_iter([("size".to_owned(), json!(3))]));
    let folder = root.add("folder", true).unwrap();
    let b = folder.add("b.gcode", false).unwrap();
    b.set_attrs(Map::from_iter([("size".to_owned(), json!(4))]));
    assert_eq!(
        Value::Object(file_to_dict_legacy(&root)),
        json!({
            "type": "DIR",
            "name": "storage",
            "size": 7,
            "children": [
                {"type": "FILE", "name": "a.gcode", "size": 3},
                {"type": "DIR", "name": "folder", "size": 4, "children": [
                    {"type": "FILE", "name": "b.gcode", "size": 4},
                ]},
            ],
        })
    );
}

/// The connection is configured from the settings (`:57-73`)
#[test]
fn test_connection_from_settings() {
    let printer = printer();
    let dir = std::env::temp_dir().join(format!("my-printer-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("prusa_printer_settings.ini");
    std::fs::write(
        &path,
        "[service::connect]\nhostname = connect.example.com\ntls = True\nport = 0\n\
         token = token\n\n[service::local]\napi_key = key\n",
    )
    .unwrap();
    let settings = super::super::config::Settings::new(&path).unwrap();
    let errors = Mutex::new(vec![]);
    printer
        .connection_from_settings(&settings, &|use_connect| {
            errors.lock().unwrap().push(use_connect)
        })
        .unwrap();
    assert_eq!(
        printer.printer.get_connection_details().0.as_deref(),
        Some("https://connect.example.com")
    );
    assert_eq!(printer.printer.attrs().token.as_deref(), Some("token"));
    assert_eq!(printer.printer.attrs().api_key.as_deref(), Some("key"));
    assert_eq!(
        printer.keepalive.mode(),
        super::super::keepalive::KeepaliveMode::Pc
    );
    assert_eq!(*errors.lock().unwrap(), vec![true]);
    let _ = std::fs::remove_dir_all(&dir);
}
