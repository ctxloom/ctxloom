//! What a watcher is shown next: a pure rule over what it has been shown (its cursor), the turns that ended since, and the text of the turn
//! that runs. No store, no clock, no wait; the keeper reads the three and waits for a change when the answer is nothing.
//!
//! - Each turn that ended is shown after its pieces and once. A turn's pieces are the first `pieces` bytes of its text as the run
//!   recorded them; those the watcher holds (the cursor's offset) are not sent again.
//! - A turn whose pieces the daemon does not yet hold is waited for while its run lives, since its runner tells them; when no run lives
//!   the turn is shown with its whole text and as not shown, which the watcher prints.
//! - A watcher that comes late begins at the start of the turn that runs: what ended before is not shown.

use seat_ports::{WatchCursor, WatchItem};

use crate::open_text::Open;

pub use seat_list::Ended;

/// What is known when the watcher asks.
#[derive(Debug)]
pub struct Known<'a> {
    /// The turns that ended after the cursor, oldest first; for a first call, none: it begins at the running turn.
    pub ended: &'a [Ended],
    /// The sequence of the last turn that ended, for a first call.
    pub last: i64,
    /// What the seat's runner told of its latest turn.
    pub open: Option<&'a Open>,
    /// Whether that turn has ended too (the transcript holds it).
    pub open_ended: bool,
    /// Whether a run of the seat lives: its runner will tell what is missing.
    pub live: bool,
    pub closed: bool,
}

/// The items to show and the cursor that follows them.
pub fn next(cursor: &WatchCursor, known: &Known<'_>) -> (Vec<WatchItem>, WatchCursor) {
    let mut cursor = cursor.clone();
    let mut items = Vec::new();
    if !cursor.begun {
        cursor = WatchCursor {
            begun: true,
            after: known.last,
            ..WatchCursor::default()
        };
    }
    let after = cursor.after;
    for ended in known.ended.iter().filter(|e| e.sequence > after) {
        let same = cursor.run == ended.run && cursor.turn == ended.turn;
        let have = if same { cursor.offset } else { 0 };
        let held = known
            .open
            .filter(|open| open.run == ended.run && open.turn == ended.turn)
            .map_or(0, |open| open.text.len() as u64);
        if ended.pieces > have.max(held) && known.live {
            // The runner has more to tell of this turn than the daemon holds: it is shown when it arrives.
            let upto = held.max(have);
            if upto > have {
                items.extend(piece(known.open, have, upto));
                cursor.run.clone_from(&ended.run);
                cursor.turn = ended.turn;
                cursor.offset = upto;
            }
            return finish(items, cursor, known);
        }
        let covered = held.min(ended.pieces).max(have);
        if covered > have {
            items.extend(piece(known.open, have, covered));
        }
        items.push(WatchItem::Turn {
            how: ended.how,
            text: ended.text.clone(),
            // Not printed again when the watcher has shown some of it: what the daemon no longer holds of it (its run ended and its text
            // was let go) is not made up by the whole text, which would show the same words twice.
            shown: (ended.pieces > 0 && covered >= ended.pieces) || have > 0,
        });
        cursor.after = ended.sequence;
        cursor.run.clear();
        cursor.turn = 0;
        cursor.offset = 0;
    }
    if let Some(open) = known.open.filter(|_| !known.open_ended) {
        let same = cursor.run == open.run && cursor.turn == open.turn;
        let have = if same { cursor.offset } else { 0 };
        let upto = open.text.len() as u64;
        if upto > have {
            items.extend(piece(Some(open), have, upto));
        }
        cursor.run.clone_from(&open.run);
        cursor.turn = open.turn;
        cursor.offset = upto;
    }
    finish(items, cursor, known)
}

fn finish(
    mut items: Vec<WatchItem>,
    cursor: WatchCursor,
    known: &Known<'_>,
) -> (Vec<WatchItem>, WatchCursor) {
    if known.closed && items.is_empty() {
        items.push(WatchItem::Closed);
    }
    (items, cursor)
}

/// The bytes of the open turn's text from `from` to `to`, if they are held and fall on characters.
fn piece(open: Option<&Open>, from: u64, to: u64) -> Option<WatchItem> {
    let text = &open?.text;
    let (from, to) = (usize::try_from(from).ok()?, usize::try_from(to).ok()?);
    text.get(from..to)
        .filter(|piece| !piece.is_empty())
        .map(|piece| WatchItem::Piece(piece.to_owned()))
}

#[cfg(test)]
#[path = "watching.test.rs"]
mod tests;
