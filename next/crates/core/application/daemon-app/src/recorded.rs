//! What a run's kept record says, read when its runner is gone: the turns it finished, the turn it was cut off in (its pieces), and how
//! it ended. A fold over the run's events; the pages are decoded where the run's domain is known.

use angzarr_embedded::v1::EventPage;
use angzarr_embedded::Payload as _;
use prost::Message as _;
use run::domain::{RunEvent, RunOver};
use words::domain::TurnEnd;

/// A turn that ended, as the run recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub turn: u32,
    pub messages: Vec<String>,
    pub how: TurnEnd,
    pub text: String,
}

/// The turn that was open when the record ends: what it was given and the pieces it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    pub turn: u32,
    pub messages: Vec<String>,
    pub text: String,
}

/// What a run's record holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recorded {
    pub finished: Vec<Finished>,
    pub cut: Option<Cut>,
    pub over: Option<RunOver>,
    /// The messages the run handed over to its agent, in order, whatever became of their turns.
    pub handed: Vec<String>,
}

/// The events of the pages, in order. A page that does not decode, or that is no event of a run, is left out.
pub fn events_of(pages: &[Vec<u8>]) -> Vec<RunEvent> {
    pages
        .iter()
        .filter_map(|bytes| EventPage::decode(bytes.as_slice()).ok())
        .filter_map(|page| {
            angzarr_embedded::angzarr_router::page_event(&page)
                .and_then(|any| RunEvent::from_any(any).ok())
        })
        .collect()
}

/// What `events` say: the finished turns, a turn that was begun and not ended (with the pieces it wrote), and the end.
pub fn recorded(events: &[RunEvent]) -> Recorded {
    let mut out = Recorded::default();
    let mut open: Option<Cut> = None;
    let mut ended = 0u32;
    for event in events {
        match event {
            RunEvent::TurnStarted(e) => {
                open = Some(Cut {
                    turn: ended + 1,
                    messages: e.messages.clone(),
                    text: String::new(),
                });
            }
            RunEvent::TextWritten(e) => {
                let cut = open.get_or_insert_with(|| Cut {
                    turn: e.turn,
                    messages: Vec::new(),
                    text: String::new(),
                });
                if cut.turn == e.turn && e.offset == cut.text.len() as u64 {
                    cut.text.push_str(&e.text);
                }
            }
            RunEvent::TurnEnded(e) => {
                ended = ended.max(e.turn);
                out.finished.push(Finished {
                    turn: e.turn,
                    messages: e.messages.clone(),
                    how: e.how,
                    text: e.text.clone(),
                });
                open = None;
            }
            RunEvent::MessageHandedOver(e) => {
                for id in std::iter::once(&e.message).chain(&e.following) {
                    if !out.handed.contains(id) {
                        out.handed.push(id.clone());
                    }
                }
            }
            RunEvent::RunOver(e) => out.over = Some(e.clone()),
            _ => {}
        }
    }
    out.cut = open.filter(|cut| !cut.text.is_empty() || !cut.messages.is_empty());
    out
}

#[cfg(test)]
#[path = "recorded.test.rs"]
mod tests;
