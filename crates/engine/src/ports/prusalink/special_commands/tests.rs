//! PrusaLink's `tests/test_special_commands.py` (`171148ce`), test by test. The command queue is
//! a [`Queue`] that counts `do_command(SetReady())`; the parser remembers the handlers.
//!
//! **Not covered:** `test_set_ready_failure_is_logged`'s `InterestingLogRotator.trigger` check
//! (module doc); the failure itself is checked not to break the caller.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fancy_regex::Regex;

use super::*;
use crate::ports::prusalink::blinker::Receiver;
use crate::ports::prusalink::serial_parser::RegexPairing;

/// The `queue` fixture (`:28-31`)
#[derive(Default)]
struct Queue {
    calls: AtomicUsize,
    fail: AtomicBool,
}

impl SetReadyQueue for Queue {
    fn do_set_ready(&self) -> Result<(), String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return Err("failed".to_owned());
        }
        Ok(())
    }
}

/// The `parser` fixture (`:22-25`): only remembers the handlers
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

/// The `commands` fixture (`:34-39`): with a menu folder 'menu'
fn commands() -> (Arc<SpecialCommands>, Arc<Queue>) {
    let queue = Arc::new(Queue::default());
    let commands = SpecialCommands::new(&FakeParser::default(), queue.clone()).unwrap();
    commands.menu_folder_found("menu");
    (commands, queue)
}

fn fired(regex: &Regex, line: &str) -> Fired {
    let captures = super::super::serial_parser::re_match(regex, line);
    Fired {
        sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
        r#match: captures.map(|captures| Arc::new(Match::new(regex, &captures))),
    }
}

/// `opened(path)` (`:42-44`): The match of a line about opening a file
fn opened(path: &str) -> Fired {
    fired(&OPEN_RESULT_REGEX, &format!("File opened: {path} Size: 5"))
}

/// `START` (`:47`)
fn start() -> Fired {
    fired(&START_PRINT_REGEX, "echo:enqueing \"M24\"")
}

/// `DONE` (`:48`)
fn done() -> Fired {
    fired(&PRINT_DONE_REGEX, "Done printing file")
}

/// `listen(signal)` (`:51-55`): Collects the matches sent through the signal
fn listen(
    signal: &Signal<Option<Arc<Match>>>,
) -> (
    Arc<Mutex<Vec<Option<Arc<Match>>>>>,
    Arc<Receiver<Option<Arc<Match>>>>,
) {
    let received = Arc::new(Mutex::new(vec![]));
    let into = received.clone();
    let receiver: Arc<Receiver<Option<Arc<Match>>>> = Arc::new(move |m| {
        into.lock().unwrap().push(m.clone());
    });
    signal.connect(&receiver, false);
    (received, receiver)
}

/// The three kinds of lines are handled (`:58-65`)
#[test]
fn test_handlers_registered() {
    let parser = FakeParser::default();
    SpecialCommands::new(&parser, Arc::new(Queue::default())).unwrap();
    assert_eq!(
        *parser.added.lock().unwrap(),
        vec![
            OPEN_RESULT_REGEX.as_str().to_owned(),
            START_PRINT_REGEX.as_str().to_owned(),
            PRINT_DONE_REGEX.as_str().to_owned(),
        ]
    );
}

/// The folder is known while the card is inserted (`:68-72`)
#[test]
fn test_menu_folder_lifetime() {
    let (commands, _) = commands();
    assert_eq!(commands.menu_folder_sfn().as_deref(), Some("menu"));
    commands.menu_folder_gone();
    assert_eq!(commands.menu_folder_sfn(), None);
}

/// Only the known file in the menu folder is special (`:75-85`)
#[test]
fn test_open_is_special() {
    let (commands, _) = commands();
    for (path, special) in [
        ("/MENU/SETREADY.G", true),
        ("/menu/setready.g", true),
        ("/menu/other.g", false),
        ("/other/setready.g", false),
        ("setready.g", false),
    ] {
        assert_eq!(
            commands.open_is_special(opened(path).r#match.as_deref()),
            special,
            "{path}"
        );
    }
}

/// A failed open has no file name (`:88-92`)
#[test]
fn test_open_failed_is_not_special() {
    let (commands, _) = commands();
    let failed = fired(&OPEN_RESULT_REGEX, "open failed, File: x.");
    assert!(!commands.open_is_special(failed.r#match.as_deref()));
}

/// Without the menu folder nothing is special (`:95-99`)
#[test]
fn test_open_without_menu_is_not_special() {
    let (commands, _) = commands();
    commands.menu_folder_gone();
    assert!(!commands.open_is_special(opened("/menu/setready.g").r#match.as_deref()));
}

/// Files we do not care about are passed to the others (`:102-108`)
#[test]
fn test_ordinary_file_is_passed_along() {
    let (commands, _) = commands();
    let (received, _r) = listen(&commands.open_result_signal);
    let file = opened("/gcodes/a.gcode");
    commands.handle_file(&file);
    let received = received.lock().unwrap();
    assert_eq!(received.len(), 1);
    assert!(Arc::ptr_eq(
        received[0].as_ref().unwrap(),
        file.r#match.as_ref().unwrap()
    ));
    assert_eq!(commands.current(), None);
}

/// The menu file is not passed along, the command is prepared (`:111-117`)
#[test]
fn test_special_file_is_held_back() {
    let (commands, _) = commands();
    let (received, _r) = listen(&commands.open_result_signal);
    commands.handle_file(&opened("/menu/setready.g"));
    assert!(received.lock().unwrap().is_empty());
    assert_eq!(commands.current(), Some(SpecialCommand::SetReady));
    assert!(commands.detected_at() > 0.0);
}

/// The start of print is passed along (`:120-124`)
#[test]
fn test_start_of_ordinary_print() {
    let (commands, _) = commands();
    let (received, _r) = listen(&commands.start_print_signal);
    commands.handle_start(&start());
    assert_eq!(received.lock().unwrap().len(), 1);
}

/// The start of the menu file print is held back (`:127-136`)
#[test]
fn test_start_of_special_print() {
    let (commands, _) = commands();
    let (received, _r) = listen(&commands.start_print_signal);
    commands.handle_file(&opened("/menu/setready.g"));
    commands.set_detected_at(commands.detected_at() - 0.5 * CMD_TIMEOUT as f64);
    let before = commands.detected_at();
    commands.handle_start(&start());
    assert!(received.lock().unwrap().is_empty());
    assert!(commands.current().is_some());
    assert!(commands.detected_at() > before);
}

/// The prepared command expired (`:139-146`)
#[test]
fn test_start_after_timeout() {
    let (commands, _) = commands();
    let (received, _r) = listen(&commands.start_print_signal);
    commands.handle_file(&opened("/menu/setready.g"));
    commands.set_detected_at(commands.detected_at() - CMD_TIMEOUT as f64 - 1.0);
    commands.handle_start(&start());
    assert_eq!(received.lock().unwrap().len(), 1);
    assert_eq!(commands.current(), None);
}

/// When the placeholder is done, the command runs (`:149-157`)
#[test]
fn test_done_runs_the_command() {
    let (commands, queue) = commands();
    let (received, _r) = listen(&commands.print_done_signal);
    commands.handle_file(&opened("/menu/setready.g"));
    commands.handle_done(&done());
    assert_eq!(queue.calls.load(Ordering::SeqCst), 1);
    assert!(received.lock().unwrap().is_empty());
    assert_eq!(commands.current(), None);
}

/// The end of an ordinary print is passed along (`:160-165`)
#[test]
fn test_done_of_ordinary_print() {
    let (commands, queue) = commands();
    let (received, _r) = listen(&commands.print_done_signal);
    commands.handle_done(&done());
    assert_eq!(received.lock().unwrap().len(), 1);
    assert_eq!(queue.calls.load(Ordering::SeqCst), 0);
}

/// The failing command does not break the parser thread (`:168-174`)
#[test]
fn test_set_ready_failure() {
    let (commands, queue) = commands();
    queue.fail.store(true, Ordering::SeqCst);
    commands.set_ready();
    assert_eq!(queue.calls.load(Ordering::SeqCst), 1);
}
