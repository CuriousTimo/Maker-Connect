//! PrusaLink's `tests/test_print_stat_doubler.py` (`171148ce`), test by test. The polling records
//! each `print_info_handler` call.

use fancy_regex::Regex;

use super::*;
use crate::ports::prusalink::serial_parser::{RegexPairing, re_match};

#[derive(Default)]
struct Polling {
    received: Mutex<Vec<Vec<Arc<Match>>>>,
}

impl PrintInfoHandler for Polling {
    fn print_info_handler(&self, matches: &[Arc<Match>]) -> Result<(), PyErr> {
        self.received.lock().unwrap().push(matches.to_vec());
        Ok(())
    }
}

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

fn fired(regex: &Regex, line: &str) -> Fired {
    Fired {
        sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
        r#match: re_match(regex, line).map(|c| Arc::new(Match::new(regex, &c))),
    }
}

/// `SILENT` (`:14-16`)
fn silent() -> Fired {
    fired(
        &PRINT_INFO_REGEX,
        "SILENT MODE: Percent done: 10; print time remaining in mins: 5; Change in mins: -1",
    )
}

/// `NORMAL` (`:17-19`)
fn normal() -> Fired {
    fired(
        &PRINT_INFO_REGEX,
        "NORMAL MODE: Percent done: 11; print time remaining in mins: 6; Change in mins: 2",
    )
}

/// `make()` (`:22-25`): The doubler and its collaborators
fn make() -> (Arc<PrintStatDoubler>, FakeParser, Arc<Polling>) {
    let parser = FakeParser::default();
    let polling = Arc::new(Polling::default());
    let doubler = PrintStatDoubler::new(&parser, polling.clone()).unwrap();
    (doubler, parser, polling)
}

/// Both kinds of lines are listened to (`:28-33`)
#[test]
fn test_handlers_registered() {
    let (_, parser, _) = make();
    assert_eq!(
        *parser.added.lock().unwrap(),
        vec![
            PRINT_INFO_REGEX.as_str().to_owned(),
            CONFIRMATION_REGEX.as_str().to_owned()
        ]
    );
}

/// The pair of lines goes to the polling together (`:36-46`)
#[test]
fn test_pair_is_passed_along() {
    let (doubler, _, polling) = make();
    let (silent, normal) = (silent(), normal());
    doubler.matched(&silent);
    assert!(polling.received.lock().unwrap().is_empty());
    doubler.matched(&normal);
    let received = polling.received.lock().unwrap();
    assert_eq!(received.len(), 1);
    assert!(Arc::ptr_eq(
        &received[0][0],
        silent.r#match.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        &received[0][1],
        normal.r#match.as_ref().unwrap()
    ));
    assert!(doubler.matches.lock().unwrap().is_empty());
}

/// The line without a pair is forgotten on the next confirmation (`:49-57`)
#[test]
fn test_confirmation_drops_a_lonely_line() {
    let (doubler, _, polling) = make();
    doubler.matched(&silent());
    doubler.reset(&fired(&CONFIRMATION_REGEX, "ok"));
    assert!(doubler.matches.lock().unwrap().is_empty());
    doubler.matched(&normal());
    assert!(polling.received.lock().unwrap().is_empty());
}
