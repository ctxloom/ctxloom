use super::*;
use seat_ports::TurnHow;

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

/// A turn of a seat that types: no pieces, so the turn's text is its own to show.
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

/// A closed seat ends the watch, after what was left to show.
#[test]
fn a_closed_seat_ends_the_watch_when_nothing_is_left() {
    let mut k = known(&[], None, false);
    k.closed = true;
    let (items, _) = next(&WatchCursor::default(), &k);
    assert_eq!(items, vec![WatchItem::Closed]);
}

/// A watcher that showed part of a turn is not shown the whole of it again when the daemon let the turn's text go with its run.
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
        vec![WatchItem::Turn {
            how: TurnHow::Answered,
            text: "two tests".into(),
            shown: true
        }]
    );
}
