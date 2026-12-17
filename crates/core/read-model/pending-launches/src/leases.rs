//! The leases open on the runs of this store (P5, pattern 3 of the
//! messages-only design), folded from the run streams: the answer to "which
//! runs does somebody still say it is looking after, and who", which the
//! daemon's start reads to grant each open lease its grace, `ctxloom
//! shutdown` reads to find the live frontends, and a hook's liveness question
//! reads in place of probing a lock file.
//!
//! A lease is open from its `LeaseTaken` until its `LeaseReleased` or its
//! run's `RunEnded`; a renewal and a grace change nothing listed (the
//! scheduler holds the instant it runs out). A purge's tombstone forgets the
//! run. A run enqueued and never leased is not listed: it holds nothing.

use std::collections::BTreeMap;

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::v1::{event_page, EventBook};
use angzarr_embedded::{Payload, PayloadError};
use runs::RunEvent;

/// One open lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenLease {
    /// The run's session, as the run names it, and its incarnation.
    pub session: String,
    pub incarnation: u32,
    /// Who holds it, as the holder named itself (`frontend:4242`,
    /// `daemon:17`).
    pub holder: String,
    /// How long it lasts from each take, renewal or grace.
    pub ttl_seconds: u32,
    /// Whether the run's runner was started: what its lapse ends the run as
    /// (runner loss), as against a run still owed a runner (orphaned).
    pub started: bool,
}

/// One run's lease as the stream says it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Held {
    pub(crate) session: String,
    pub(crate) incarnation: u32,
    pub(crate) lease: Option<(String, u32)>,
    pub(crate) started: bool,
    pub(crate) ended: bool,
}

/// The open leases, folded from the run streams.
#[derive(Default)]
pub struct Leases {
    runs: BTreeMap<Vec<u8>, Held>,
}

impl Leases {
    /// An empty model.
    pub fn new() -> Leases {
        Leases::default()
    }

    /// Fold `book`, one run stream's events after the last projected of it.
    pub fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let root = book
            .cover
            .as_ref()
            .and_then(|cover| cover.root.as_ref())
            .map(|root| root.value.to_vec())
            .unwrap_or_default();
        for page in &book.pages {
            if tombstone::is(page) {
                self.forget(&root);
            } else if let Some(event_page::Body::Event(event)) = &page.body {
                self.fold(&root, RunEvent::from_any(event)?);
            }
        }
        Ok(())
    }

    /// What the model holds of the run stream `root`.
    pub(crate) fn held(&self, root: &[u8]) -> Option<&Held> {
        self.runs.get(root)
    }

    /// The run stream `root` as it stood: what a start restores.
    pub(crate) fn restore(&mut self, root: Vec<u8>, held: Held) {
        self.runs.insert(root, held);
    }

    /// The run stream `root` was purged: what the model held of it goes.
    pub(crate) fn forget(&mut self, root: &[u8]) {
        self.runs.remove(root);
    }

    /// One event of the run stream `root`.
    pub(crate) fn fold(&mut self, root: &[u8], event: RunEvent) {
        match event {
            RunEvent::RunEnqueued(enqueued) => {
                self.runs.insert(
                    root.to_vec(),
                    Held {
                        session: enqueued.session,
                        incarnation: enqueued.incarnation,
                        ..Held::default()
                    },
                );
            }
            RunEvent::LeaseTaken(taken) => {
                if let Some(held) = self.runs.get_mut(root) {
                    held.lease = Some((taken.holder, taken.ttl_seconds));
                }
            }
            RunEvent::LeaseRenewed(renewed) => {
                if let Some((_, ttl)) = self.runs.get_mut(root).and_then(|h| h.lease.as_mut()) {
                    *ttl = renewed.ttl_seconds;
                }
            }
            RunEvent::LeaseReleased(_) => {
                if let Some(held) = self.runs.get_mut(root) {
                    held.lease = None;
                }
            }
            RunEvent::RunnerStartedRecorded(_) => {
                if let Some(held) = self.runs.get_mut(root) {
                    held.started = true;
                }
            }
            RunEvent::RunEnded(_) => {
                if let Some(held) = self.runs.get_mut(root) {
                    held.ended = true;
                }
            }
            _ => {}
        }
    }

    /// The open leases, ordered by session then incarnation.
    pub fn open(&self) -> Vec<OpenLease> {
        let mut open: Vec<OpenLease> = self
            .runs
            .values()
            .filter(|held| !held.ended)
            .filter_map(|held| {
                held.lease.as_ref().map(|(holder, ttl)| OpenLease {
                    session: held.session.clone(),
                    incarnation: held.incarnation,
                    holder: holder.clone(),
                    ttl_seconds: *ttl,
                    started: held.started,
                })
            })
            .collect();
        open.sort_by(|a, b| (&a.session, a.incarnation).cmp(&(&b.session, b.incarnation)));
        open
    }
}

#[cfg(test)]
#[path = "leases.test.rs"]
mod tests;
