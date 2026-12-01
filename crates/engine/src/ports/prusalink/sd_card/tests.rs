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
