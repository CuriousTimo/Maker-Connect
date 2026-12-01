//! PrusaLink's `tests/test_storage.py` (`171148ce`), the tests of `Storage`, `FolderStorage`
//! and `StorageController`. The `allow_tmp` fixture's `BLACKLISTED_PATHS = ["/dev"]` is
//! [`FolderStorage::with_blacklist`] (difference 2).
//!
//! **Not covered:** the `FilesystemStorage` tests (module doc); `test_dir_belongs`' patched
//! `os.access`; `test_calls_are_passed_to_parts` and `test_signals_are_connected` (they check a
//! mock's calls; the pass-through is checked with the real parts).

use std::sync::atomic::{AtomicUsize, Ordering};

use fancy_regex::Regex;

use super::*;
use crate::ports::prusalink::instruction::Instruction;
use crate::ports::prusalink::serial_parser::Handler;

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("storage-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The `folder` fixture (`:31-36`): over a directory which does not exist yet
fn folder(name: &str) -> (FolderStorage, String) {
    let directory = temp(name).join("gcodes").to_string_lossy().into_owned();
    let storage = FolderStorage::with_blacklist(
        Arc::new(Mutex::new(Model::new())),
        &directory,
        &list(&["/dev"]),
    )
    .unwrap();
    (storage, directory)
}

fn collect(signal: &Signal<String>) -> (Arc<Mutex<Vec<String>>>, Arc<Receiver<String>>) {
    let paths = Arc::new(Mutex::new(vec![]));
    let into = paths.clone();
    let receiver: Arc<Receiver<String>> =
        Arc::new(move |path: &String| into.lock().unwrap().push(path.clone()));
    signal.connect(&receiver, false);
    (paths, receiver)
}

// --- blacklists ---

/// Everything below a blacklisted path is blacklisted (`:48-53`)
#[test]
fn test_blacklisted_paths() {
    assert!(is_path_blacklisted("/dev/sda1", &list(&["/dev", "/sys"])));
    assert!(!is_path_blacklisted("/mnt/usb", &list(&["/dev", "/sys"])));
    assert_eq!(
        filter_blacklisted_paths(&list(&["/dev/a", "/mnt/b"]), &list(&["/dev"])),
        list(&["/mnt/b"])
    );
}

/// The last part of the path is compared with the names (`:56-59`)
#[test]
fn test_blacklisted_names() {
    assert!(is_name_blacklisted("/mnt/SD Card/", &list(&["SD Card"])));
    assert!(!is_name_blacklisted("/mnt/usb", &list(&["SD Card"])));
}

/// Storage named like the SD card is filtered out (`:62-65`)
#[test]
fn test_filter_blacklisted_names() {
    assert_eq!(
        filter_blacklisted_names(&list(&["/mnt/SD Card", "/mnt/usb"]), &list(&["SD Card"])),
        list(&["/mnt/usb"])
    );
}

// --- folder storage ---

/// The configured directory is made on the start (`:70-73`)
#[test]
fn test_folder_is_created() {
    let (storage, directory) = folder("created");
    assert!(std::path::Path::new(&directory).is_dir());
    assert_eq!(
        storage.data.lock().unwrap().configured_storage,
        HashSet::from([directory])
    );
}

/// The signals follow what appears and disappears (`:76-91`)
#[test]
fn test_folder_attached_and_detached() {
    let (storage, directory) = folder("attached");
    let (attached, _a) = collect(&storage.attached_signal);
    let (detached, _d) = collect(&storage.detached_signal);
    storage.update_storage();
    assert_eq!(*attached.lock().unwrap(), vec![directory.clone()]);
    storage.update_storage();
    assert_eq!(attached.lock().unwrap().len(), 1); // nothing new
    assert_eq!(
        storage.data.lock().unwrap().attached_set,
        HashSet::from([directory.clone()])
    );

    storage.update_storage_with(&|_| Err(PyErr::Other("OSError", String::new())), &|_| false);
    assert_eq!(*detached.lock().unwrap(), vec![directory]);
    assert!(storage.data.lock().unwrap().attached_set.is_empty());
}

/// Only existing readable directories are tracked (`:94-99`)
#[test]
fn test_dir_belongs() {
    let dir = temp("belongs");
    assert!(dir_belongs(dir.to_str().unwrap()));
    assert!(!dir_belongs(dir.join("missing").to_str().unwrap()));
}

/// The folder data are in the model (`:102-104`)
#[test]
fn test_folder_data_object() {
    let (storage, _) = folder("data");
    assert!(Arc::ptr_eq(
        &storage.get_data_object().unwrap(),
        &storage.data
    ));
}

/// The configured folder in a blacklisted place is not tracked (`:107-113`)
#[test]
fn test_blacklisted_folder_is_ignored() {
    let storage = FolderStorage::with_blacklist(
        Arc::new(Mutex::new(Model::new())),
        "/dev/gcodes",
        &list(&["/dev"]),
    )
    .unwrap();
    assert!(storage.data.lock().unwrap().configured_storage.is_empty());
}

// --- controller ---

struct NoQueue;

impl SerialQueue for NoQueue {
    fn enqueue_one(&self, _: Arc<Instruction>, _: bool) {}
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {}
}

struct NoParser;

impl Parser for NoParser {
    fn add_decoupled_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
    fn remove_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
}

/// The `controller` fixture (`:170-178`), over real parts.
fn controller() -> Arc<StorageController> {
    let model = Arc::new(Mutex::new(Model::new()));
    let sd_card = SDCard::new(Arc::new(NoQueue), Arc::new(NoParser), model.clone()).unwrap();
    let directory = temp("controller").join("gcodes");
    let folder = Arc::new(
        FolderStorage::with_blacklist(model.clone(), directory.to_str().unwrap(), &list(&["/dev"]))
            .unwrap(),
    );
    StorageController::with_parts(model, sd_card, folder).unwrap()
}

/// Signals of the parts are forwarded (`:181-202`)
#[test]
fn test_signals_are_passed_through() {
    let c = controller();
    let got = Arc::new(AtomicUsize::new(0));
    let count = |got: &Arc<AtomicUsize>| {
        let got = got.clone();
        move || {
            got.fetch_add(1, Ordering::SeqCst);
        }
    };
    let (folder_attached, _r1) = collect(&c.folder_attached_signal);
    let (folder_detached, _r2) = collect(&c.folder_detached_signal);
    let (menu, _r3) = collect(&c.menu_found_signal);
    let tick = count(&got);
    let sd_detached: Arc<Receiver<()>> = Arc::new(move |_| tick());
    c.sd_detached_signal.connect(&sd_detached, false);
    let trees = Arc::new(Mutex::new(vec![]));
    let into = trees.clone();
    let tree_updated: Arc<Receiver<Option<File>>> =
        Arc::new(move |tree: &Option<File>| into.lock().unwrap().push(tree.is_some()));
    c.sd_tree_updated_signal.connect(&tree_updated, false);

    c.folder_storage.attached_signal.send(&"/a".to_owned());
    c.folder_storage.detached_signal.send(&"/a".to_owned());
    c.sd_card.sd_detached_signal.send(&());
    c.sd_card.tree_updated_signal.send(&None);
    c.sd_card.menu_found_signal.send(&"MENU".to_owned());

    assert_eq!(*folder_attached.lock().unwrap(), vec!["/a"]);
    assert_eq!(*folder_detached.lock().unwrap(), vec!["/a"]);
    assert_eq!(got.load(Ordering::SeqCst), 1);
    assert_eq!(*trees.lock().unwrap(), vec![false]);
    assert_eq!(*menu.lock().unwrap(), vec!["MENU"]);
}
