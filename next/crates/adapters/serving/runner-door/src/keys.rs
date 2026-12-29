//! Who a run's key names. One place judges it: [`RunKeys::identify`]. The door's gate and angzarr's gate both ask it, and nothing else
//! decides who calls; one key for all runners would take the place of the table here and nowhere else.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use bearer_token::{Token, TokenDigest};

/// The caller a key names: the run it was made for and the worker of that run. A runner speaks for this worker alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunCaller {
    pub worker: String,
    pub run: String,
}

/// The keys of the runs that live, by digest: the token itself is never kept here. A key ends with its run ([`RunKeys::revoke`]).
#[derive(Clone, Default)]
pub struct RunKeys {
    held: Arc<Mutex<BTreeMap<String, (TokenDigest, RunCaller)>>>,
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

    /// The run's key ends: what it opened is shut at the next call.
    pub fn revoke(&self, run: &str) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(run);
    }

    /// Whether the run's key is still admitted.
    pub fn has(&self, run: &str) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(run)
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
        found
    }
}

impl std::fmt::Debug for RunKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunKeys(redacted)")
    }
}
