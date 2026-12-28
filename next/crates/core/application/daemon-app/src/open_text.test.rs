use super::*;

/// What a runner tells again is held once, and what it tells after a gap is not held: the answer says what is held, so that the runner
/// tells the rest.
#[test]
fn a_text_told_twice_is_held_once_and_a_gap_holds_nothing() {
    let texts = OpenTexts::default();
    assert_eq!(texts.tell("s", "s.1", 1, 0, "one ").text, "one ");
    assert_eq!(texts.tell("s", "s.1", 1, 0, "one ").text, "one ");
    assert_eq!(texts.tell("s", "s.1", 1, 10, "far").text, "one ");
    assert_eq!(texts.tell("s", "s.1", 1, 2, "e two").text, "one two");
}

/// A later turn begins its own text, an earlier one is not held again, and a daemon that holds none (it restarted) is told the whole.
#[test]
fn a_later_turn_replaces_the_text_and_an_earlier_one_does_not() {
    let texts = OpenTexts::default();
    texts.tell("s", "s.1", 1, 0, "first");
    let second = texts.tell("s", "s.1", 2, 0, "second");
    assert_eq!((second.turn, second.text.as_str()), (2, "second"));
    let late = texts.tell("s", "s.1", 1, 0, "first");
    assert_eq!((late.turn, late.text.as_str()), (2, "second"));
    let next_run = texts.tell("s", "s.2", 1, 0, "again");
    assert_eq!(
        (next_run.run.as_str(), next_run.text.as_str()),
        ("s.2", "again")
    );
    assert_eq!(texts.of("other"), None);
}

/// Whoever waits is told when text is added, and not when nothing was.
#[test]
fn a_waiting_watcher_is_told_of_new_text_only() {
    let texts = OpenTexts::default();
    let mut changes = texts.changes();
    texts.tell("s", "s.1", 1, 0, "a");
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    texts.tell("s", "s.1", 1, 0, "a");
    assert!(!changes.has_changed().unwrap());
}

/// What a worker's runner told is held only while it is needed: not after the run it was told in has ended, nor after the worker is closed,
/// and what a later run told is not taken with the earlier run's.
#[test]
fn the_text_goes_with_its_run_and_with_the_worker() {
    let texts = OpenTexts::default();
    texts.tell("s", "s.1", 1, 0, "one");
    texts.forget_run("s", "s.1");
    assert_eq!(texts.of("s"), None);
    texts.tell("s", "s.2", 1, 0, "two");
    texts.forget_run("s", "s.1");
    assert_eq!(texts.of("s").map(|o| o.text), Some("two".to_owned()));
    texts.forget("s");
    assert_eq!(texts.of("s"), None);
}
