//! Ending an agent that was left behind, and what it started.
//!
//! The agent is found by the program's own file ([`engine_ports::RunningAgents`]), which names its number and the start of
//! its process. A number alone is not enough: the process may be gone, and another may have taken the number. So the
//! identity is the pair, and it is held fast: on Linux a process is opened as a file descriptor (`pidfd_open`) first and the
//! start time is read second; a descriptor that is of the process with that number at that moment never turns into
//! another process, so every signal sent through it (`pidfd_send_signal`) reaches that process or none, even when the
//! process dies and its number is taken again between the look and the kill.
//!
//! What it started is every process that descends from it, and every process of its process group when it leads one (a
//! child of ctxloom's runner is started in a group of its own), found in `/proc` and bound the same way, one by one. A
//! descendant that made a session or group of its own and was orphaned from the agent before the look is not found: the
//! same limit that `run-within`'s kill of a tree has.
//!
//! [`Kernel`] is what the system answers, and a test gives one that can be made to refuse. A process that cannot be ended
//! is an error with its number.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;
use worker_ports::{CannotEnd, CannotIdentify, Ended, Ending, Moment, Moments, NoMoments, Process};

/// Reached after the identity of the agent was checked and before the first signal: a test holds it here and lets the
/// process die, or another take its number.
pub const VERIFIED: Moment = Moment::new("ending-verified");

/// How long a process that was killed has to be gone before it is called one that cannot be ended.
const KILLED_WITHIN: Duration = Duration::from_secs(5);

/// What the system says of one process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stat {
    /// The start of the process, as the platform counts it; only compared for equality.
    pub started: String,
    pub ppid: u32,
    pub group: u32,
    pub session: u32,
    /// It has exited and waits to be reaped: nothing is left of it to end.
    pub zombie: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Stop,
    Kill,
}

/// What the system can do for ending a process. A handle stays the process it was opened for.
pub(crate) trait Kernel: Send + Sync {
    type Handle: Send;
    /// A handle on the process that has `pid` now; `None` when none has.
    fn open(&self, pid: u32) -> io::Result<Option<Self::Handle>>;
    /// What is said of the process that has `pid` now; `None` when none has.
    fn stat(&self, pid: u32) -> io::Result<Option<Stat>>;
    /// Signals the process the handle is of. `false`: it is gone, and nothing else was signalled.
    fn signal(&self, handle: &Self::Handle, signal: Signal) -> io::Result<bool>;
    /// For each handle, whether its process has exited, waiting at most `within` for all of them.
    fn exited(&self, handles: &[&Self::Handle], within: Duration) -> io::Result<Vec<bool>>;
    /// Every number in use.
    fn pids(&self) -> io::Result<Vec<u32>>;
}

/// Ends leftovers on this machine.
pub struct HostEnding(Box<dyn Ending>);

impl HostEnding {
    /// Ending through `fs`, which is how `/proc` is read: the real one in the program.
    pub fn new(fs: Arc<dyn Fs>) -> HostEnding {
        HostEnding(Box::new(Machine::over(real::Linux::new(fs))))
    }

    /// The same, naming its moments to `moments` (a test's seam).
    pub fn with_moments(fs: Arc<dyn Fs>, moments: Arc<dyn Moments>) -> HostEnding {
        HostEnding(Box::new(
            Machine::over(real::Linux::new(fs)).with_moments(moments),
        ))
    }
}

impl Ending for HostEnding {
    fn identify(&self, pid: u32) -> Result<Process, CannotIdentify> {
        self.0.identify(pid)
    }
    fn end(&self, left: &Process, grace: Duration) -> Result<Ended, CannotEnd> {
        self.0.end(left, grace)
    }
    fn end_started(&self, pid: u32) -> Result<Ended, CannotEnd> {
        self.0.end_started(pid)
    }
}

/// The ending over one system.
pub(crate) struct Machine<K: Kernel> {
    kernel: K,
    moments: Arc<dyn Moments>,
}

impl<K: Kernel> Machine<K> {
    pub(crate) fn over(kernel: K) -> Machine<K> {
        Machine {
            kernel,
            moments: Arc::new(NoMoments),
        }
    }

    pub(crate) fn with_moments(mut self, moments: Arc<dyn Moments>) -> Machine<K> {
        self.moments = moments;
        self
    }
}

fn cannot(pid: u32, why: impl std::fmt::Display) -> CannotEnd {
    CannotEnd {
        pid,
        ext_err_txt: why.to_string(),
    }
}

/// One process of the tree that is to end, held by its handle.
struct Member<H> {
    pid: u32,
    started: String,
    handle: H,
}

/// The process `left` names, if it is there: held, and of the start that was named.
enum Bound<H> {
    Gone,
    Another,
    Held(Member<H>, Stat),
}

impl<K: Kernel> Machine<K> {
    /// Opens first and reads second, so that what is read is of what is held.
    fn bind(&self, pid: u32, started: &str) -> Result<Bound<K::Handle>, CannotEnd> {
        let Some(handle) = self.kernel.open(pid).map_err(|e| cannot(pid, e))? else {
            return Ok(Bound::Gone);
        };
        let Some(stat) = self.kernel.stat(pid).map_err(|e| cannot(pid, e))? else {
            return Ok(Bound::Gone);
        };
        if stat.started != started {
            return Ok(Bound::Another);
        }
        if stat.zombie {
            return Ok(Bound::Gone);
        }
        Ok(Bound::Held(
            Member {
                pid,
                started: stat.started.clone(),
                handle,
            },
            stat,
        ))
    }

    /// What is found of the tree now that is not in `known` (the root first), each held. Only what descends from a member
    /// that is still the one held, or is in the group or session that the root leads, is the tree's: the number of a
    /// member that died may have been taken by another process, whose children are not ours.
    fn tree(
        &self,
        root: &Stat,
        known: &[Member<K::Handle>],
    ) -> Result<Vec<Member<K::Handle>>, CannotEnd> {
        let root_pid = known.first().map_or(0, |m| m.pid);
        let mut seen: Vec<(u32, Stat)> = Vec::new();
        for pid in self.kernel.pids().map_err(|e| cannot(root_pid, e))? {
            if let Ok(Some(stat)) = self.kernel.stat(pid) {
                seen.push((pid, stat));
            }
        }
        let held = |pid: u32, stat: &Stat| {
            known
                .iter()
                .any(|m| m.pid == pid && m.started == stat.started)
        };
        let leads_group = root.group == root_pid;
        let leads_session = root.session == root_pid;
        let mut inside: Vec<u32> = seen
            .iter()
            .filter(|(pid, stat)| held(*pid, stat))
            .map(|(pid, _)| *pid)
            .collect();
        loop {
            let before = inside.len();
            for (pid, stat) in &seen {
                let by_group = leads_group && stat.group == root_pid;
                let by_session = leads_session && stat.session == root_pid;
                let by_parent = inside.contains(&stat.ppid);
                // The root's own number is held or it is a stranger's; it is never the tree by its group.
                if *pid != root_pid
                    && (by_group || by_session || by_parent)
                    && !inside.contains(pid)
                {
                    inside.push(*pid);
                }
            }
            if inside.len() == before {
                break;
            }
        }
        let mut found = Vec::new();
        for (pid, stat) in seen {
            if !inside.contains(&pid) || held(pid, &stat) || stat.zombie {
                continue;
            }
            // Held first, read second: a number that changed hands since the scan is not ours.
            if let Bound::Held(member, _) = self.bind(pid, &stat.started)? {
                found.push(member);
            }
        }
        Ok(found)
    }

    /// Which of `members` have not exited, after at most `within`.
    fn alive<'a>(
        &self,
        members: &'a [Member<K::Handle>],
        within: Duration,
    ) -> Result<Vec<&'a Member<K::Handle>>, CannotEnd> {
        let handles: Vec<&K::Handle> = members.iter().map(|m| &m.handle).collect();
        let first = members.first().map_or(0, |m| m.pid);
        let exited = self
            .kernel
            .exited(&handles, within)
            .map_err(|e| cannot(first, e))?;
        Ok(members
            .iter()
            .zip(exited)
            .filter(|(_, exited)| !exited)
            .map(|(member, _)| member)
            .collect())
    }

    fn signal(&self, members: &[&Member<K::Handle>], signal: Signal) -> Result<(), CannotEnd> {
        for member in members {
            self.kernel
                .signal(&member.handle, signal)
                .map_err(|e| cannot(member.pid, e))?;
        }
        Ok(())
    }
}

impl<K: Kernel> Ending for Machine<K> {
    fn identify(&self, pid: u32) -> Result<Process, CannotIdentify> {
        let cannot = |why: String, gone: bool| CannotIdentify {
            pid,
            ext_err_txt: why,
            gone,
        };
        match self.kernel.stat(pid) {
            Ok(Some(stat)) => Ok(Process {
                pid,
                started: stat.started,
                place: String::new(),
            }),
            Ok(None) => Err(cannot("no such process".to_string(), true)),
            Err(e) => Err(cannot(e.to_string(), false)),
        }
    }

    fn end_started(&self, pid: u32) -> Result<Ended, CannotEnd> {
        let Some(handle) = self.kernel.open(pid).map_err(|e| cannot(pid, e))? else {
            return Ok(Ended::Gone);
        };
        // Its start time is what it has now, if it can be read: the tree goes with it. If it cannot, the process itself is killed.
        if let Ok(Some(stat)) = self.kernel.stat(pid) {
            let process = Process {
                pid,
                started: stat.started,
                place: String::new(),
            };
            return self.end(&process, Duration::ZERO);
        }
        self.kernel
            .signal(&handle, Signal::Kill)
            .map_err(|e| cannot(pid, e))?;
        Ok(Ended::Ended)
    }

    fn end(&self, left: &Process, grace: Duration) -> Result<Ended, CannotEnd> {
        let (root, stat) = match self.bind(left.pid, &left.started)? {
            Bound::Gone => return Ok(Ended::Gone),
            Bound::Another => return Ok(Ended::Another),
            Bound::Held(root, stat) => (root, stat),
        };
        self.moments.reached(VERIFIED);
        let mut members = vec![root];
        let found = self.tree(&stat, &members)?;
        members.extend(found);
        let all: Vec<&Member<K::Handle>> = members.iter().collect();
        self.signal(&all, Signal::Stop)?;
        // What it forked while it was being found is caught before waiting.
        let late = self.tree(&stat, &members)?;
        self.signal(&late.iter().collect::<Vec<_>>(), Signal::Stop)?;
        members.extend(late);
        let standing: Vec<u32> = self.alive(&members, grace)?.iter().map(|m| m.pid).collect();
        if standing.is_empty() {
            return Ok(Ended::Ended);
        }
        // Whatever the agent's end left without a parent but in its group is found again for the kill.
        let more = self.tree(&stat, &members)?;
        self.signal(&more.iter().collect::<Vec<_>>(), Signal::Kill)?;
        let still: Vec<&Member<K::Handle>> = members
            .iter()
            .filter(|m| standing.contains(&m.pid))
            .collect();
        self.signal(&still, Signal::Kill)?;
        members.extend(more);
        match self.alive(&members, KILLED_WITHIN)?.first() {
            None => Ok(Ended::Ended),
            Some(member) => Err(cannot(member.pid, "still running after it was killed")),
        }
    }
}

mod pinned;
mod real;

pub use pinned::Pinned;

#[cfg(test)]
#[path = "ending.test.rs"]
mod tests;
