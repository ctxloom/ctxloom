//! The one-shots the daemon hosts (U4, T7; owner s4-Q8: the engine's TURN
//! command, through the one launcher and the one `Launch`). A one-shot is
//! `run_application::Runs::one_shot` run in the daemon, over its one store,
//! in the environment its client sent (S7): planned, enqueued (its checks
//! the run's, ruling 73), its name claimed and its session minted, its
//! session's lock and its run's held by the daemon, its engine started and
//! its one turn taken, its end recorded, its checkout let go. The root runs
//! each on a thread of its own ([`OneShotHost`]); this is what the API and
//! the launcher share of them:
//!
//! - [`OneShots::create`]: the run hosted, answered once it is placed (its
//!   client then watches it) or ended before that. The answer is the call's
//!   own reply, on a channel local to the call;
//! - the hosting thread tells its run's watchers what the run noticed, its
//!   reply and its end by RECORDING them on the run's own stream
//!   ([`RunRecord::report`]); a watch tails that stream (`RunTail`), so a
//!   client that watched none, or stopped watching, changes nothing: the run
//!   goes on to its end (owner s4-Q7), and a daemon that did not host it
//!   serves its watch as well;
//! - a stop is `RequestStop` on the same stream, which the hosting thread
//!   follows (`stop_requested`) and answers by stopping its engine: its tree
//!   asked to stop, then killed after the grace, and its end the stop's
//!   (`run-application-stopped`, 128 plus the signal's number).
//!   [`Told::stopping`] tells the end why.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use agent_feed_port::Recorded;
use client_args::Flags;
use daemon_proto::v1;
use run_application::{Done, Placement};
use run_control::{Answer, OneShot};

use crate::reports::events_of;

/// How long a stopped one-shot's tree has before it is killed (the
/// launcher's `stop_grace`), as its client is told.
pub const STOP_GRACE_MS: u32 = 5_000;

/// The signal a one-shot the daemon stops of its own is stopped as (its
/// end, `--even-if-live`, or a drain's period passed): its client exits
/// 128 plus its number.
pub const STOP_SIGNAL: &str = "SIGTERM";

/// The project a hosted one-shot is in, as the daemon's index knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostProject {
    pub id: String,
    pub harp: String,
    pub root: String,
}

/// A one-shot to host: its project (none: its client named none), where
/// and in what its client runs (S7), and what it asks.
#[derive(Clone, Debug, Default)]
pub struct HostRequest {
    pub project: Option<HostProject>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub flags: Flags,
    pub request: OneShot,
    /// The client's program (owner, 2026-11-18): what the run's hooks and
    /// statusline run and its engine's `PATH` leads with; none, the
    /// daemon's own.
    pub program: Option<crate::Program>,
    /// Who holds the run's lease from its enqueue (`frontend:<pid>`), as the
    /// client names itself; none, the daemon's own.
    pub holder: Option<String>,
}

/// What hosts a one-shot: the root's, which runs it on a thread of its own
/// over the daemon's store, telling `told` where it was placed and how it
/// ended; the thread is the runner's own, joined when the daemon exits.
pub trait OneShotHost: Send + Sync {
    fn host(&self, request: HostRequest, told: Told) -> Option<JoinHandle<()>>;
}

/// What a hosted one-shot's `create` waits for.
enum Heard {
    Placed(Placement),
    Ended(Vec<v1::RunEvent>),
}

/// What a hosted one-shot tells the daemon of itself: where it was placed,
/// and how it ended.
#[derive(Clone)]
pub struct Told {
    /// The creating call's own reply (a rendezvous within one call, not a
    /// hand-off between components): placed, or ended before it was; the
    /// creator is unparked when it is filled.
    reply: Arc<Mutex<Option<Heard>>>,
    creator: std::thread::Thread,
    placed: Arc<Mutex<Option<Placement>>>,
}

impl Told {
    /// It was placed: its run and session made, its engine about to start.
    pub fn placed(&self, placement: &Placement) {
        *self.placed.lock().unwrap_or_else(PoisonError::into_inner) = Some(placement.clone());
        self.answer(Heard::Placed(placement.clone()));
    }

    fn answer(&self, heard: Heard) {
        *self.reply.lock().unwrap_or_else(PoisonError::into_inner) = Some(heard);
        self.creator.unpark();
    }

    /// It is over. A run that was placed ended on its own stream (its end is
    /// the `RunEnded` its host recorded, and its watchers tail it); one that
    /// was not is told to the call that asked for it.
    pub fn done(&self, done: Done<Answer>) {
        let placed = self
            .placed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        if !placed {
            self.answer(Heard::Ended(events_of(
                &done,
                done.result
                    .as_ref()
                    .ok()
                    .map(|answer| answer.answer.as_str()),
            )));
        }
    }
}

/// What a `create` came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Created {
    /// Placed: watch it by its run.
    Placed(Placement),
    /// Over before it was placed: what it noticed, then its end.
    Ended(Vec<v1::RunEvent>),
}

/// The one-shots the daemon hosts: the threads that run them, which it
/// counts and joins; everything else about a run is its stream's.
pub struct OneShots {
    host: Box<dyn OneShotHost>,
    /// The hosting threads, the runner's own: counted for the daemon's
    /// idleness and joined when it exits.
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl OneShots {
    pub fn new(host: Box<dyn OneShotHost>) -> OneShots {
        OneShots {
            host,
            threads: Mutex::new(Vec::new()),
        }
    }

    fn threads(&self) -> std::sync::MutexGuard<'_, Vec<JoinHandle<()>>> {
        self.threads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Host `request`, and answer once it is placed or ended. Blocks until
    /// then (the API's edge runs it on a blocking thread).
    pub fn create(&self, request: HostRequest) -> Created {
        self.hosted(request)
    }

    /// Host a one-shot of ctxloom's own (the distiller) behind its recorded
    /// `OneShotHanded`: the token is spent here, so no launch of ctxloom's own
    /// LLM is made without it (rule 6, D28).
    pub fn create_handed(&self, handed: Recorded, request: HostRequest) -> Created {
        let _ = handed;
        self.hosted(request)
    }

    fn hosted(&self, request: HostRequest) -> Created {
        let reply: Arc<Mutex<Option<Heard>>> = Arc::default();
        let told = Told {
            reply: Arc::clone(&reply),
            creator: std::thread::current(),
            placed: Arc::default(),
        };
        if let Some(thread) = self.host.host(request, told) {
            let mut threads = self.threads();
            threads.retain(|thread| !thread.is_finished());
            threads.push(thread);
        }
        loop {
            let heard = reply.lock().unwrap_or_else(PoisonError::into_inner).take();
            match heard {
                Some(Heard::Placed(placement)) => return Created::Placed(placement),
                Some(Heard::Ended(events)) => return Created::Ended(events),
                None => std::thread::park(),
            }
        }
    }

    /// Host `request` and go on, without waiting for it to be placed: for a
    /// run nobody awaits (a session's titler), whose stream is its record,
    /// behind its recorded `OneShotHanded` (rule 6, D28).
    pub fn start(&self, handed: Recorded, request: HostRequest) {
        let _ = handed;
        let told = Told {
            reply: Arc::default(),
            creator: std::thread::current(),
            placed: Arc::default(),
        };
        if let Some(thread) = self.host.host(request, told) {
            let mut threads = self.threads();
            threads.retain(|thread| !thread.is_finished());
            threads.push(thread);
        }
    }

    /// How many it hosts now: threads running a one-shot.
    pub fn hosting(&self) -> usize {
        self.threads()
            .iter()
            .filter(|thread| !thread.is_finished())
            .count()
    }

    /// The hosting threads, handed over to whoever joins them (the daemon's
    /// exit: the root times the wait, the core reads no clock).
    pub fn take_threads(&self) -> Vec<JoinHandle<()>> {
        std::mem::take(&mut *self.threads())
    }
}

#[cfg(test)]
#[path = "one_shot.test.rs"]
mod tests;
