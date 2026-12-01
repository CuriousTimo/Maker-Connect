//! PrusaLink's `tests/test_carousel.py` (`171148ce`): Tests of the LCD Printer component.
//! `time()` is [`time`], given to what reads it (`carousel.rs`); a `Screen` is its [`ScreenId`].

use std::collections::BTreeSet;

use super::*;
use crate::ports::prusalink::util::time;

/// `list(screen.lines())`
fn lines(carousel: &mut Carousel, screen: ScreenId) -> Vec<LCDLine> {
    let screen = &mut carousel.screens[screen];
    screen.start_lines();
    let mut out = vec![];
    while let Some(line) = screen.next_line(time()) {
        out.push(line);
    }
    out
}

fn set(screens: &[ScreenId]) -> BTreeSet<ScreenId> {
    screens.iter().copied().collect()
}

/// Test that the LCDLine object works as expected
#[test]
fn test_line() {
    let mut line = LCDLine::new(
        "Derpy is best pony",
        5.0,
        true,
        Some(vec!["M300 S900 P1".to_owned()]),
        time(),
    );
    assert_eq!(line.text, "Derpy is best pony");
    assert_eq!(line.delay, 5.0);
    assert!(line.resets_idle);
    assert!(line.ends_at > time() + 4.5);
    assert_eq!(line.chime_gcode, vec!["M300 S900 P1".to_owned()]);
    line.ends_at = time() + 1.0;
    line.reset_end(time());
    assert!(line.ends_at > time() + 4.5);
}

/// Tests that a screen with set text outputs the correct lines with the right properties
/// attached
#[test]
fn test_screen_lines() {
    let screen = 0;
    let mut carousel = Carousel::new(vec![Screen::new(false, None, 0)]);
    carousel.set_text(
        screen,
        "I tried searching for an interesting text and got sidetracked.",
        1.0,
        3.0,
        3,
        5.0,
    );
    let lines_ = lines(&mut carousel, screen);
    let first = &lines_[0];
    let second = &lines_[1];
    let second_to_last = &lines_[lines_.len() - 2];
    let last = &lines_[lines_.len() - 1];
    assert_eq!(first.text, "I tried searching f");
    assert_eq!(first.delay, 4.0);
    assert_eq!(second.text, "ried searching for ");
    assert_eq!(second.delay, 1.0);
    assert_eq!(second_to_last.text, "and got sidetracked");
    assert_eq!(second_to_last.delay, 1.0);
    assert_eq!(last.text, "nd got sidetracked.");
    assert_eq!(last.delay, 6.0);
    assert_eq!(lines_.len(), 16);

    carousel.set_text(screen, "A", 1.0, 0.0, 10, 0.0);
    let line = &lines(&mut carousel, screen)[0];
    assert_eq!(line.text, "A");
    assert_eq!(line.delay, 1.0);
}

/// Tests that the bigger priority gets shown and smaller gets hidden
#[test]
fn test_priority() {
    let (screen_a, screen_b, screen_c) = (0, 1, 2);
    let mut carousel = Carousel::new(vec![
        Screen::new(true, None, 1),
        Screen::new(true, None, 2),
        Screen::new(true, None, 3),
    ]);
    carousel.set_text_default(screen_a, "A");
    carousel.set_text_default(screen_b, "B");
    carousel.set_text_default(screen_c, "C");
    carousel.set_priority(screen_a, 1);
    carousel.set_priority(screen_b, 2);
    carousel.set_priority(screen_c, 2);

    carousel.enable(screen_b, false);
    assert_eq!(carousel.active_set, set(&[screen_b]));
    carousel.enable(screen_a, false);
    assert_eq!(carousel.active_set, set(&[screen_b]));
    carousel.enable(screen_c, false);
    assert_eq!(carousel.active_set, set(&[screen_b, screen_c]));
    carousel.set_priority(screen_a, 3);
    assert_eq!(carousel.active_set, set(&[screen_a]));
    carousel.disable(screen_a);
    assert_eq!(carousel.active_set, set(&[screen_b, screen_c]));
    assert_eq!(carousel.active_screens, vec![screen_b, screen_c]);
    carousel.set_priority(screen_a, 2);
    carousel.enable(screen_a, false);
    assert_eq!(carousel.active_set, set(&[screen_a, screen_b, screen_c]));
    assert_eq!(carousel.active_screens, vec![screen_a, screen_b, screen_c]);
}

/// Tests the get_next output
#[test]
fn test_lines() {
    let (screen_a, screen_b, screen_c) = (0, 1, 2);
    let mut carousel = Carousel::new(vec![
        Screen::new(false, None, 1),
        Screen::new(true, Some(vec!["M300 S900 P1".to_owned()]), 2),
        Screen::new(true, None, 3),
    ]);
    carousel.set_text_default(screen_a, "A");
    carousel.set_text_default(screen_b, "B");
    carousel.set_text_default(screen_c, "C");
    carousel.set_priority(screen_a, 2);
    carousel.set_priority(screen_b, 2);
    carousel.set_priority(screen_c, 1);
    carousel.enable(screen_a, false);
    carousel.enable(screen_b, false);
    carousel.enable(screen_c, false);

    let text = |carousel: &mut Carousel| carousel.get_next(time()).unwrap().text;
    let chime = |carousel: &mut Carousel| carousel.get_next(time()).unwrap().chime_gcode;

    // Test normal operation, shows lines in order
    let a_line = carousel.get_next(time()).unwrap();
    assert_eq!(a_line.text, "A");
    assert!(!a_line.resets_idle);
    let b_line = carousel.get_next(time()).unwrap();
    assert_eq!(b_line.text, "B");
    assert_eq!(b_line.chime_gcode, vec!["M300 S900 P1".to_owned()]); // and chimes
    assert!(b_line.resets_idle);
    // This time around it shouldn't chime
    assert_eq!(text(&mut carousel), "A");
    // Second time around, it should not chime
    assert_eq!(chime(&mut carousel), Vec::<String>::new());
    // messages have priority
    carousel.add_message(LCDLine::plain("asdf", time()));
    assert_eq!(text(&mut carousel), "asdf");
    // Setting a hidden Screen does not rewind
    assert_eq!(text(&mut carousel), "A");
    carousel.set_text_default(screen_c, "Not C");
    assert_eq!(text(&mut carousel), "B");
    assert_eq!(text(&mut carousel), "A");
    // setting a shown screen rewinds
    carousel.set_text_default(screen_b, "Very much B");
    assert_eq!(text(&mut carousel), "A");
    assert_eq!(text(&mut carousel), "Very much B");
    carousel.disable(screen_a);
    // Enabling again does not reset the chime
    carousel.enable(screen_b, false);
    assert_eq!(chime(&mut carousel), Vec::<String>::new());
    carousel.disable(screen_b);
    carousel.enable(screen_b, false);
    assert_eq!(chime(&mut carousel), vec!["M300 S900 P1".to_owned()]);
    carousel.disable(screen_b);
    carousel.enable(screen_c, false);
    assert_eq!(text(&mut carousel), "Not C");
    carousel.disable(screen_a);
    carousel.disable(screen_c);
    assert!(carousel.get_next(time()).is_none());
}
