use super::*;
use worker_ports::TurnHow;

fn open(turn: u32, text: &str) -> Open {
    Open {
        run: "s.1".into(),
        turn,
        text: text.into(),
    }
}

fn ended(sequence: i64, turn: u32, pieces: u64, text: &str) -> Ended {
    Ended {
        sequence,
        run: "s.1".into(),
        turn,
        pieces,
        how: TurnHow::Answered,
        text: text.into(),
    }
}

fn known<'a>(ended: &'a [Ended], open: Option<&'a Open>, open_ended: bool) -> Known<'a> {
    Known {
        ended,
        last: ended.last().map_or(0, |e| e.sequence),
        open,
        open_ended,
        live: true,
        closed: false,
        recorded: &[],
    }
}

fn pieces(items: &[WatchItem]) -> Vec<&str> {
    items
        .iter()
        .filter_map(|i| match i {
            WatchItem::Piece(p) => Some(p.as_str()),
            _ => None,
        })
        .collect()
}

/// RUN-WATCH-001: a watcher that comes in the middle of a turn begins at the start of that turn, not at what ended before it.
#[test]
fn a_late_watcher_begins_at_the_start_of_the_turn_that_runs() {
    let before = [ended(3, 1, 0, "an old answer")];
    let o = open(2, "one");
    let (items, cursor) = next(&WatchCursor::default(), &known(&before, Some(&o), false));
    assert_eq!(items, vec![WatchItem::Piece("one".into())]);
    assert_eq!((cursor.after, cursor.turn, cursor.offset), (3, 2, 3));
}

/// What was shown is not shown again, and what came after it is: in order, each once.
#[test]
fn the_pieces_after_the_cursor_come_once_and_in_order() {
    let o = open(1, "one two");
    let (_, cursor) = next(
        &WatchCursor::default(),
        &known(&[], Some(&open(1, "one")), false),
    );
    let (items, cursor) = next(&cursor, &known(&[], Some(&o), false));
    assert_eq!(pieces(&items), ["one two"[3..].to_owned().as_str()]);
    let (items, _) = next(&cursor, &known(&[], Some(&o), false));
    assert!(items.is_empty(), "nothing is repeated: {items:?}");
}

/// A turn that ended after its pieces were shown is told as shown, once, and its text is not the watcher's to print again; the pieces
/// the watcher lacked of it come first.
#[test]
fn a_turn_that_ended_is_shown_after_its_missing_pieces_and_its_text_is_not_repeated() {
    let (_, cursor) = next(
        &WatchCursor::default(),
        &known(&[], Some(&open(1, "two ")), false),
    );
    let done = [ended(1, 1, 9, "two tests")];
    let o = open(1, "two tests");
    let (items, cursor) = next(&cursor, &known(&done, Some(&o), true));
    assert_eq!(
        items,
        vec![
            WatchItem::Piece("tests".into()),
            WatchItem::Turn {
                how: TurnHow::Answered,
                text: "two tests".into(),
                shown: true
            }
        ]
    );
    assert_eq!(cursor.after, 1);
    let (items, _) = next(&cursor, &known(&done, Some(&o), true));
    assert!(items.is_empty());
}

/// A turn of a worker that types: no pieces, so the turn's text is its own to show.
#[test]
fn a_turn_without_pieces_is_shown_with_its_text() {
    let done = [ended(1, 1, 0, "the tests pass")];
    let (_, cursor) = next(
        &WatchCursor::default(),
        &Known {
            ended: &[],
            last: 0,
            ..known(&[], None, false)
        },
    );
    let (items, _) = next(&cursor, &known(&done, None, false));
    assert_eq!(
        items,
        vec![WatchItem::Turn {
            how: TurnHow::Answered,
            text: "the tests pass".into(),
            shown: false
        }]
    );
}

/// While its run lives a turn is not shown ended before the pieces that its runner has still to tell have come; with no run alive it is,
/// with its text, as not shown unless the watcher showed some of it (then its words are not shown twice).
#[test]
fn a_turn_waits_for_pieces_its_runner_still_tells_and_is_shown_whole_when_none_will() {
    let done = [ended(1, 1, 9, "two tests")];
    let o = open(1, "two ");
    let (_, cursor) = next(
        &WatchCursor::default(),
        &Known {
            ended: &[],
            last: 0,
            ..known(&[], None, false)
        },
    );
    let (items, cursor) = next(&cursor, &known(&done, Some(&o), true));
    assert_eq!(items, vec![WatchItem::Piece("two ".into())]);
    assert_eq!(cursor.after, 0, "the turn is not shown ended yet");
    let mut gone = known(&done, Some(&o), true);
    gone.live = false;
    let (items, _) = next(&cursor, &gone);
    assert_eq!(
        items.last(),
        Some(&WatchItem::Turn {
            how: TurnHow::Answered,
            text: "two tests".into(),
            shown: true
        })
    );
}

/// A closed worker ends the watch, after what was left to show.
#[test]
fn a_closed_worker_ends_the_watch_when_nothing_is_left() {
    let mut k = known(&[], None, false);
    k.closed = true;
    let (items, _) = next(&WatchCursor::default(), &k);
    assert_eq!(items, vec![WatchItem::Closed]);
}

/// A watcher that showed part of a turn is shown the rest of it, and not the whole again, when the daemon let the turn's text go with its run.
#[test]
fn a_turn_whose_text_was_let_go_is_not_shown_twice() {
    let (_, cursor) = next(
        &WatchCursor::default(),
        &known(&[], Some(&open(1, "two ")), false),
    );
    let done = [ended(1, 1, 9, "two tests")];
    let mut gone = known(&done, None, true);
    gone.live = false;
    let (items, _) = next(&cursor, &gone);
    assert_eq!(
        items,
        vec![
            WatchItem::Piece("tests".into()),
            WatchItem::Turn {
                how: TurnHow::Answered,
                text: "two tests".into(),
                shown: true
            }
        ]
    );
}

// --- what a watcher lacks of a turn that ended after the daemon let its text go (RUN-WATCH-001: nothing missing) -------------------------------------

use crate::watching::Recorded;

/// A watcher that showed `shown` of the open turn, and its cursor.
fn watcher_of(shown: &str) -> WatchCursor {
    let (_, begun) = next(
        &WatchCursor::default(),
        &known(&[], Some(&open(1, "")), false),
    );
    let o = open(1, shown);
    next(&begun, &known(&[], Some(&o), false)).1
}

fn gone_known<'a>(done: &'a [Ended], recorded: &'a [Recorded]) -> Known<'a> {
    let mut k = known(done, None, true);
    k.live = false;
    k.recorded = recorded;
    k
}

fn turn_text(items: &[WatchItem]) -> Vec<String> {
    items
        .iter()
        .map(|i| match i {
            WatchItem::Piece(p) => format!("piece {p}"),
            WatchItem::Turn { shown, .. } => format!("turn shown={shown}"),
            WatchItem::Left => "left".to_owned(),
            WatchItem::Closed => "closed".to_owned(),
        })
        .collect()
}

/// Disconnected in the turn, the turn ended, the daemon restarted (its text is gone) and the runner is gone: what the watcher lacks is
/// the turn's text from its offset on, from the transcript, once.
#[test]
fn what_the_watcher_lacks_of_an_ended_turn_is_its_text_from_the_cursor_on() {
    let cursor = watcher_of("two ");
    let done = [ended(1, 1, 9, "two tests")];
    let (items, after) = next(&cursor, &gone_known(&done, &[]));
    assert_eq!(turn_text(&items), ["piece tests", "turn shown=true"]);
    let (again, _) = next(&after, &gone_known(&done, &[]));
    assert!(again.is_empty(), "nothing twice: {again:?}");
}

/// The same with the runner there: it will tell what the daemon lacks, so the turn is not shown ended before that, and then it is.
#[test]
fn with_the_runner_there_the_turn_waits_for_its_text_and_then_shows_the_rest_once() {
    let cursor = watcher_of("two ");
    let done = [ended(1, 1, 9, "two tests")];
    let mut live = known(&done, None, true);
    live.live = true;
    let (items, cursor) = next(&cursor, &live);
    assert!(items.is_empty(), "{items:?}");
    let o = open(1, "two tests");
    let (items, _) = next(&cursor, &known(&done, Some(&o), true));
    assert_eq!(turn_text(&items), ["piece tests", "turn shown=true"]);
}

/// A worker's copy that was cut for length lacks what the watcher lacks: the run's record has it if its runner is gone, and if not the
/// output says that a part was left out.
#[test]
fn a_cut_copy_is_made_up_from_the_record_or_said_to_be_left_out() {
    let cut =
        "two \n[cut here: the worker's copy holds 4 of the 9 bytes; the run's record is whole]";
    let cursor = watcher_of("tw");
    let done = [ended(1, 1, 9, cut)];
    let record = [Recorded {
        run: "s.1".into(),
        turn: 1,
        text: "two tests".into(),
    }];
    let (items, _) = next(&cursor, &gone_known(&done, &record));
    assert_eq!(
        turn_text(&items),
        ["piece o ", "piece tests", "turn shown=true"]
    );
    let (items, _) = next(&cursor, &gone_known(&done, &[]));
    assert_eq!(turn_text(&items), ["piece o ", "left", "turn shown=true"]);
}

/// Words that are not those the watcher was shown (the fingerprint of what it showed is not that of the text's start) and an offset that
/// is no character boundary are not made up with: the output says that a part was left out.
#[test]
fn another_text_or_no_character_boundary_is_said_to_be_left_out() {
    let cursor = watcher_of("one ");
    let done = [ended(1, 1, 9, "two tests")];
    let (items, _) = next(&cursor, &gone_known(&done, &[]));
    assert_eq!(turn_text(&items), ["left", "turn shown=true"]);
    let cursor = watcher_of("caf");
    let done = [ended(1, 1, 6, "caf\u{e9}s!")];
    let (items, _) = next(&cursor, &gone_known(&done, &[]));
    assert_eq!(turn_text(&items), ["piece \u{e9}s", "turn shown=true"]);
    let mut middle = watcher_of("caf");
    middle.offset = 4;
    let (items, _) = next(&middle, &gone_known(&done, &[]));
    assert_eq!(turn_text(&items), ["left", "turn shown=true"]);
}

/// A second watcher from the beginning of the running turn is shown all of it, and the first, which was ahead, is shown no word twice.
#[test]
fn a_second_watcher_from_the_beginning_and_the_first_ahead_are_each_shown_once() {
    let o = open(1, "two tests");
    let first = watcher_of("two ");
    let (second_items, second) = next(&WatchCursor::default(), &known(&[], Some(&o), false));
    assert_eq!(turn_text(&second_items), ["piece two tests"]);
    let (first_items, first) = next(&first, &known(&[], Some(&o), false));
    assert_eq!(turn_text(&first_items), ["piece tests"]);
    let done = [ended(1, 1, 9, "two tests")];
    let (a, _) = next(&first, &gone_known(&done, &[]));
    let (b, _) = next(&second, &gone_known(&done, &[]));
    assert_eq!(turn_text(&a), ["turn shown=true"]);
    assert_eq!(turn_text(&b), ["turn shown=true"]);
}
