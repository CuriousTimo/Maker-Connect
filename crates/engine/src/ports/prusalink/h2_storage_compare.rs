//! Section H2 (#255), FolderStorage, proved by running PrusaLink: `identical_to_prusalink` runs
//! the same folders and operations through `driver_h2_storage.py` (PrusaLink's own
//! `printer_adapter/filesystem/storage.py`, `171148ce`, `BLACKLISTED_PATHS` patched as
//! `tests/test_storage.py` patches it) and through ours (`storage.rs`), and compares per
//! operation the result or the error, the signals and the storage's data; and the blacklist
//! functions on their own.
//!
//! **Not covered:** the controller's pass-through signals (`storage_controller.py`: its unit
//! tests); the order of several signals of one update (a set's order: one directory is
//! configured, so one signal at most); `FilesystemStorage` (not made by PrusaLink).

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::blinker::Receiver;
use super::link_print_stats::path_error;
use super::model::Model;
use super::storage::{
    FolderStorage, filter_blacklisted_names, filter_blacklisted_paths, is_name_blacklisted,
    is_path_blacklisted,
};
use crate::ports::prusalink::python;

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn state(storage: &FolderStorage) -> Value {
    let data = storage.data.lock().unwrap();
    let mut configured: Vec<_> = data.configured_storage.iter().cloned().collect();
    configured.sort();
    let mut attached: Vec<_> = data.attached_set.iter().cloned().collect();
    attached.sort();
    json!({"blacklisted_paths": data.blacklisted_paths,
           "blacklisted_names": data.blacklisted_names,
           "configured_storage": configured, "attached_set": attached})
}

fn run(case: &Value) -> Value {
    let root = case["root"].as_str().unwrap();
    let directory = case["directory"].as_str().unwrap().replace("ROOT", root);
    let model = Arc::new(Mutex::new(Model::new()));
    let storage =
        match FolderStorage::with_blacklist(model, &directory, &strings(&case["blacklist"])) {
            Ok(storage) => storage,
            Err(err) => {
                return json!([[
                    [err.class_name(), err.message().replace(root, "ROOT")],
                    [],
                    null
                ]]);
            }
        };
    let log = Arc::new(Mutex::new(Vec::<Value>::new()));
    let attached: Arc<Receiver<String>> = {
        let log = log.clone();
        Arc::new(move |path: &String| log.lock().unwrap().push(json!(["attached", path])))
    };
    let detached: Arc<Receiver<String>> = {
        let log = log.clone();
        Arc::new(move |path: &String| log.lock().unwrap().push(json!(["detached", path])))
    };
    storage.attached_signal.connect(&attached, false);
    storage.detached_signal.connect(&detached, false);
    let first = json!([null, [], state(&storage)])
        .to_string()
        .replace(root, "ROOT");
    let mut steps = vec![serde_json::from_str::<Value>(&first).unwrap()];
    for op in case["ops"].as_array().unwrap() {
        let path = op.get(1).map(|p| format!("{root}/{}", p.as_str().unwrap()));
        let path = path.as_deref().unwrap_or_default();
        let io = |r: std::io::Result<()>| {
            r.err().map(|e| {
                let e = path_error(e, path);
                json!([e.class_name(), e.message()])
            })
        };
        let result = match op[0].as_str().unwrap() {
            "update" => {
                storage.update_storage();
                None
            }
            "rmdir" => io(std::fs::remove_dir(path)),
            "file" => io(std::fs::write(path, "")),
            "remove" => io(std::fs::remove_file(path)),
            "chmod" => {
                use std::os::unix::fs::PermissionsExt;
                let mode = u32::from_str_radix(op[2].as_str().unwrap(), 8).unwrap();
                io(std::fs::set_permissions(
                    path,
                    std::fs::Permissions::from_mode(mode),
                ))
            }
            "exists" => Some(json!(std::path::Path::new(path).is_dir())),
            other => panic!("{other}"),
        };
        let log = std::mem::take(&mut *log.lock().unwrap());
        let step = json!([result, log, state(&storage)])
            .to_string()
            .replace(root, "ROOT");
        steps.push(serde_json::from_str(&step).unwrap());
    }
    Value::Array(steps)
}

fn cases(root: &str) -> Vec<Value> {
    let mut cases = vec![];
    let mut add = |n: usize, directory: &str, blacklist: Value, ops: Value| {
        let root = format!("{root}/{n}");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        cases.push(
            json!({"root": root, "directory": directory, "blacklist": blacklist,
                          "ops": ops}),
        );
    };
    let none = json!(["/dev", "/sys", "/proc"]);
    // attached at the first update, then nothing; detached when gone, made again by
    // ensure_directory at the next update
    add(
        0,
        "ROOT/PrusaLink gcodes",
        none.clone(),
        json!([
            ["exists", "PrusaLink gcodes"],
            ["update"],
            ["update"],
            ["rmdir", "PrusaLink gcodes"],
            ["update"],
            ["exists", "PrusaLink gcodes"],
            ["update"]
        ]),
    );
    // nested, made at once; paths cleaned (doubled and trailing slashes, dots)
    add(
        1,
        "ROOT//a/./b/",
        none.clone(),
        json!([["update"], ["exists", "a/b"]]),
    );
    // a file in the way: ensure_directory leaves it, dir_belongs takes a readable file
    add(
        2,
        "ROOT/f",
        none.clone(),
        json!([
            ["update"],
            ["rmdir", "f"],
            ["file", "f"],
            ["update"],
            ["update"]
        ]),
    );
    // a path under a blacklisted one; a blacklisted name; a name that only starts like one
    add(
        3,
        "ROOT/x",
        json!([format!("{root}/3")]),
        json!([["update"], ["exists", "x"]]),
    );
    add(
        4,
        "ROOT/SD Card",
        none.clone(),
        json!([["update"], ["exists", "SD Card"]]),
    );
    add(5, "ROOT/SD Cards", none.clone(), json!([["update"]]));
    add(
        6,
        "ROOT/x",
        json!([format!("{root}/6/x/")]),
        json!([["update"]]),
    );
    // the folder unreadable, then readable again
    add(
        7,
        "ROOT/d",
        none.clone(),
        json!([
            ["update"],
            ["chmod", "d", "300"],
            ["update"],
            ["chmod", "d", "700"],
            ["update"]
        ]),
    );
    // a parent that cannot be written: ensure_directory raises in __init__
    add(8, "ROOT/ro/d", none.clone(), json!([]));
    cases
}

#[test]
fn identical_to_prusalink() {
    let base = std::env::temp_dir().join(format!("h2-storage-{}", std::process::id()));
    let base = base.to_string_lossy().into_owned();
    let ours = cases(&format!("{base}-rs"));
    let theirs_cases = cases(&format!("{base}-py"));
    // case 8: a parent without write permission, on both sides
    for b in ["rs", "py"] {
        use std::os::unix::fs::PermissionsExt;
        let ro = format!("{base}-{b}/8/ro");
        std::fs::create_dir_all(&ro).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o500)).unwrap();
    }
    let statics: Vec<(String, Vec<String>)> = vec![
        ("/tmp/a".into(), vec!["/tmp".into()]),
        ("/tmpx".into(), vec!["/tmp".into()]),
        ("/home/SD Card".into(), vec!["SD Card".into()]),
        ("/home/SD Card/".into(), vec!["SD Card".into()]),
        ("SD Card".into(), vec!["SD Card".into()]),
        ("/".into(), vec!["".into()]),
        ("".into(), vec!["".into()]),
        ("/a//b".into(), vec!["b".into(), "/a".into()]),
        ("/a".into(), vec![]),
    ];
    let Some(theirs) = python::run(
        include_str!("driver_h2_storage.py"),
        &json!({"cases": theirs_cases, "statics": statics}),
    ) else {
        return;
    };
    for (number, (case, their)) in ours.iter().zip(theirs[0].as_array().unwrap()).enumerate() {
        assert_eq!(their, &run(case), "case {number}: {case}");
    }
    for ((candidate, black_list), their) in statics.iter().zip(theirs[1].as_array().unwrap()) {
        let with_x = [candidate.clone(), format!("{candidate}/x")];
        let in_a = [candidate.clone(), format!("/a/{candidate}")];
        let our = json!([
            is_path_blacklisted(candidate, black_list),
            is_name_blacklisted(candidate, black_list),
            filter_blacklisted_paths(&with_x, black_list),
            filter_blacklisted_names(&in_a, black_list)
        ]);
        assert_eq!(their, &our, "{candidate:?} {black_list:?}");
    }
    for b in ["rs", "py"] {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            format!("{base}-{b}/8/ro"),
            std::fs::Permissions::from_mode(0o700),
        );
        let _ = std::fs::remove_dir_all(format!("{base}-{b}"));
    }
}
