//! Who a run's key names. One place judges it: [`RunKeys::identify`]. The door's gate and angzarr's gate both ask it, and nothing else
//! decides who calls; one key for all runners would take the place of the table here and nowhere else.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use bearer_token::{Token, TokenDigest};

/// The caller a key names: the run it was made for, the session of that run, and the worker of it where there is one. A runner of the old
/// core speaks for its worker alone (`session` is empty); a runner of the new core speaks for its session alone, and for its worker
/// only where the run has one (`worker` is empty for a one-off request).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunCaller {
    pub worker: String,
    pub session: String,
    pub run: String,
}

impl RunCaller {
    /// The name its attachment is held under: its worker where it has one, else its run. [inferred] The run of the new core is one
    /// life, so a second attachment of the same run replaces the first as a worker's does.
    pub fn attached_as(&self) -> &str {
        if self.worker.is_empty() {
            &self.run
        } else {
            &self.worker
        }
    }
}

/// The keys of the runs that live, by digest: the token itself is never kept here. A key ends with its run ([`RunKeys::revoke`]).
#[derive(Clone, Default)]
pub struct RunKeys {
    held: Arc<Mutex<BTreeMap<String, (TokenDigest, RunCaller)>>>,
    /// The runs whose end is on record: their key still names them, so that what the runner has yet to deliver of the run is let through,
    /// and it opens nothing else.
    ended: Arc<Mutex<BTreeSet<String>>>,
    /// The runs whose key was shown to this daemon: their runner is alive, whether it is attached just now or not (it is on its way back
    /// to a daemon that was away). Of this daemon's life only: nothing of it is kept.
    heard: Arc<Mutex<BTreeSet<String>>>,
}

impl RunKeys {
    pub fn new() -> RunKeys {
        RunKeys::default()
    }

    /// `token` is the key of `caller`'s run from now until it is revoked. A run has one key: a second replaces the first.
    pub fn admit(&self, token: &Token, caller: RunCaller) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(caller.run.clone(), (token.digest(), caller));
    }

    /// The run has ended: its key goes on naming it (a runner delivers the last of the run's events after its end), but is no key for a
    /// command, a fact or a subscription any more. Asked twice, it does nothing the second time.
    pub fn end(&self, run: &str) {
        if self.has_key(run) {
            self.ended
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(run.to_owned());
        }
    }

    /// Whether the run's end is on record and its key is still held, for what the runner has yet to deliver.
    pub fn is_ended(&self, run: &str) -> bool {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(run)
    }

    fn has_key(&self, run: &str) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(run)
    }

    /// Whether the run's key was shown to this daemon: its runner is alive.
    pub fn was_heard(&self, run: &str) -> bool {
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(run)
    }

    /// The run's key ends: what it opened is shut at the next call.
    pub fn revoke(&self, run: &str) {
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(run);
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(run);
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(run);
    }

    /// Whether the run's key is still admitted, for a run that has not ended.
    pub fn has(&self, run: &str) -> bool {
        self.has_key(run) && !self.is_ended(run)
    }

    /// Whom `bearer` (the text after `Bearer `) names, or nobody. Every key is compared, in constant time for each, so that the time
    /// says nothing of which one was near.
    pub fn identify(&self, bearer: &str) -> Option<RunCaller> {
        let token = Token::from_text(bearer).ok()?;
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let mut found = None;
        for (digest, caller) in held.values() {
            if digest.matches(&token) {
                found = Some(caller.clone());
            }
        }
        if let Some(caller) = &found {
            self.heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(caller.run.clone());
        }
        found
    }
}

impl std::fmt::Debug for RunKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunKeys(redacted)")
    }
}
