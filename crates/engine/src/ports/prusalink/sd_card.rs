//! PrusaLink's `printer_adapter/filesystem/sd_card.py` and `sdk_augmentation/file.py`
//! (`reference/Prusa-Link`, `171148ce`): Contains implementation of the class for keeping track
//! of the sd status and its files (#249, section E2).
//!
//! `SDFile(File)` (`file.py:7-31`) adds three methods to the SDK's `File`; here they are
//! functions on a [`File`] ([`add_node`], [`add_directory`], [`add_file`]).
//!
//! **Differences:**
//! 1. A signal's sender is the card its owner already holds; a receiver gets the keyword
//!    arguments: `tree_updated_signal` and `sd_attached_signal` the tree, `state_changed_signal`
//!    the `SDState`, `menu_found_signal` the `menu_sfn`, `sd_detached_signal` `()`.
//! 2. The model is the printer module's [`Shared`] [`Model`] (`job.rs`, difference 4).
//! 3. `pathlib.Path` is [`PurePath`], the parts of a POSIX path as `PurePosixPath` keeps them
//!    (`.` and empty parts dropped, `..` kept); only what this module uses.
//! 4. `SDCardData.files` holds the tree, a [`File`] (`module_data_classes.rs`).
//! 5. An exception (a `KeyError` of an unknown extension, an `int()` of a bad number) is the
//!    `Err` the method returns; `update` gives it to the updater's loop, which logs it.
//! 6. The handlers hold the card weakly (`state_manager.rs`, difference 7).
//!
//! **Not covered:** logging (`log.debug`, `log.warning`, `log.error`, `log.exception`): kept as
//! comments; the tests' `caplog` check of "name conflict" is not ported.

use std::sync::{Arc, Mutex, MutexGuard, Weak};

use maker_connect_gcode_metadata::py::{PyErr, repr_str};
use maker_connect_sdk::consts::State;
use maker_connect_sdk::files::File;
use serde_json::{Map, Value, json};

use super::blinker::Signal;
use super::consts::{MAX_FILENAME_LENGTH, SD_INTERVAL, SD_STORAGE_NAME, SFN_TO_LFN_EXTENSIONS};
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_list_from_str, enqueue_matchable, wait_for_instruction};
use super::instruction::Match;
use super::model::Model;
use super::model_classes::SDState;
use super::module_data_classes::SDCardData;
use super::regular_expressions::{
    CONFIRMATION_REGEX, LFN_CAPTURE, SD_EJECTED_REGEX, SD_PRESENT_REGEX,
};
use super::serial_parser::{Fired, Handler};
use super::state_manager::Parser;
use super::updatable::{ThreadedUpdatable, Update};
use super::util::{fat_datetime_to_tuple, time};

/// A POSIX `PurePath` (difference 3): absolute or not, and its parts after the root.
#[derive(Debug, Clone, PartialEq)]
pub struct PurePath {
    pub absolute: bool,
    pub parts: Vec<String>,
}

impl PurePath {
    /// `Path(text)`
    pub fn new(text: &str) -> PurePath {
        PurePath {
            absolute: text.starts_with('/'),
            parts: text
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .map(str::to_owned)
                .collect(),
        }
    }

    /// `.name`
    pub fn name(&self) -> String {
        self.parts.last().cloned().unwrap_or_default()
    }

    /// `.parent`
    pub fn parent(&self) -> PurePath {
        let mut parts = self.parts.clone();
        parts.pop();
        PurePath {
            absolute: self.absolute,
            parts,
        }
    }

    /// `.joinpath(other)`: an absolute `other` replaces the path.
    pub fn joinpath(&self, other: &str) -> PurePath {
        let other = PurePath::new(other);
        if other.absolute {
            return other;
        }
        let mut parts = self.parts.clone();
        parts.extend(other.parts);
        PurePath {
            absolute: self.absolute,
            parts,
        }
    }

    /// `.parts[1:]` of an absolute path: the parts after the root.
    pub fn parts_after_root(&self) -> &[String] {
        &self.parts
    }
}

impl std::fmt::Display for PurePath {
    /// `str(path)`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let joined = self.parts.join("/");
        match (self.absolute, joined.is_empty()) {
            (true, _) => write!(f, "/{joined}"),
            (false, true) => f.write_str("."),
            (false, false) => f.write_str(&joined),
        }
    }
}

/// `int(text)` of a group of digits.
fn py_int(text: &str, base: u32) -> Result<i64, PyErr> {
    let trimmed = text.trim();
    let digits = if base == 16 {
        trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
            .unwrap_or(trimmed)
    } else {
        trimmed
    };
    i64::from_str_radix(digits, base).map_err(|_| {
        PyErr::ValueError(format!(
            "invalid literal for int() with base {base}: {}",
            repr_str(text)
        ))
    })
}

/// `calendar.timegm(tuple)`: the seconds since the epoch of a UTC date and time.
fn timegm((year, month, day, hour, minute, second): (i64, i64, i64, i64, i64, i64)) -> i64 {
    // `calendar.timegm`: `datetime.date(year, month, 1).toordinal() - EPOCH + day - 1`
    let (y, m) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_to_month = era * 146097 + doe - 719468;
    let days = days_to_month + day - 1;
    ((days * 24 + hour) * 60 + minute) * 60 + second
}

/// `alternative_filename(long_filename, short_filename, long_extension=None)` (`:45-57`):
/// Ensures uniqueness of a file name by prepending it with its guaranteed to be unique short name
pub fn alternative_filename(
    long_filename: &str,
    short_filename: &str,
    long_extension: Option<&str>,
) -> String {
    let mut new_filename = format!("{short_filename} - ({long_filename})");
    if let Some(long_extension) = long_extension {
        new_filename += &format!(".{long_extension}");
    }
    // log.warning("Filename %s too long, using an alternative: %s", long_filename, new_filename)
    new_filename
}

/// `get_root()` (`:60-62`): Gets the root node for sd card files
pub fn get_root() -> File {
    let mut attrs = Map::new();
    attrs.insert("read_only".to_owned(), json!(true));
    File::new(SD_STORAGE_NAME, true, None, attrs)
}

/// `SDFile.add_node(is_dir, path, name, sfn, **attrs)` (`file.py:10-23`): Adds a file/dir node
/// to a path, can add only into an existing dir node. `attrs` in the order of the call.
pub fn add_node(
    tree: &File,
    is_dir: bool,
    path: &PurePath,
    name: &str,
    sfn: &str,
    attrs: Vec<(&str, Value)>,
) -> Result<(), PyErr> {
    // Ignores the first "/"
    let node = tree.get(path.parts_after_root());
    if !path.to_string().starts_with("/.") {
        let Some(node) = node else {
            return Err(PyErr::Other(
                "FileNotFoundError",
                format!("Can't find the node at {path} to add the child named {name} to."),
            ));
        };
        let child = node
            .add(name, is_dir)
            .map_err(|err| PyErr::Other("ValueError", err.repr()))?;
        let mut all = Map::new();
        all.insert("read_only".to_owned(), json!(true));
        all.insert("sfn".to_owned(), json!(sfn));
        for (key, value) in attrs {
            all.insert(key.to_owned(), value);
        }
        child.set_attrs(all);
    }
    Ok(())
}

/// `SDFile.add_directory(path, name, sfn, **attrs)` (`file.py:25-27`): Shorthand for adding
/// directories
pub fn add_directory(
    tree: &File,
    path: &PurePath,
    name: &str,
    sfn: &str,
    attrs: Vec<(&str, Value)>,
) -> Result<(), PyErr> {
    add_node(tree, true, path, name, sfn, attrs)
}

/// `SDFile.add_file(path, name, sfn, **attrs)` (`file.py:29-31`): Shorthand for adding files
pub fn add_file(
    tree: &File,
    path: &PurePath,
    name: &str,
    sfn: &str,
    attrs: Vec<(&str, Value)>,
) -> Result<(), PyErr> {
    add_node(tree, false, path, name, sfn, attrs)
}

/// `FileTreeParser` (`:65-192`): Parses the file tree from a printer supplied format
pub struct FileTreeParser {
    pub matches: Vec<Arc<Match>>,
    pub tree: File,
    pub current_dir: PurePath,
    pub lfn_to_sfn_paths: indexmap::IndexMap<String, String>,
    pub sfn_to_lfn_paths: indexmap::IndexMap<String, String>,
    pub mixed_to_lfn_paths: indexmap::IndexMap<String, String>,
}

impl FileTreeParser {
    /// `__init__(matches)` (`:70-96`)
    pub fn new(matches: Vec<Arc<Match>>) -> Result<FileTreeParser, PyErr> {
        let mut parser = FileTreeParser {
            matches: matches.clone(),
            tree: get_root(),
            current_dir: PurePath::new("/"),
            lfn_to_sfn_paths: Default::default(),
            sfn_to_lfn_paths: Default::default(),
            mixed_to_lfn_paths: Default::default(),
        };

        if matches.is_empty() {
            return Ok(parser);
        }

        let first_line_group = matches[0].named("begin");
        let last_line_group = matches[matches.len() - 1].named("end");
        if first_line_group.is_none() || last_line_group.is_none() {
            // log.warning("Captured unexpected output.")
            return Ok(parser);
        }

        // Captured can be three distinct lines.
        // Dir entry, dir exit, or a file listing.
        let inner = matches.len().saturating_sub(1).max(1);
        for groups in &matches[1..inner] {
            if groups.named("dir_enter").is_some() {
                // Dir entry
                parser.parse_dir(groups)?;
            } else if groups.named("file").is_some() {
                // The list item
                parser.parse_file(groups)?;
            } else if groups.named("dir_exit").is_some() {
                // Dir exit
                parser.current_dir = parser.current_dir.parent();
            }
        }
        Ok(parser)
    }

    /// `check_uniqueness(path)` (`:98-103`): Checks, whether the supplied path is not present
    /// in the tree
    pub fn check_uniqueness(&self, path: &PurePath) {
        // Ignores the first "/"
        if self.tree.get(path.parts_after_root()).is_some() {
            // log.error("Despite our efforts, there is a name conflict for %s", path)
        }
    }

    /// `parse_file(groups)` (`:105-169`): Parses the file listing using the _captured groups
    pub fn parse_file(&mut self, groups: &Match) -> Result<(), PyErr> {
        let group = |name: &str| groups.named(name).map(str::to_owned);
        let mut short_path_string = group("sfn").unwrap_or_default().to_lowercase();
        if !short_path_string.starts_with('/') {
            short_path_string = format!("/{short_path_string}");
        }
        let short_path = PurePath::new(&short_path_string);
        let short_filename = short_path.name();
        let short_dir_path = short_path.parent();
        let short_extension = group("extension").unwrap_or_default();
        let Some((_, long_extension)) = SFN_TO_LFN_EXTENSIONS
            .iter()
            .find(|(short, _)| *short == short_extension)
        else {
            return Err(PyErr::KeyError(repr_str(&short_extension)));
        };
        let Some(raw_long_filename) = group("lfn") else {
            return Ok(());
        };

        // --- Parse the long file name ---

        let too_long = raw_long_filename.chars().count() as i64 >= MAX_FILENAME_LENGTH;

        let long_file_name = if too_long {
            alternative_filename(&raw_long_filename, &short_filename, Some(long_extension))
        } else {
            raw_long_filename.clone()
        };

        let long_path = self.current_dir.joinpath(&long_file_name);
        self.check_uniqueness(&long_path);
        let long_path_string = long_path.to_string();

        let mixed_path = short_dir_path.joinpath(&raw_long_filename);
        let mixed_path_string = mixed_path.to_string().to_lowercase();

        // Add translation between the two
        // log.debug("Adding translation between %s and %s", long_path_string, short_path_string)
        // log.debug("Adding translation from %s to %s", mixed_path, long_path_string)
        self.lfn_to_sfn_paths
            .insert(long_path_string.clone(), short_path_string.clone());
        self.sfn_to_lfn_paths
            .insert(short_path_string.clone(), long_path_string.clone());
        self.mixed_to_lfn_paths
            .insert(mixed_path_string, long_path_string);

        // --- parse additional properties ---

        let mut additional_properties: Vec<(&str, Value)> = vec![];

        if let Some(str_size) = group("size") {
            additional_properties.push(("size", json!(py_int(&str_size, 10)?)));
        }

        if let Some(str_m_time) = group("m_time") {
            let m_time = fat_datetime_to_tuple(py_int(&str_m_time, 16)?)?;
            let m_timestamp = timegm(m_time);
            additional_properties.push(("m_timestamp", json!(m_timestamp)));
        }

        // Add the file to the tree
        let mut attrs = vec![("filename_too_long", json!(too_long))];
        attrs.extend(additional_properties);
        match add_file(
            &self.tree,
            &self.current_dir,
            &long_file_name,
            &short_filename,
            attrs,
        ) {
            Err(error) if error.class_name() == "FileNotFoundError" => {
                // log.exception(exception)
                Ok(())
            }
            other => other,
        }
    }

    /// `parse_dir(groups)` (`:171-192`): Parses the dir info using the _captured groups
    pub fn parse_dir(&mut self, groups: &Match) -> Result<(), PyErr> {
        let long_dir_name = groups.named("ldn").unwrap_or_default().to_owned();
        let short_dir_name = PurePath::new(groups.named("sdn").unwrap_or_default()).name();

        // Sanitize the dir name
        let too_long = long_dir_name.chars().count() as i64 >= MAX_FILENAME_LENGTH;
        if too_long {
            let new_name = alternative_filename(&long_dir_name, &short_dir_name, None);
            self.current_dir = self.current_dir.joinpath(&new_name);
        } else {
            self.current_dir = self.current_dir.joinpath(&long_dir_name);
        }

        self.check_uniqueness(&self.current_dir.clone());
        // Add the dir to the tree
        match add_directory(
            &self.tree,
            &self.current_dir.parent(),
            &self.current_dir.name(),
            &short_dir_name,
            vec![("filename_too_long", json!(too_long))],
        ) {
            Err(error) if error.class_name() == "FileNotFoundError" => {
                // log.exception(exception)
                Ok(())
            }
            other => other,
        }
    }
}

/// `SDCard(ThreadedUpdatable)` (`:195-446`): Keeps track of the SD Card presence and content
///
/// The SD state can start only in the UNSURE state, we know nothing
///
/// From there, we will ask the printer about the files present. If there are files, the SD card
/// is present. If not, we still know nothing and need to ask the printer to re-init the card
/// that provides the information about SD card presence
///
/// Now that there's the SD ejection message, no more fortune-telling wizardry needs to be
/// happening
///
/// Unlikely now, was very likely before: The card removal could've gone unnoticed and the
/// printer is telling us about an SD insertion. Let's tell connect the card got removed and go
/// to the INITIALISING state
pub struct SDCard {
    pub updatable: ThreadedUpdatable,
    pub tree_updated_signal: Signal<Option<File>>, // kwargs: tree: FileTree
    pub state_changed_signal: Signal<SDState>,     // kwargs: sd_state: SDState
    pub sd_attached_signal: Signal<Option<File>>,  // kwargs: files: SDFile
    pub sd_detached_signal: Signal<()>,
    pub menu_found_signal: Signal<String>, // kwargs: menu_sfn: str
    pub serial_parser: Arc<dyn Parser>,
    pub serial_queue: Arc<dyn SerialQueue + Send + Sync>,
    pub model: Shared<Model>,
    pub data: Shared<SDCardData>,
    pub lock: Mutex<()>,
}

/// `thread_name = "sd_updater"` (`:214`)
pub const THREAD_NAME: &str = "sd_updater";

impl SDCard {
    /// `__init__(serial_queue, serial_parser, model)` (`:219-249`)
    pub fn new(
        serial_queue: Arc<dyn SerialQueue + Send + Sync>,
        serial_parser: Arc<dyn Parser>,
        model: Shared<Model>,
    ) -> Result<Arc<SDCard>, PyErr> {
        let data = Arc::new(Mutex::new(SDCardData {
            expecting_insertion: false,
            invalidated: true,
            last_updated: time(),
            last_checked_flash_air: time(),
            sd_state: SDState::Unsure,
            files: None,
            lfn_to_sfn_paths: Default::default(),
            sfn_to_lfn_paths: Default::default(),
            mixed_to_lfn_paths: Default::default(),
            is_flash_air: false,
        }));
        model.lock().unwrap().sd_card = Some(data.clone());

        let card = Arc::new(SDCard {
            updatable: ThreadedUpdatable::new(THREAD_NAME),
            tree_updated_signal: Signal::new(),
            state_changed_signal: Signal::new(),
            sd_attached_signal: Signal::new(),
            sd_detached_signal: Signal::new(),
            menu_found_signal: Signal::new(),
            serial_parser,
            serial_queue,
            model,
            data,
            lock: Mutex::new(()),
        });

        type Call = fn(&SDCard, &Fired) -> Result<(), PyErr>;
        let handlers: [(&fancy_regex::Regex, Call); 2] = [
            (&SD_PRESENT_REGEX, SDCard::sd_inserted),
            (&SD_EJECTED_REGEX, SDCard::sd_ejected),
        ];
        for (regex, call) in handlers {
            let me: Weak<SDCard> = Arc::downgrade(&card);
            let handler: Handler = Arc::new(move |fired: &Fired| {
                if let Some(card) = me.upgrade() {
                    let _ = call(&card, fired);
                }
            });
            card.serial_parser.add_decoupled_handler(regex, &handler)?;
        }

        // super().__init__()
        Ok(card)
    }

    fn data(&self) -> MutexGuard<'_, SDCardData> {
        self.data.lock().unwrap()
    }

    /// `handle_special_menu(file_tree_parser)` (`:251-267`): If the SD contains a special menu
    /// folder, add the menu items and inform others that the menu exists.
    pub fn handle_special_menu(&self, file_tree_parser: &FileTreeParser) -> Result<(), PyErr> {
        let Some(node) = file_tree_parser.tree.get(&["PrusaLink menu"]) else {
            return Ok(());
        };
        if !node.is_dir() {
            return Ok(());
        }
        let menu_sfn = match node.attrs().get("sfn") {
            Some(Value::String(sfn)) => sfn.to_lowercase(),
            _ => return Err(PyErr::KeyError(repr_str("sfn"))),
        };
        if node.get(&["SETREADY.G"]).is_none() {
            enqueue_list_from_str(
                self.serial_queue.as_ref(),
                &[&format!("M28 {menu_sfn}/setready.g"), "M84", "M29"],
                &CONFIRMATION_REGEX,
                true,
                false,
            )?;
        }
        node.delete()
            .map_err(|err| PyErr::Other("KeyError", err.repr()))?;
        self.menu_found_signal.send(&menu_sfn);
        Ok(())
    }

    /// `update()` (`:269-323`): Updates the file list on the SD Card.
    ///
    /// Except:
    /// - when the printer state is not IDLE
    /// - when we already have a file listing and no FlashAir is connected
    /// - When FlashAir is connected and configured, but it hasn't been long enough from the
    ///   previous update
    pub fn update_card(&self) -> Result<(), PyErr> {
        // Update only if IDLE
        let current_state = {
            let model = self.model.lock().unwrap();
            let state_manager = Model::get(&model.state_manager, "state_manager")?.clone();
            drop(model);
            let current = state_manager.lock().unwrap().current_state;
            current
        };
        if current_state != State::Idle {
            return Ok(());
        }

        // since_last_update = time() - self.data.last_updated
        // due_for_update = since_last_update > SD_FILESCAN_INTERVAL

        // Do not update, if the tree wasn't invalidated.
        // Also, if there is no flash air, or if there is, but it wasn't long
        // enough from the last update
        {
            let mut data = self.data();
            if !data.invalidated {
                // or due_for_update and self.data.is_flash_air:
                return Ok(());
            }

            data.last_updated = time();
            data.invalidated = false;

            if data.sd_state == SDState::Absent {
                return Ok(());
            }
        }

        let file_tree_parser = self.construct_file_tree()?;

        self.handle_special_menu(&file_tree_parser)?;

        let mut to_decide_presence = false;

        {
            let _lock = self.lock.lock().unwrap();
            self.set_files(&file_tree_parser);

            if self.data().sd_state == SDState::Unsure {
                // The files are of type SDFile - the root is always present
                // Check if it has any children -> files were found on the SD
                let has_children = self
                    .data()
                    .files
                    .as_ref()
                    .is_some_and(|files| !files.children().is_empty());
                if has_children {
                    self.sd_state_changed(SDState::Present);
                } else {
                    // If we do not know the sd state and no files were found,
                    // check the SD presence
                    to_decide_presence = true;
                }
            }

            if self.data().sd_state == SDState::Initialising {
                self.sd_state_changed(SDState::Present);
            }
        }

        if to_decide_presence {
            self.decide_presence()?;
        }

        let files = self.data().files.clone();
        self.tree_updated_signal.send(&files);
        Ok(())
    }

    /// `_set_files(file_tree_parser)` (`:325-333`): Sets the file variables according to the
    /// supplied parsing context. The caller holds `self.lock`.
    fn set_files(&self, file_tree_parser: &FileTreeParser) {
        let mut data = self.data();
        data.files = Some(file_tree_parser.tree.clone());
        // Try to be as atomic as possible
        data.lfn_to_sfn_paths = file_tree_parser.lfn_to_sfn_paths.clone();
        data.sfn_to_lfn_paths = file_tree_parser.sfn_to_lfn_paths.clone();
        // 8.3/8.3/LFN format to LFN/LFN/LFN
        data.mixed_to_lfn_paths = file_tree_parser.mixed_to_lfn_paths.clone();
    }

    /// `set_flash_air(is_flash_air)` (`:335-340`): Sets the value determining if flash air
    /// functionality should be on (temporary)
    pub fn set_flash_air(&self, is_flash_air: bool) {
        self.data().is_flash_air = is_flash_air;
    }

    /// `_construct_file_tree()` (`:342-369`): Uses M20 LT to get the list of paths.
    ///
    /// Some shorthand terms need explaining here:
    /// SFN - short file name
    /// LFN - long file name
    /// SDN - short directory name
    /// LDN - long directory name
    ///
    /// The readout is a little complicated as SDN paths are provided inline, but SDN -> LDN
    /// pairings are provided only when entering a directory
    ///
    /// The long file names over the size limit of 52 chars have a chance of not being unique,
    /// so this also ensures their uniqueness and fills in missing extensions
    ///
    /// :return: The constructed file tree. Also the translation data for converting between all
    /// used path formats get saved at the end
    pub fn construct_file_tree(&self) -> Result<FileTreeParser, PyErr> {
        let instruction = enqueue_matchable(
            self.serial_queue.as_ref(),
            "M20 LT",
            &LFN_CAPTURE,
            false,
            false,
            true,
        )?;
        wait_for_instruction(
            instruction.as_ref(),
            &|| true,
            Some(&self.updatable.quit_evt),
            None,
        );
        let matches = instruction.get_matches();
        FileTreeParser::new(matches)
    }

    /// `sd_inserted(sender, match)` (`:371-385`): If received while expecting it, stop
    /// expecting another one. If received unexpectedly, this signalises someone physically
    /// inserting a card
    pub fn sd_inserted(&self, fired: &Fired) -> Result<(), PyErr> {
        // Using a multi-purpose regex, only interested in the first group
        let ok = fired
            .r#match
            .as_ref()
            .and_then(|m| m.named("ok"))
            .is_some_and(|text| !text.is_empty());
        if ok {
            let _lock = self.lock.lock().unwrap();
            let expecting = self.data().expecting_insertion;
            if expecting {
                self.data().expecting_insertion = false;
            } else {
                self.data().invalidated = true;
                self.sd_state_changed(SDState::Initialising);
            }
        }
        Ok(())
    }

    /// `sd_ejected(sender, match)` (`:387-396`): Handler for sd ejected serial messages. Sets
    /// the card state to absent and notifies others
    pub fn sd_ejected(&self, _fired: &Fired) -> Result<(), PyErr> {
        let _lock = self.lock.lock().unwrap();
        self.data().invalidated = true;
        self.sd_state_changed(SDState::Absent);
        Ok(())
    }

    /// `_sd_state_changed(new_state)` (`:398-420`): Transforms the internal state changes to
    /// Signals about sd card attaching/detaching. Also sets the internal state to the supplied
    /// one. The caller holds `self.lock`.
    fn sd_state_changed(&self, new_state: SDState) {
        let old_state = self.data().sd_state;
        // log.debug("SD state changed from %s to %s", self.data.sd_state, new_state)

        if matches!(old_state, SDState::Initialising | SDState::Unsure)
            && new_state == SDState::Present
        {
            // log.debug("SD Card inserted")
            let files = self.data().files.clone();
            self.sd_attached_signal.send(&files);
        } else if old_state == SDState::Present
            && matches!(new_state, SDState::Absent | SDState::Initialising)
        {
            // log.debug("SD Card removed")
            self.sd_detached_signal.send(&());
            if let Ok(empty) = FileTreeParser::new(vec![]) {
                self.set_files(&empty);
            }
        }

        self.data().sd_state = new_state;
        self.state_changed_signal.send(&new_state);
    }

    /// `decide_presence()` (`:422-446`): Calling this can be disruptive to the user experience,
    /// the card will reload. If there is nothing on the SD card or if we suspect there is no SD
    /// card, calling this should be fine
    ///
    /// Asks the firmware to re-init the SD card, uses the output, to determine SD presence
    pub fn decide_presence(&self) -> Result<(), PyErr> {
        self.data().expecting_insertion = true;
        let instruction = enqueue_matchable(
            self.serial_queue.as_ref(),
            "M21",
            &SD_PRESENT_REGEX,
            false,
            false,
            true,
        )?;
        wait_for_instruction(
            instruction.as_ref(),
            &|| true,
            Some(&self.updatable.quit_evt),
            None,
        );
        self.data().expecting_insertion = false;

        match instruction.r#match(0) {
            Some(r#match) => {
                let _lock = self.lock.lock().unwrap();
                if r#match.named("ok").is_some() {
                    if self.data().sd_state == SDState::Unsure {
                        self.sd_state_changed(SDState::Present);
                    }
                } else {
                    self.sd_state_changed(SDState::Absent);
                }
            }
            None => {
                // log.debug("Failed determining the SD presence.")
            }
        }
        Ok(())
    }
}

impl Update for SDCard {
    /// `update_interval = SD_INTERVAL` (`:216-217`): Cycle fast, but re-scan only on events or
    /// in big intervals
    fn update_interval(&self) -> f64 {
        SD_INTERVAL
    }

    fn update(&self) {
        // an exception: the updater's loop logs it (difference 5)
        let _ = self.update_card();
    }
}

#[cfg(test)]
mod tests;
