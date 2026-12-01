//! PrusaLink's `printer_adapter/filesystem/storage.py` and `storage_controller.py`
//! (`reference/Prusa-Link`, `171148ce`): the storage tracking and its controller (#255, section
//! H2, "minimal", plan Q3).
//!
//! **Differences:**
//! 1. `Storage(ThreadedUpdatable)` with its abstract `get_storage` and `get_data_object` is
//!    [`FolderStorage`], its one subclass the controller makes; the base's static methods are
//!    functions ([`is_path_blacklisted`], ...).
//! 2. `BLACKLISTED_PATHS` (`:46`) is a parameter of [`FolderStorage::with_blacklist`]:
//!    PrusaLink's tests patch it (its `/tmp` holds the tests' folders).
//! 3. A signal's receiver gets the keyword arguments: the `path`, the `files`, the `tree`, the
//!    `menu_sfn`, or `()`.
//! 4. The model is the printer module's [`Shared`] [`Model`]; the controller's receivers hold it
//!    weakly (`state_manager.rs`, difference 7).
//! 5. A set (`configured_storage`, `attached_set`, the differences) is a `HashSet`; the signals
//!    for several paths go out in its order, which Python leaves undefined too.
//!
//! **Not covered:**
//! - `FilesystemStorage` (`:156-222`, `/etc/mtab` over `epoll`): the controller does not make it
//!   (`storage_controller.py:51-56`, commented out).
//! - logging (`log.debug`, `log.info`, `log.warning`, `log.exception`): kept as comments.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};

use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::files::File;

use super::blinker::{Receiver, Signal};
use super::consts::{BLACKLISTED_NAMES, BLACKLISTED_PATHS, DIR_RESCAN_INTERVAL};
use super::heap::Shared;
use super::helpers::SerialQueue;
use super::model::Model;
use super::module_data_classes::StorageData;
use super::sd_card::SDCard;
use super::state_manager::Parser;
use super::updatable::{ThreadedUpdatable, Update};
use super::util::{ensure_directory, get_clean_path};
use crate::ports::python::py_threading::RuntimeError;

/// `Storage.is_path_blacklisted(candidate, black_list)` (`:105-114`): Returns the blacklist
/// item that caused tha candidate to be flagged
pub fn is_path_blacklisted(candidate: &str, black_list: &[String]) -> bool {
    for blacklisted in black_list {
        if candidate.starts_with(blacklisted.as_str()) {
            // log.warning("Ignoring %s because it's blacklisted by %s", candidate, blacklisted)
            return true;
        }
    }
    false
}

/// `Storage.is_name_blacklisted(candidate, black_list)` (`:116-126`): Returns the blacklist
/// item that caused tha candidate to be flagged
pub fn is_name_blacklisted(candidate: &str, black_list: &[String]) -> bool {
    let clean_candidate = candidate
        .trim_matches('/')
        .split('/')
        .next_back()
        .unwrap_or_default();
    for blacklisted in black_list {
        if clean_candidate == blacklisted {
            // log.warning("Ignoring %s because it's blacklisted by %s", ...)
            return true;
        }
    }
    false
}

/// `Storage.filter_blacklisted_paths(candidate_list, black_list)` (`:85-93`): Filter out
/// anything that is inside of the blacklisted dirs
pub fn filter_blacklisted_paths(candidate_list: &[String], black_list: &[String]) -> Vec<String> {
    candidate_list
        .iter()
        .filter(|candidate| !is_path_blacklisted(candidate, black_list))
        .cloned()
        .collect()
}

/// `Storage.filter_blacklisted_names(candidate_list, black_list)` (`:95-103`): Filter out
/// anything that is named like a blacklisted name
pub fn filter_blacklisted_names(candidate_list: &[String], black_list: &[String]) -> Vec<String> {
    candidate_list
        .iter()
        .filter(|candidate| !is_name_blacklisted(candidate, black_list))
        .cloned()
        .collect()
}

/// `Storage._get_clean_paths(dirty_paths)` (`:128-133`): Cleans a list of paths by converting
/// them to Path objects and back
fn get_clean_paths(dirty_paths: &[String]) -> Vec<String> {
    dirty_paths
        .iter()
        .map(|path| get_clean_path(path))
        .collect()
}

/// `FolderStorage(Storage)` (`:225-279`): Configured directories are reported as storage too,
/// having the fs_type of "directory".
pub struct FolderStorage {
    pub updatable: ThreadedUpdatable,
    pub model: Shared<Model>,
    pub attached_signal: Signal<String>, // kwargs = path: str
    pub detached_signal: Signal<String>, // kwargs = path: str
    pub data: Shared<StorageData>,
}

/// `thread_name = "folder_storage_thread"` (`:245`)
pub const FOLDER_THREAD_NAME: &str = "folder_storage_thread";

impl FolderStorage {
    /// `__init__(model, cfg)` (`:231-243`) with `Storage.__init__(model)` (`:37-63`);
    /// `directory` is `cfg.printer.directory`.
    pub fn new(model: Shared<Model>, directory: &str) -> Result<FolderStorage, PyErr> {
        let black_list: Vec<String> = BLACKLISTED_PATHS.iter().map(|p| (*p).to_owned()).collect();
        FolderStorage::with_blacklist(model, directory, &black_list)
    }

    /// [`FolderStorage::new`] with its `BLACKLISTED_PATHS` (difference 2).
    pub fn with_blacklist(
        model: Shared<Model>,
        directory: &str,
        blacklisted_paths: &[String],
    ) -> Result<FolderStorage, PyErr> {
        // FolderStorage.paths_to_storage = [cfg.printer.directory]
        let paths_to_storage = vec![directory.to_owned()];

        let data = Arc::new(Mutex::new(StorageData {
            blacklisted_paths: vec![],
            blacklisted_names: vec![],
            configured_storage: HashSet::new(),
            attached_set: HashSet::new(),
        }));
        model.lock().unwrap().folder_storage = Some(data.clone());

        // Call this after initializing the data
        // super().__init__(model)
        {
            let mut storage = data.lock().unwrap();
            storage.blacklisted_paths = get_clean_paths(blacklisted_paths);
            storage.blacklisted_names = BLACKLISTED_NAMES.iter().map(|n| (*n).to_owned()).collect();

            let candidate_storage = get_clean_paths(&paths_to_storage);

            // Cannot start with blacklisted paths
            let finalist_storage: Vec<String> =
                filter_blacklisted_paths(&candidate_storage, &storage.blacklisted_paths)
                    .into_iter()
                    .collect::<HashSet<String>>()
                    .into_iter()
                    .collect();

            // Cannot have a blacklisted name
            storage.configured_storage =
                filter_blacklisted_names(&finalist_storage, &storage.blacklisted_names)
                    .into_iter()
                    .collect();

            // log.debug("Configured mounpoints: %s", self.data.configured_storage)

            storage.attached_set = HashSet::new();
        }

        let configured: Vec<String> = data
            .lock()
            .unwrap()
            .configured_storage
            .iter()
            .cloned()
            .collect();
        for directory in configured {
            ensure_directory(&directory, None)?;
        }

        Ok(FolderStorage {
            updatable: ThreadedUpdatable::new(FOLDER_THREAD_NAME),
            model,
            attached_signal: Signal::new(),
            detached_signal: Signal::new(),
            data,
        })
    }

    /// `get_data_object()` (`:248-253`): There need to be two different object for the two
    /// different storage types. This method takes care of that
    pub fn get_data_object(&self) -> Result<Shared<StorageData>, PyErr> {
        let model = self.model.lock().unwrap();
        Model::get(&model.folder_storage, "folder_storage").cloned()
    }

    /// `Storage.update()` (`:65-83`): Synchronizes our data model with the OS, produces signals
    /// for storage we're interested in
    pub fn update_storage(&self) {
        self.update_storage_with(&|directory| ensure_directory(directory, None), &dir_belongs);
    }

    /// [`Self::update_storage`] with `ensure_directory` and `dir_belongs`: PrusaLink's tests
    /// patch them.
    pub fn update_storage_with(
        &self,
        ensure: &dyn Fn(&str) -> Result<(), PyErr>,
        belongs: &dyn Fn(&str) -> bool,
    ) {
        let new_storage_set = self.get_storage(ensure, belongs);

        let (added, removed) = self.get_differences(&new_storage_set);

        for path in added {
            // log.info("Newly attached %s", path)
            self.attached_signal.send(&path);
        }

        for path in removed {
            // log.info("Detached %s", path)
            self.detached_signal.send(&path);
        }

        self.data.lock().unwrap().attached_set = new_storage_set;
    }

    /// `Storage.get_differences(new_storage_set)` (`:135-139`): Retur the added and removed items
    /// from a given set
    pub fn get_differences(&self, new_storage_set: &HashSet<String>) -> (Vec<String>, Vec<String>) {
        let data = self.data.lock().unwrap();
        let removed = data
            .attached_set
            .difference(new_storage_set)
            .cloned()
            .collect();
        let added = new_storage_set
            .difference(&data.attached_set)
            .cloned()
            .collect();
        (added, removed)
    }

    /// `get_storage()` (`:255-270`)
    fn get_storage(
        &self,
        ensure: &dyn Fn(&str) -> Result<(), PyErr>,
        belongs: &dyn Fn(&str) -> bool,
    ) -> HashSet<String> {
        let mut new_directory_set = HashSet::new();
        let configured: Vec<String> = self
            .data
            .lock()
            .unwrap()
            .configured_storage
            .iter()
            .cloned()
            .collect();
        for directory in configured {
            // try to create non-existing ones
            if ensure(&directory).is_err() {
                // log.exception("Cannot create a directory at %s", directory)
            }

            if belongs(&directory) {
                new_directory_set.insert(directory);
            } else {
                // log.warning("Directory %s does not exist or isn't readable.", directory)
            }
        }
        new_directory_set
    }
}

/// `FolderStorage.dir_belongs(directory)` (`:272-279`): Checks if we are interested in tracking
/// a given directory storage
pub fn dir_belongs(directory: &str) -> bool {
    let path = std::path::Path::new(directory);
    let exists = path.exists();
    // os.access(directory, os.R_OK): a directory can be listed, a file opened
    let readable = exists
        && if path.is_dir() {
            std::fs::read_dir(path).is_ok()
        } else {
            std::fs::File::open(path).is_ok()
        };
    exists && readable
}

impl Update for FolderStorage {
    /// `update_interval = DIR_RESCAN_INTERVAL` (`:246`)
    fn update_interval(&self) -> f64 {
        DIR_RESCAN_INTERVAL as f64
    }

    fn update(&self) -> Result<(), PyErr> {
        self.update_storage();
        Ok(())
    }
}

/// `StorageController` (`storage_controller.py:23-111`): Sort of an interface layer between the
/// (once larger) storage system and the rest of the app
pub struct StorageController {
    pub folder_attached_signal: Signal<String>,
    pub folder_detached_signal: Signal<String>,
    pub sd_attached_signal: Signal<Option<File>>,
    pub sd_detached_signal: Signal<()>,
    pub sd_tree_updated_signal: Signal<Option<File>>,
    pub menu_found_signal: Signal<String>,
    pub model: Shared<Model>,
    pub sd_card: Arc<SDCard>,
    pub folder_storage: Arc<FolderStorage>,
    pub sd_tree: Mutex<Option<File>>,
    receivers: Mutex<Vec<Arc<dyn std::any::Any + Send + Sync>>>,
}

impl StorageController {
    /// `__init__(cfg, serial_queue, serial_parser, model)` (`:30-58`); `directory` is
    /// `cfg.printer.directory`.
    pub fn new(
        directory: &str,
        serial_queue: Arc<dyn SerialQueue + Send + Sync>,
        serial_parser: Arc<dyn Parser>,
        model: Shared<Model>,
    ) -> Result<Arc<StorageController>, PyErr> {
        let sd_card = SDCard::new(serial_queue, serial_parser, model.clone())?;
        // self.filesystem_storage = FilesystemStorage(self.model, cfg)
        let folder_storage = Arc::new(FolderStorage::new(model.clone(), directory)?);
        StorageController::with_parts(model, sd_card, folder_storage)
    }

    /// [`StorageController::new`] with its parts made.
    pub fn with_parts(
        model: Shared<Model>,
        sd_card: Arc<SDCard>,
        folder_storage: Arc<FolderStorage>,
    ) -> Result<Arc<StorageController>, PyErr> {
        let controller = Arc::new(StorageController {
            folder_attached_signal: Signal::new(),
            folder_detached_signal: Signal::new(),
            sd_attached_signal: Signal::new(),
            sd_detached_signal: Signal::new(),
            sd_tree_updated_signal: Signal::new(),
            menu_found_signal: Signal::new(),
            model,
            sd_card,
            folder_storage,
            sd_tree: Mutex::new(None),
            receivers: Mutex::new(vec![]),
        });

        let me = Arc::downgrade(&controller);
        let keep = |controller: &StorageController,
                    receiver: Arc<dyn std::any::Any + Send + Sync>| {
            controller.receivers.lock().unwrap().push(receiver);
        };

        let sd_attached: Arc<Receiver<Option<File>>> =
            forward(&me, |c, files: &Option<File>| c.sd_attached(files.clone()));
        controller
            .sd_card
            .sd_attached_signal
            .connect(&sd_attached, false);
        keep(&controller, Arc::new(sd_attached));
        let sd_detached: Arc<Receiver<()>> = forward(&me, |c, _: &()| c.sd_detached());
        controller
            .sd_card
            .sd_detached_signal
            .connect(&sd_detached, false);
        keep(&controller, Arc::new(sd_detached));
        let tree_updated: Arc<Receiver<Option<File>>> = forward(&me, |c, tree: &Option<File>| {
            c.sd_tree_updated(tree.clone())
        });
        controller
            .sd_card
            .tree_updated_signal
            .connect(&tree_updated, false);
        keep(&controller, Arc::new(tree_updated));
        let menu_found: Arc<Receiver<String>> =
            forward(&me, |c, menu_sfn: &String| c.menu_found(menu_sfn));
        controller
            .sd_card
            .menu_found_signal
            .connect(&menu_found, false);
        keep(&controller, Arc::new(menu_found));

        // self.filesystem_storage.attached_signal.connect(self.folder_attached)
        // self.filesystem_storage.detached_signal.connect(self.folder_detached)
        let folder_attached: Arc<Receiver<String>> =
            forward(&me, |c, path: &String| c.folder_attached(path));
        controller
            .folder_storage
            .attached_signal
            .connect(&folder_attached, false);
        keep(&controller, Arc::new(folder_attached));
        let folder_detached: Arc<Receiver<String>> =
            forward(&me, |c, path: &String| c.folder_detached(path));
        controller
            .folder_storage
            .detached_signal
            .connect(&folder_detached, false);
        keep(&controller, Arc::new(folder_detached));

        Ok(controller)
    }

    /// `folder_attached(sender, path)` (`:60-63`): Signal pass-through
    pub fn folder_attached(&self, path: &str) {
        self.folder_attached_signal.send(&path.to_owned());
    }

    /// `folder_detached(sender, path)` (`:65-68`): Signal pass-through
    pub fn folder_detached(&self, path: &str) {
        self.folder_detached_signal.send(&path.to_owned());
    }

    /// `sd_attached(sender, files)` (`:70-73`): Signal pass-through
    pub fn sd_attached(&self, files: Option<File>) {
        self.sd_attached_signal.send(&files);
    }

    /// `sd_detached(sender)` (`:75-78`): Signal pass-through
    pub fn sd_detached(&self) {
        self.sd_detached_signal.send(&());
    }

    /// `sd_tree_updated(sender, tree)` (`:80-83`): Signal pass-through
    pub fn sd_tree_updated(&self, tree: Option<File>) {
        self.sd_tree_updated_signal.send(&tree);
    }

    /// `menu_found(_, menu_sfn)` (`:85-87`): Secret menu has been found signal passthrough
    pub fn menu_found(&self, menu_sfn: &str) {
        self.menu_found_signal.send(&menu_sfn.to_owned());
    }

    /// `update()` (`:89-93`): Passes the call to update() to all its submodules
    pub fn update(&self) -> Result<(), PyErr> {
        self.sd_card.update_card()?;
        // self.filesystem_storage.update()
        self.folder_storage.update_storage();
        Ok(())
    }

    /// `start()` (`:95-99`): Starts submodules
    pub fn start(&self) -> Result<(), RuntimeError> {
        self.sd_card.updatable.start(self.sd_card.clone())?;
        // self.filesystem_storage.start()
        self.folder_storage
            .updatable
            .start(self.folder_storage.clone())
    }

    /// `stop()` (`:101-105`): Stops submodules
    pub fn stop(&self) {
        self.sd_card.updatable.stop();
        // self.filesystem_storage.stop()
        self.folder_storage.updatable.stop();
    }

    /// `wait_stopped()` (`:107-111`): SWait for storage submodules to quit
    pub fn wait_stopped(&self) -> Result<(), RuntimeError> {
        self.sd_card.updatable.wait_stopped()?;
        // self.filesystem_storage.wait_stopped()
        self.folder_storage.updatable.wait_stopped()
    }
}

/// A receiver that passes its arguments to the controller, held weakly.
fn forward<A: 'static>(
    me: &Weak<StorageController>,
    call: impl Fn(&StorageController, &A) + Send + Sync + 'static,
) -> Arc<Receiver<A>> {
    let me = me.clone();
    Arc::new(move |args: &A| {
        if let Some(controller) = me.upgrade() {
            call(&controller, args);
        }
    })
}

#[cfg(test)]
mod tests;
