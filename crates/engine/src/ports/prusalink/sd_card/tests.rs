//! PrusaLink's `tests/test_sd_card.py` and the `SDFile` tests of `tests/test_sdk_augmentation.py`
//! (`171148ce`), test by test. The source patches `enqueue_matchable`, `enqueue_list_from_str`
//! and `wait_for_instruction`; here the real helpers run on a [`FakeQueue`], which gives each
//! instruction the lines a test scripts and confirms it, so the wait ends at once.
//!
//! **Not covered:** `test_uniqueness_conflict_is_logged`'s `caplog` check (logging, module doc;
//! the tree is still checked). `test_sdk_augmentation.py`'s `CommandHandler` tests come with
//! section G2 (`command_handler.py`).

use std::collections::VecDeque;

use fancy_regex::Regex;
use maker_connect_sdk::consts::State;

use super::*;
use crate::ports::prusalink::blinker::Receiver;
use crate::ports::prusalink::instruction::Instruction;
use crate::ports::prusalink::module_data_classes::StateManagerData;

/// The FAT date and time of a moment as the printer prints them (`fat_time`, `:30-34`).
fn fat_time(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> String {
    format!(
        "0x{:x}",
        ((year - 1980) << 25)
            | (month << 21)
            | (day << 16)
            | (hour << 11)
            | (minute << 5)
            | (second / 2)
    )
}

/// `M_TIME`: FAT date 2024-01-02 03:04:06 (`:37-38`)
fn m_time() -> String {
    fat_time(2024, 1, 2, 3, 4, 6)
}

/// `regex.match(line)` as a [`Match`]; `None` when it does not match.
fn match_of(regex: &Regex, line: &str) -> Option<Arc<Match>> {
    super::super::serial_parser::re_match(regex, line)
        .map(|captures| Arc::new(Match::new(regex, &captures)))
}

/// The listing's matches: `Begin file list`, the lines, `End file list`.
fn listing(lines: &[&str]) -> Vec<Arc<Match>> {
    std::iter::once("Begin file list")
        .chain(lines.iter().copied())
        .chain(std::iter::once("End file list"))
        .map(|line| match_of(&LFN_CAPTURE, line).unwrap_or_else(|| panic!("{line:?}")))
        .collect()
}

/// `parse(*lines)` (`:41-46`): Parses the lines of a file listing
fn parse(lines: &[&str]) -> FileTreeParser {
    FileTreeParser::new(listing(lines)).unwrap()
}

/// `names(node)` (`:49-51`): Names of the children, sorted
fn names(node: &File) -> Vec<String> {
    let mut names: Vec<String> = node.children().iter().map(File::name).collect();
    names.sort();
    names
}

fn child(node: &File, name: &str) -> File {
    node.get(&[name])
        .unwrap_or_else(|| panic!("no child {name:?}"))
}

// --- helpers ---

/// The short name makes the long one unique (`:56-61`)
#[test]
fn test_alternative_filename() {
    assert_eq!(
        alternative_filename("long", "SHORT~1.GCO", Some("gcode")),
        "SHORT~1.GCO - (long).gcode"
    );
    assert_eq!(
        alternative_filename("long", "SDIR~1", None),
        "SDIR~1 - (long)"
    );
}

/// The root is a read only directory (`:64-68`)
#[test]
fn test_root() {
    let root = get_root();
    assert_eq!(root.name(), SD_STORAGE_NAME);
    assert!(root.is_dir());
}

// --- the parser ---

/// Nothing was captured (`:73-77`)
#[test]
fn test_empty_output() {
    let parser = FileTreeParser::new(vec![]).unwrap();
    assert!(parser.tree.children().is_empty());
    assert!(parser.lfn_to_sfn_paths.is_empty());
}

/// Without the begin and end markers nothing is parsed (`:80-83`)
#[test]
fn test_unexpected_output() {
    let matches = vec![match_of(&LFN_CAPTURE, "A~1.GCO 1 \"a.gcode\"").unwrap()];
    assert!(
        FileTreeParser::new(matches)
            .unwrap()
            .tree
            .children()
            .is_empty()
    );
}

/// Files are added with their properties and translations (`:86-98`)
#[test]
fn test_files_in_root() {
    let parser = parse(&[
        &format!("/A~1.GCO {} 1234 \"My file.gcode\"", m_time()),
        "B~1.G 5 \"script.g\"",
    ]);
    assert_eq!(names(&parser.tree), vec!["My file.gcode", "script.g"]);
    let node = child(&parser.tree, "My file.gcode");
    assert_eq!(node.attrs()["size"], 1234);
    assert_eq!(node.attrs()["m_timestamp"], 1704164646);
    assert_eq!(node.attrs()["sfn"], "a~1.gco");
    assert_eq!(parser.lfn_to_sfn_paths["/My file.gcode"], "/a~1.gco");
    assert_eq!(parser.sfn_to_lfn_paths["/a~1.gco"], "/My file.gcode");
    assert_eq!(
        parser.mixed_to_lfn_paths["/my file.gcode"],
        "/My file.gcode"
    );
}

/// The FAT date and time is read as UTC, in two second steps (`:101-111`)
#[test]
fn test_modification_time() {
    for (fat, expected) in [
        (fat_time(1980, 1, 1, 0, 0, 0), 315532800),
        (fat_time(2023, 12, 31, 23, 59, 58), 1704067198),
        // odd seconds round down
        (fat_time(2024, 2, 29, 12, 30, 1), 1709209800),
    ] {
        let parser = parse(&[&format!("A~1.GCO {fat} 10 \"a.gcode\"")]);
        assert_eq!(
            child(&parser.tree, "a.gcode").attrs()["m_timestamp"],
            expected,
            "{fat}"
        );
    }
}

/// Without the long name there is nothing to show (`:114-117`)
#[test]
fn test_file_without_long_name_is_skipped() {
    let parser = parse(&["A~1.GCO 1234"]);
    assert!(parser.tree.children().is_empty());
}

/// Directories nest and are left again (`:120-137`)
#[test]
fn test_directories() {
    let parser = parse(&[
        "DIR_ENTER: /DIR~1/ \"Long dir\"",
        "/DIR~1/A~1.GCO 10 \"a.gcode\"",
        "DIR_ENTER: /DIR~1/SUB~1/ \"Sub\"",
        "/DIR~1/SUB~1/B~1.GCO 20 \"b.gcode\"",
        "DIR_EXIT",
        "/DIR~1/C~1.GCO 30 \"c.gcode\"",
        "DIR_EXIT",
        "D~1.GCO 40 \"d.gcode\"",
    ]);
    let directory = child(&parser.tree, "Long dir");
    assert!(directory.is_dir());
    assert_eq!(directory.attrs()["sfn"], "DIR~1");
    assert_eq!(names(&directory), vec!["Sub", "a.gcode", "c.gcode"]);
    assert_eq!(names(&child(&directory, "Sub")), vec!["b.gcode"]);
    assert!(parser.tree.get(&["d.gcode"]).is_some());
    assert_eq!(
        parser.lfn_to_sfn_paths["/Long dir/Sub/b.gcode"],
        "/dir~1/sub~1/b~1.gco"
    );
}

/// Long names are replaced by the short name with the long one (`:140-148`)
#[test]
fn test_too_long_names_are_made_unique() {
    let long_name = "x".repeat(60);
    let parser = parse(&[
        &format!("A~1.GCO 10 \"{long_name}\""),
        &format!("DIR_ENTER: /DIR~1/ \"{long_name}\""),
        "DIR_EXIT",
    ]);
    let file_name = format!("a~1.gco - ({long_name}).gcode");
    assert!(parser.tree.get(&[file_name.as_str()]).is_some());
    assert!(
        parser
            .tree
            .get(&[format!("DIR~1 - ({long_name})")])
            .is_some()
    );
    let file_node = child(&parser.tree, &file_name);
    assert_eq!(file_node.attrs()["filename_too_long"], true);
}

/// Leaving the root again does not leave the tree (`:151-154`)
#[test]
fn test_extra_directory_exit_stays_in_the_root() {
    let parser = parse(&["DIR_EXIT", "A~1.GCO 1 \"a.gcode\""]);
    assert_eq!(names(&parser.tree), vec!["a.gcode"]);
}

/// Two files with the same long name (`:157-163`)
#[test]
fn test_uniqueness_conflict() {
    let parser = parse(&["A~1.GCO 1 \"same.gcode\"", "B~1.GCO 1 \"same.gcode\""]);
    assert_eq!(names(&parser.tree), vec!["same.gcode"]);
    assert_eq!(child(&parser.tree, "same.gcode").attrs()["sfn"], "b~1.gco");
}

// --- the card ---

/// The serial queue: what was enqueued, and the lines each matchable instruction gets.
#[derive(Default)]
struct FakeQueue {
    sent: Mutex<Vec<String>>,
    answers: Mutex<VecDeque<Vec<Arc<Match>>>>,
}

impl SerialQueue for FakeQueue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, _to_front: bool) {
        self.sent.lock().unwrap().push(instruction.message());
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or_default();
        // what the real queue does before the printer's answer arrives
        instruction.sent();
        for r#match in answer {
            instruction.output_captured(r#match);
        }
        instruction.confirm(true);
    }

    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, _to_front: bool) {
        for instruction in instruction_list {
            self.sent.lock().unwrap().push(instruction.message());
            instruction.sent();
            instruction.confirm(true);
        }
    }
}

/// `serial_parser.add_decoupled_handler` remembered.
#[derive(Default)]
struct FakeParser {
    added: Mutex<Vec<String>>,
}

impl Parser for FakeParser {
    fn add_decoupled_handler(&self, regexp: &Regex, _: &Handler) -> Result<(), PyErr> {
        self.added.lock().unwrap().push(regexp.as_str().to_owned());
        Ok(())
    }

    fn remove_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
}

struct Card {
    card: Arc<SDCard>,
    queue: Arc<FakeQueue>,
    parser: Arc<FakeParser>,
}

/// The `card` fixture (`:168-179`): the printer IDLE.
fn card() -> Card {
    let mut model = Model::new();
    model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
        base_state: State::Idle,
        printing_state: None,
        override_state: None,
        last_state: State::Idle,
        current_state: State::Idle,
        state_history: Default::default(),
        awaiting_error_reason: false,
    })));
    let queue = Arc::new(FakeQueue::default());
    let parser = Arc::new(FakeParser::default());
    let card = SDCard::new(queue.clone(), parser.clone(), Arc::new(Mutex::new(model))).unwrap();
    Card {
        card,
        queue,
        parser,
    }
}

impl Card {
    fn data(&self) -> MutexGuard<'_, SDCardData> {
        self.card.data.lock().unwrap()
    }

    /// `card.matchable.return_value = listing(*lines)`
    fn answer(&self, matches: Vec<Arc<Match>>) {
        self.queue.answers.lock().unwrap().push_back(matches);
    }

    fn sent(&self) -> Vec<String> {
        self.queue.sent.lock().unwrap().clone()
    }

    fn set_state(&self, state: State) {
        self.card
            .model
            .lock()
            .unwrap()
            .state_manager
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .current_state = state;
    }
}

/// What a handler gets for a line.
fn fired(regex: &Regex, line: &str) -> Fired {
    Fired {
        sender: Arc::new(super::super::serial_parser::RegexPairing::new(
            regex.clone(),
            0.0,
        )),
        r#match: match_of(regex, line),
    }
}

/// `collect(signal)` (`:197-202`): Collects the keyword arguments of a signal
fn collect<A: Clone + Send + Sync + 'static>(
    signal: &Signal<A>,
) -> (Arc<Mutex<Vec<A>>>, Arc<Receiver<A>>) {
    let received = Arc::new(Mutex::new(vec![]));
    let into = received.clone();
    let receiver: Arc<Receiver<A>> = Arc::new(move |args: &A| {
        into.lock().unwrap().push(args.clone());
    });
    signal.connect(&receiver, false);
    (received, receiver)
}

/// Nothing is known (`:205-211`)
#[test]
fn test_initial_state() {
    let c = card();
    assert_eq!(c.data().sd_state, SDState::Unsure);
    assert!(c.data().invalidated);
    assert_eq!(
        *c.parser.added.lock().unwrap(),
        vec![
            SD_PRESENT_REGEX.as_str().to_owned(),
            SD_EJECTED_REGEX.as_str().to_owned()
        ]
    );
}

/// Found files mean the card is present (`:214-224`)
#[test]
fn test_update_finds_files() {
    let c = card();
    let (attached, _a) = collect(&c.card.sd_attached_signal);
    let (updated, _u) = collect(&c.card.tree_updated_signal);
    c.answer(listing(&["A~1.GCO 10 \"a.gcode\""]));
    c.card.update_card().unwrap();
    assert_eq!(c.data().sd_state, SDState::Present);
    assert_eq!(
        c.data().lfn_to_sfn_paths,
        indexmap::IndexMap::from([("/a.gcode".to_owned(), "/a~1.gco".to_owned())])
    );
    assert!(!c.data().invalidated);
    let files = c.data().files.clone().unwrap();
    assert!(attached.lock().unwrap()[0].as_ref().unwrap().ptr_eq(&files));
    assert_eq!(updated.lock().unwrap().len(), 1);
}

/// The card is not scanned during the print (`:227-232`)
#[test]
fn test_update_only_when_idle() {
    for state in [State::Printing, State::Busy] {
        let c = card();
        c.set_state(state);
        c.card.update_card().unwrap();
        assert!(c.sent().is_empty(), "{state:?}");
    }
}

/// No change, no scan (`:235-239`)
#[test]
fn test_update_not_invalidated() {
    let c = card();
    c.data().invalidated = false;
    c.card.update_card().unwrap();
    assert!(c.sent().is_empty());
}

/// No card, no scan (`:242-247`)
#[test]
fn test_update_absent() {
    let c = card();
    c.data().sd_state = SDState::Absent;
    c.card.update_card().unwrap();
    assert!(c.sent().is_empty());
    assert!(!c.data().invalidated);
}

/// No files and unsure state means asking the printer (`:250-261`)
#[test]
fn test_update_empty_card_decides_presence() {
    let c = card();
    c.answer(listing(&[]));
    c.answer(vec![
        match_of(&SD_PRESENT_REGEX, "echo:SD card ok").unwrap(),
    ]);
    c.card.update_card().unwrap();
    assert_eq!(c.data().sd_state, SDState::Present);
    assert_eq!(c.sent()[1], "M21"); // after the file listing
}

/// The card just inserted becomes present (`:264-269`)
#[test]
fn test_update_after_initialising() {
    let c = card();
    c.data().sd_state = SDState::Initialising;
    c.answer(listing(&[]));
    c.card.update_card().unwrap();
    assert_eq!(c.data().sd_state, SDState::Present);
}

/// The init failure means no card (`:272-278`)
#[test]
fn test_decide_presence_failure() {
    let c = card();
    c.answer(vec![
        match_of(&SD_PRESENT_REGEX, "echo:SD init fail").unwrap(),
    ]);
    c.card.decide_presence().unwrap();
    assert_eq!(c.data().sd_state, SDState::Absent);
    assert!(!c.data().expecting_insertion);
}

/// No answer changes nothing (`:281-286`)
#[test]
fn test_decide_presence_without_answer() {
    let c = card();
    c.card.decide_presence().unwrap();
    assert_eq!(c.data().sd_state, SDState::Unsure);
}

/// A known state is not changed by a positive answer (`:289-296`)
#[test]
fn test_decide_presence_known_card() {
    let c = card();
    c.data().sd_state = SDState::Present;
    c.answer(vec![
        match_of(&SD_PRESENT_REGEX, "echo:SD card ok").unwrap(),
    ]);
    let (attached, _a) = collect(&c.card.sd_attached_signal);
    c.card.decide_presence().unwrap();
    assert!(attached.lock().unwrap().is_empty());
}

/// Somebody inserted a card (`:299-304`)
#[test]
fn test_inserted_unexpectedly() {
    let c = card();
    c.data().invalidated = false;
    c.card
        .sd_inserted(&fired(&SD_PRESENT_REGEX, "echo:SD card ok"))
        .unwrap();
    assert_eq!(c.data().sd_state, SDState::Initialising);
    assert!(c.data().invalidated);
}

/// The answer to our own init (`:307-313`)
#[test]
fn test_inserted_as_expected() {
    let c = card();
    c.data().expecting_insertion = true;
    c.data().invalidated = false;
    c.card
        .sd_inserted(&fired(&SD_PRESENT_REGEX, "echo:SD card ok"))
        .unwrap();
    assert!(!c.data().expecting_insertion);
    assert!(!c.data().invalidated);
}

/// The failure message is not an insertion (`:316-319`)
#[test]
fn test_insertion_failure_is_ignored() {
    let c = card();
    c.card
        .sd_inserted(&fired(&SD_PRESENT_REGEX, "echo:SD init fail"))
        .unwrap();
    assert_eq!(c.data().sd_state, SDState::Unsure);
}

/// The card is gone, the files are forgotten (`:322-334`)
#[test]
fn test_ejected() {
    let c = card();
    c.answer(listing(&["A~1.GCO 10 \"a.gcode\""]));
    c.card.update_card().unwrap();
    let (detached, _d) = collect(&c.card.sd_detached_signal);
    let (changed, _c) = collect(&c.card.state_changed_signal);
    c.card
        .sd_ejected(&fired(&SD_EJECTED_REGEX, "echo:SD card released"))
        .unwrap();
    assert_eq!(c.data().sd_state, SDState::Absent);
    assert!(c.data().invalidated);
    assert_eq!(detached.lock().unwrap().len(), 1);
    assert_eq!(changed.lock().unwrap().last(), Some(&SDState::Absent));
    assert!(c.data().files.as_ref().unwrap().children().is_empty());
    assert!(c.data().lfn_to_sfn_paths.is_empty());
}

/// New card replaces the old one (`:337-344`)
#[test]
fn test_reinserted_while_present() {
    let c = card();
    c.answer(listing(&["A~1.GCO 10 \"a.gcode\""]));
    c.card.update_card().unwrap();
    let (detached, _d) = collect(&c.card.sd_detached_signal);
    c.card
        .sd_inserted(&fired(&SD_PRESENT_REGEX, "echo:SD card ok"))
        .unwrap();
    assert_eq!(detached.lock().unwrap().len(), 1);
    assert_eq!(c.data().sd_state, SDState::Initialising);
}

/// The flag is stored (`:347-350`)
#[test]
fn test_flash_air() {
    let c = card();
    c.card.set_flash_air(true);
    assert!(c.data().is_flash_air);
}

// --- special menu ---

/// `MENU` (`:355`)
const MENU: [&str; 2] = ["DIR_ENTER: /MENU~1/ \"PrusaLink menu\"", "DIR_EXIT"];

/// The menu folder gets the setready file and is not listed (`:358-367`)
#[test]
fn test_menu_is_hidden_and_prepared() {
    let c = card();
    let (found, _f) = collect(&c.card.menu_found_signal);
    c.answer(listing(&[MENU[0], MENU[1], "A~1.GCO 10 \"a.gcode\""]));
    c.card.update_card().unwrap();
    assert_eq!(*found.lock().unwrap(), vec!["menu~1".to_owned()]);
    assert!(
        c.data()
            .files
            .as_ref()
            .unwrap()
            .get(&["PrusaLink menu"])
            .is_none()
    );
    assert_eq!(
        c.sent()[1..],
        [
            "M28 menu~1/setready.g".to_owned(),
            "M84".to_owned(),
            "M29".to_owned()
        ]
    );
}

/// Nothing is written when the file is there (`:370-375`)
#[test]
fn test_menu_with_the_file_already() {
    let c = card();
    let parser = parse(&MENU);
    child(&parser.tree, "PrusaLink menu")
        .add("SETREADY.G", false)
        .unwrap();
    c.card.handle_special_menu(&parser).unwrap();
    assert!(c.sent().is_empty());
}

/// Nothing happens without the folder (`:378-382`)
#[test]
fn test_no_menu() {
    let c = card();
    let (found, _f) = collect(&c.card.menu_found_signal);
    c.card
        .handle_special_menu(&parse(&["A~1.GCO 10 \"a.gcode\""]))
        .unwrap();
    assert!(found.lock().unwrap().is_empty());
}

/// A file named like the menu is not a menu (`:385-389`)
#[test]
fn test_menu_name_is_a_file() {
    let c = card();
    let (found, _f) = collect(&c.card.menu_found_signal);
    c.card
        .handle_special_menu(&parse(&["M~1.GCO 10 \"PrusaLink menu\""]))
        .unwrap();
    assert!(found.lock().unwrap().is_empty());
}

// --- test_sdk_augmentation.py: SDFile ---

/// The `tree` fixture (`test_sdk_augmentation.py:16-21`): SD card tree with a folder
fn tree() -> File {
    let root = File::new("SD Card", true, None, Map::new());
    add_directory(&root, &PurePath::new("/"), "folder", "FOLDER~1", vec![]).unwrap();
    root
}

/// The file is read only and remembers the short name (`:24-31`)
#[test]
fn test_add_file_to_root() {
    let tree = tree();
    add_file(
        &tree,
        &PurePath::new("/"),
        "a.gcode",
        "A~1.GCO",
        vec![("size", json!(5))],
    )
    .unwrap();
    let node = tree.get(&["a.gcode"]).unwrap();
    assert_eq!(node.attrs()["read_only"], true);
    assert_eq!(node.attrs()["sfn"], "A~1.GCO");
    assert_eq!(node.attrs()["size"], 5);
    assert!(!node.is_dir());
}

/// The file is added under the folder (`:34-38`)
#[test]
fn test_add_file_to_folder() {
    let tree = tree();
    add_file(
        &tree,
        &PurePath::new("/folder"),
        "b.gcode",
        "B~1.GCO",
        vec![],
    )
    .unwrap();
    assert!(tree.get(&["folder", "b.gcode"]).is_some());
    assert!(tree.get(&["folder"]).unwrap().is_dir());
}

/// Hidden folders are not in the tree (`:41-45`)
#[test]
fn test_add_to_hidden_path_is_ignored() {
    let tree = tree();
    add_file(
        &tree,
        &PurePath::new("/.hidden"),
        "c.gcode",
        "C~1.GCO",
        vec![],
    )
    .unwrap();
    assert!(tree.get(&[".hidden"]).is_none());
}

/// The parent has to exist (`:48-52`)
#[test]
fn test_add_to_missing_folder() {
    let tree = tree();
    let error = add_file(
        &tree,
        &PurePath::new("/missing"),
        "d.gcode",
        "D~1.GCO",
        vec![],
    )
    .unwrap_err();
    assert_eq!(error.class_name(), "FileNotFoundError");
}

/// `calendar.timegm` on the epoch and a leap day.
#[test]
fn timegm_known_values() {
    assert_eq!(timegm((1970, 1, 1, 0, 0, 0)), 0);
    assert_eq!(timegm((2024, 2, 29, 12, 30, 0)), 1709209800);
}

/// Section E2 proved by running PrusaLink: `identical_to_prusalink` sends the same cases through
/// `driver_sd_card.py` (PrusaLink's own `FileTreeParser` and `SDCard`, with SDFile) and through
/// ours, and compares, after each operation, the result or the error, the log (what is enqueued,
/// the handlers, the five signals with the trees they carry) and the card's data without its
/// times.
mod compare {
    use serde_json::{Value, json};

    use super::*;
    use crate::ports::prusalink::python;
    use crate::ports::prusalink::regular_expressions as regexes;
    use crate::ports::prusalink::serial_parser::{RegexPairing, re_match};

    type Log = Arc<Mutex<Vec<Value>>>;

    fn push(log: &Log, entry: Value) {
        log.lock().unwrap().push(entry);
    }

    struct AnsweringQueue {
        log: Log,
        answers: Mutex<VecDeque<Vec<String>>>,
    }

    impl SerialQueue for AnsweringQueue {
        fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
            push(
                &self.log,
                json!(["enqueue", instruction.message(), to_front]),
            );
            instruction.sent();
            let answer = self.answers.lock().unwrap().pop_front().unwrap_or_default();
            for line in answer {
                let regex = &instruction.capturing_regexps[0];
                if let Some(captures) = re_match(regex, &line) {
                    instruction.output_captured(Arc::new(Match::new(regex, &captures)));
                }
            }
            instruction.confirm(true);
        }

        fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
            for instruction in instruction_list {
                self.enqueue_one(instruction, to_front);
            }
        }
    }

    struct NamedParser {
        log: Log,
        handlers: Mutex<Vec<(&'static str, Handler)>>,
    }

    fn name_of(regex: &Regex) -> &'static str {
        if regex.as_str() == regexes::SD_PRESENT_REGEX.as_str() {
            "SD_PRESENT_REGEX"
        } else {
            assert_eq!(regex.as_str(), regexes::SD_EJECTED_REGEX.as_str());
            "SD_EJECTED_REGEX"
        }
    }

    impl Parser for NamedParser {
        fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
            let name = name_of(regexp);
            push(&self.log, json!(["add", name]));
            self.handlers.lock().unwrap().push((name, handler.clone()));
            Ok(())
        }

        fn remove_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
            Ok(())
        }
    }

    fn tree(node: Option<&File>) -> Value {
        match node {
            None => Value::Null,
            Some(node) => json!({
                "name": node.name(), "is_dir": node.is_dir(), "attrs": node.attrs(),
                "children": node.children().iter().map(|c| tree(Some(c))).collect::<Vec<_>>(),
            }),
        }
    }

    fn parsed(parser: &FileTreeParser) -> Value {
        json!({
            "tree": tree(Some(&parser.tree)), "lfn_to_sfn": map(&parser.lfn_to_sfn_paths),
            "sfn_to_lfn": map(&parser.sfn_to_lfn_paths), "mixed_to_lfn": map(&parser.mixed_to_lfn_paths),
        })
    }

    fn matches(lines: &[&str]) -> Vec<Arc<Match>> {
        lines
            .iter()
            .map(|line| {
                let captures = re_match(&LFN_CAPTURE, line).expect("a listing line");
                Arc::new(Match::new(&LFN_CAPTURE, &captures))
            })
            .collect()
    }

    /// An `IndexMap` of paths as a JSON object, in its order
    fn map(paths: &indexmap::IndexMap<String, String>) -> Value {
        Value::Object(paths.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
    }

    fn error(error: &PyErr) -> Value {
        json!([error.class_name(), error.message()])
    }

    fn run_case(case: &Value) -> Vec<Value> {
        let log: Log = Arc::new(Mutex::new(vec![]));
        let queue = Arc::new(AnsweringQueue {
            log: log.clone(),
            answers: Mutex::new(VecDeque::new()),
        });
        let parser = Arc::new(NamedParser {
            log: log.clone(),
            handlers: Mutex::new(vec![]),
        });
        let mut model = Model::new();
        model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
            base_state: State::Idle,
            printing_state: None,
            override_state: None,
            last_state: State::Idle,
            current_state: State::Idle,
            state_history: VecDeque::new(),
            awaiting_error_reason: false,
        })));
        let model = Arc::new(Mutex::new(model));
        let card = SDCard::new(queue.clone(), parser.clone(), model.clone()).unwrap();

        let l = log.clone();
        let updated: Arc<Receiver<Option<File>>> =
            Arc::new(move |t: &Option<File>| push(&l, json!(["tree_updated", tree(t.as_ref())])));
        card.tree_updated_signal.connect(&updated, false);
        let l = log.clone();
        let changed: Arc<Receiver<SDState>> =
            Arc::new(move |s: &SDState| push(&l, json!(["state_changed", s.value()])));
        card.state_changed_signal.connect(&changed, false);
        let l = log.clone();
        let attached: Arc<Receiver<Option<File>>> =
            Arc::new(move |t: &Option<File>| push(&l, json!(["attached", tree(t.as_ref())])));
        card.sd_attached_signal.connect(&attached, false);
        let l = log.clone();
        let detached: Arc<Receiver<()>> = Arc::new(move |_: &()| push(&l, json!(["detached"])));
        card.sd_detached_signal.connect(&detached, false);
        let l = log.clone();
        let menu: Arc<Receiver<String>> =
            Arc::new(move |sfn: &String| push(&l, json!(["menu_found", sfn])));
        card.menu_found_signal.connect(&menu, false);

        let state = || {
            let data = card.data.lock().unwrap();
            json!({
                "sd_state": data.sd_state.value(),
                "expecting_insertion": data.expecting_insertion,
                "invalidated": data.invalidated, "is_flash_air": data.is_flash_air,
                "files": tree(data.files.as_ref()), "lfn_to_sfn": map(&data.lfn_to_sfn_paths),
                "sfn_to_lfn": map(&data.sfn_to_lfn_paths), "mixed_to_lfn": map(&data.mixed_to_lfn_paths),
            })
        };
        let take = || std::mem::take(&mut *log.lock().unwrap());
        let mut steps = vec![json!([null, take(), state()])];
        for op in case["ops"].as_array().unwrap() {
            let kind = op[0].as_str().unwrap();
            let strings = |value: &Value| -> Vec<String> {
                value
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s.as_str().unwrap().to_owned())
                    .collect()
            };
            let result: Result<Value, PyErr> = (|| {
                match kind {
                    "parse" => {
                        let mut lines = vec!["Begin file list".to_owned()];
                        lines.extend(strings(&op[1]));
                        lines.push("End file list".to_owned());
                        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                        return Ok(parsed(&FileTreeParser::new(matches(&lines))?));
                    }
                    "parse_raw" => {
                        let lines = strings(&op[1]);
                        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                        return Ok(parsed(&FileTreeParser::new(matches(&lines))?));
                    }
                    "answer" => queue.answers.lock().unwrap().push_back(strings(&op[1])),
                    "update" => card.update_card()?,
                    "decide_presence" => card.decide_presence()?,
                    "line" => {
                        let name = op[1].as_str().unwrap();
                        let regex: &Regex = if name == "SD_PRESENT_REGEX" {
                            &regexes::SD_PRESENT_REGEX
                        } else {
                            &regexes::SD_EJECTED_REGEX
                        };
                        let handler = parser
                            .handlers
                            .lock()
                            .unwrap()
                            .iter()
                            .rev()
                            .find(|(n, _)| *n == name)
                            .map(|(_, h)| h.clone())
                            .unwrap();
                        let line = op[2].as_str().unwrap();
                        handler(&Fired {
                            sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
                            r#match: re_match(regex, line).map(|c| Arc::new(Match::new(regex, &c))),
                        });
                    }
                    "current_state" => {
                        model
                            .lock()
                            .unwrap()
                            .state_manager
                            .as_ref()
                            .unwrap()
                            .lock()
                            .unwrap()
                            .current_state = op[1].as_str().unwrap().parse().unwrap();
                    }
                    "set_flash_air" => card.set_flash_air(op[1].as_bool().unwrap()),
                    "invalidate" => card.data.lock().unwrap().invalidated = true,
                    other => panic!("unknown operation {other}"),
                }
                Ok(Value::Null)
            })();
            let result = match result {
                Ok(value) => value,
                Err(e) => error(&e),
            };
            steps.push(json!([result, take(), state()]));
        }
        steps
    }

    /// FAT date 2024-01-02 03:04:06, as PrusaLink's test prints it (`tests/test_sd_card.py:35`)
    const M_TIME: &str = "0x58221883";

    /// The cases: PrusaLink's own tests (`tests/test_sd_card.py`) as operations: listings with
    /// files, directories, times, long and repeated names, unexpected output, the special menu;
    /// the card inserted, found, ejected and re-initialised.
    fn cases() -> Vec<Value> {
        let long_name = "a".repeat(60);
        let ops = |ops: Value| json!({ "ops": ops });
        vec![
            ops(json!([
                ["parse", []],
                [
                    "parse",
                    [format!("/A~1.GCO {M_TIME} 1234 \"My file.gcode\"")]
                ],
                ["parse", ["A~1.GCO 1234"]],
                [
                    "parse",
                    [
                        "DIR_ENTER: /DIR~1/ \"Long dir\"",
                        "/DIR~1/A~1.GCO 10 \"a.gcode\"",
                        "DIR_ENTER: /DIR~1/SUB~1/ \"Sub\"",
                        "/DIR~1/SUB~1/B~1.GCO 20 \"b.gcode\"",
                        "DIR_EXIT",
                        "/DIR~1/C~1.GCO 30 \"c.gcode\"",
                        "DIR_EXIT",
                        "D~1.GCO 40 \"d.gcode\""
                    ]
                ],
                [
                    "parse",
                    [
                        format!("A~1.GCO 10 \"{long_name}\""),
                        format!("DIR_ENTER: /DIR~1/ \"{long_name}\""),
                        "DIR_EXIT"
                    ]
                ],
                ["parse", ["DIR_EXIT", "A~1.GCO 1 \"a.gcode\""]],
                [
                    "parse",
                    ["A~1.GCO 1 \"same.gcode\"", "B~1.GCO 1 \"same.gcode\""]
                ],
                ["parse_raw", ["A~1.GCO 1 \"a.gcode\""]],
                ["parse_raw", ["Begin file list", "A~1.GCO 1 \"a.gcode\""]],
                ["parse", ["A~1.G 5 \"a.g\"", "B~1.GCO 6 \"b.gcode\""]],
            ])),
            // the card found by its files, then ejected and inserted again
            ops(json!([
                ["update"],
                [
                    "answer",
                    ["Begin file list", "A~1.GCO 10 \"a.gcode\"", "End file list"]
                ],
                ["invalidate"],
                ["update"],
                ["update"],
                ["line", "SD_EJECTED_REGEX", "echo:SD card released"],
                ["update"],
                ["line", "SD_PRESENT_REGEX", "echo:SD card ok"],
                [
                    "answer",
                    ["Begin file list", "B~1.GCO 20 \"b.gcode\"", "End file list"]
                ],
                ["update"],
            ])),
            // an empty card: its presence decided with M21, ok or failing
            ops(json!([
                ["answer", ["Begin file list", "End file list"]],
                ["answer", ["echo:SD card ok"]],
                ["update"],
                ["line", "SD_PRESENT_REGEX", "echo:SD card ok"],
                ["answer", ["echo:SD init fail"]],
                ["decide_presence"],
                ["answer", []],
                ["decide_presence"],
            ])),
            ops(json!([
                ["answer", ["Begin file list", "End file list"]],
                ["answer", ["Error:openRoot failed"]],
                ["update"],
                ["invalidate"],
                ["update"],
                ["set_flash_air", true],
            ])),
            // not while printing; the special menu found, with and without its file
            ops(json!([
                ["current_state", "PRINTING"],
                ["update"],
                ["current_state", "IDLE"],
                [
                    "answer",
                    [
                        "Begin file list",
                        "DIR_ENTER: /MENU~1/ \"PrusaLink menu\"",
                        "DIR_EXIT",
                        "A~1.GCO 10 \"a.gcode\"",
                        "End file list"
                    ]
                ],
                ["update"],
                ["invalidate"],
                [
                    "answer",
                    [
                        "Begin file list",
                        "DIR_ENTER: /MENU~1/ \"PrusaLink menu\"",
                        "/MENU~1/SETREADY.G 1 \"SETREADY.G\"",
                        "DIR_EXIT",
                        "End file list"
                    ]
                ],
                ["update"],
                ["invalidate"],
                [
                    "answer",
                    [
                        "Begin file list",
                        "M~1.GCO 10 \"PrusaLink menu\"",
                        "End file list"
                    ]
                ],
                ["update"],
            ])),
            // a card inserted while present: removed and initialised again
            ops(json!([
                [
                    "answer",
                    ["Begin file list", "A~1.GCO 10 \"a.gcode\"", "End file list"]
                ],
                ["update"],
                ["line", "SD_PRESENT_REGEX", "echo:SD card ok"],
                ["line", "SD_PRESENT_REGEX", "echo:SD init fail"],
                ["answer", ["Begin file list", "End file list"]],
                ["update"],
            ])),
        ]
    }

    #[test]
    fn identical_to_prusalink() {
        let cases = cases();
        let Some(theirs) = python::run(
            include_str!("../driver_sd_card.py"),
            &json!({ "cases": cases }),
        ) else {
            return;
        };
        for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
            let ours = run_case(case);
            let their = their.as_array().unwrap();
            assert_eq!(their.len(), ours.len(), "case {number}");
            for (step, (t, o)) in their.iter().zip(&ours).enumerate() {
                let op = if step == 0 {
                    json!("__init__")
                } else {
                    case["ops"][step - 1].clone()
                };
                assert_eq!(t, o, "case {number} step {step}: {op}");
            }
        }
    }
}
