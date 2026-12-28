//! What a watcher is shown next: a pure rule over what it has been shown (its cursor), the turns that ended since, and the text of the turn
//! that runs. No store, no clock, no wait; the keeper reads the three and waits for a change when the answer is nothing.
//!
//! - Each turn that ended is shown after its pieces and once. A turn's pieces are the first `pieces` bytes of its text as the run
//!   recorded them; those the watcher holds (the cursor's offset) are not sent again.
//! - A turn whose pieces the daemon does not yet hold is waited for while its run lives, since its runner tells them. When no run lives
//!   and the daemon let the text go, what the watcher lacks is the turn's own text from its offset on, from the transcript (else from the
//!   run's record, else said to be left out), so that nothing is missing and nothing is shown twice. The order that guarantees it: a turn
//!   is shown ended only from the transcript's row, so a turn that ended just now and is not yet in it is not shown at all yet, and then
//!   comes whole; the daemon's text is an accelerator and is never what ends a turn.
//! - A watcher that comes late begins at the start of the turn that runs: what ended before is not shown.

use worker_ports::{WatchCursor, WatchItem};

use crate::open_text::Open;

pub use worker_list::Ended;

/// The whole text of a turn as the run's own record holds it, read when its runner is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub run: String,
    pub turn: u32,
    pub text: String,
}

/// What is known when the watcher asks.
#[derive(Debug)]
pub struct Known<'a> {
    /// The turns that ended after the cursor, oldest first; for a first call, none: it begins at the running turn.
    pub ended: &'a [Ended],
    /// The sequence of the last turn that ended, for a first call.
    pub last: i64,
    /// What the worker's runner told of its latest turn.
    pub open: Option<&'a Open>,
    /// Whether that turn has ended too (the transcript holds it).
    pub open_ended: bool,
    /// Whether a run of the worker lives: its runner will tell what is missing.
    pub live: bool,
    pub closed: bool,
    /// The record's text of the ended turns that lack their text in the daemon, for runs whose runner is gone.
    pub recorded: &'a [Recorded],
}

/// The marker that the worker's copy of a long text carries where it was cut (`runner-app`'s `worker_copy`).
const CUT_AT: &str = "\n[cut here:";

const BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// The fingerprint of a turn's shown bytes, `bytes` more of them after those that `check` stands for (none shown: 0).
pub fn fingerprint(check: u64, bytes: &str) -> u64 {
    let mut hash = if check == 0 { BASIS } else { check };
    for byte in bytes.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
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
        let mut check = if same { cursor.check } else { 0 };
        let held = known
            .open
            .filter(|open| open.run == ended.run && open.turn == ended.turn)
            .map_or(0, |open| open.text.len() as u64);
        if ended.pieces > have.max(held) && known.live {
            // The runner has more to tell of this turn than the daemon holds: it is shown when it arrives.
            let upto = held.max(have);
            if upto > have {
                if let Some(shown) = piece(known.open, have, upto) {
                    check = fingerprint(check, &shown);
                    items.push(WatchItem::Piece(shown));
                }
                cursor.run.clone_from(&ended.run);
                cursor.turn = ended.turn;
                cursor.offset = upto;
                cursor.check = check;
            }
            return finish(items, cursor, known);
        }
        let mut covered = held.min(ended.pieces).max(have);
        if covered > have {
            if let Some(shown) = piece(known.open, have, covered) {
                check = fingerprint(check, &shown);
                items.push(WatchItem::Piece(shown));
            }
        }
        if covered < ended.pieces && covered > 0 {
            covered = made_up(&mut items, ended, covered, &mut check, known);
        }
        items.push(WatchItem::Turn {
            how: ended.how,
            text: ended.text.clone(),
            // Not printed again when some of it was shown; with none shown the whole text is its own.
            shown: covered > 0,
        });
        cursor.after = ended.sequence;
        cursor.run.clear();
        cursor.turn = 0;
        cursor.offset = 0;
        cursor.check = 0;
    }
    if let Some(open) = known.open.filter(|_| !known.open_ended) {
        let same = cursor.run == open.run && cursor.turn == open.turn;
        let have = if same { cursor.offset } else { 0 };
        let check = if same { cursor.check } else { 0 };
        let upto = open.text.len() as u64;
        cursor.check = check;
        if upto > have {
            if let Some(shown) = piece(Some(open), have, upto) {
                cursor.check = fingerprint(check, &shown);
                items.push(WatchItem::Piece(shown));
            }
        }
        cursor.run.clone_from(&open.run);
        cursor.turn = open.turn;
        cursor.offset = upto;
    }
    finish(items, cursor, known)
}

/// What a watcher lacks of an ended turn whose text the daemon no longer holds, from `from` on up to the turn's pieces: the turn's own text
/// in the transcript, then the run's record if its runner is gone, each only where it is the same words (the fingerprint of what was
/// shown is that of its start) and falls on characters, and where the worker's copy was not cut short. What neither supplies is said to be
/// left out. Returns how far the turn is shown.
fn made_up(
    items: &mut Vec<WatchItem>,
    ended: &Ended,
    from: u64,
    check: &mut u64,
    known: &Known<'_>,
) -> u64 {
    let pieces = usize::try_from(ended.pieces).unwrap_or(usize::MAX);
    let mut from = usize::try_from(from).unwrap_or(0);
    let copy = ended
        .text
        .find(CUT_AT)
        .map_or(ended.text.as_str(), |at| &ended.text[..at]);
    let record = known
        .recorded
        .iter()
        .find(|r| r.run == ended.run && r.turn == ended.turn)
        .map(|r| r.text.as_str());
    for text in [Some(copy), record].into_iter().flatten() {
        if from >= pieces {
            break;
        }
        let upto = pieces.min(text.len());
        let Some(rest) = text.get(from..upto).filter(|rest| !rest.is_empty()) else {
            continue;
        };
        let start = text.get(..from).unwrap_or_default();
        if *check != fingerprint(0, start) && !(*check == 0 && from == 0) {
            continue;
        }
        *check = fingerprint(*check, rest);
        items.push(WatchItem::Piece(rest.to_owned()));
        from = upto;
    }
    if from < pieces {
        items.push(WatchItem::Left);
    }
    from as u64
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
fn piece(open: Option<&Open>, from: u64, to: u64) -> Option<String> {
    let text = &open?.text;
    let (from, to) = (usize::try_from(from).ok()?, usize::try_from(to).ok()?);
    text.get(from..to)
        .filter(|piece| !piece.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
#[path = "watching.test.rs"]
mod tests;
