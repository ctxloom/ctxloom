//! The test's side of a stand-in agent: what it tells the agent, and what it learns from it.
//!
//! A wait for something the agent does blocks on a bell the agent rings when it writes an event, never on a sleep. A deadline
//! thread rings the same bell once, so a scenario whose agent never does it fails with a message instead of hanging.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::stand_in::{ring, AgentDir};

/// How long a wait lasts before it gives up. A backstop: nothing is waited for by the clock.
const DEADLINE: Duration = Duration::from_secs(20);

/// How long the waits of the steps are, in milliseconds, when a run has shortened them (0: not).
static SHORTENED_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Shortens every wait of the steps to `to` (the run of the scenarios that are still red wants no long wait for what will not
/// come); nothing waits for less than a moment.
pub fn shorten_waits(to: Duration) {
    SHORTENED_MS.store(
        u64::try_from(to.as_millis()).unwrap_or(u64::MAX).max(1),
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// How long a step waits for what is on its way: a backstop, since what is waited for tells when it is there.
pub fn deadline() -> Duration {
    match SHORTENED_MS.load(std::sync::atomic::Ordering::SeqCst) {
        0 => DEADLINE,
        ms => Duration::from_millis(ms),
    }
}

#[derive(Clone, Debug)]
pub struct AgentHandle {
    dir: AgentDir,
}

impl AgentHandle {
    pub fn new(test_home: &Path, id: &str) -> AgentHandle {
        AgentHandle {
            dir: AgentDir::of(test_home, id),
        }
    }

    /// What the agent is at its start; written before the program runs.
    pub fn configure(&self, config: &Value) -> io::Result<()> {
        self.dir.write_config(config)
    }

    pub fn order(&self, order: &Value) -> io::Result<()> {
        self.dir.order(order)
    }

    pub fn events(&self) -> Vec<Value> {
        self.dir.events()
    }

    /// Every event of kind `ev`.
    pub fn events_of(&self, ev: &str) -> Vec<Value> {
        self.events()
            .into_iter()
            .filter(|e| e.get("ev").and_then(Value::as_str) == Some(ev))
            .collect()
    }

    /// Blocks until `ready` holds of the events so far, or the deadline passes.
    pub fn wait(&self, what: &str, ready: impl Fn(&[Value]) -> bool) -> Result<Vec<Value>, String> {
        self.wait_checked(what, ready, || None)
    }

    /// As [`AgentHandle::wait`], and `abort` is asked each time the waiter wakes with the answer not yet there: a reason to stop
    /// waiting (nothing runs that could give it) ends the wait with that reason.
    pub fn wait_checked(
        &self,
        what: &str,
        ready: impl Fn(&[Value]) -> bool,
        abort: impl Fn() -> Option<String>,
    ) -> Result<Vec<Value>, String> {
        let bell = self.dir.watch().map_err(|e| e.to_string())?;
        let over = Arc::new(AtomicBool::new(false));
        let (flag, path) = (Arc::clone(&over), bell.path().to_owned());
        std::thread::spawn(move || {
            std::thread::sleep(deadline());
            flag.store(true, Ordering::SeqCst);
            let _ = ring(&path);
        });
        loop {
            let events = self.events();
            if ready(&events) {
                over.store(true, Ordering::SeqCst);
                return Ok(events);
            }
            if let Some(why) = abort() {
                over.store(true, Ordering::SeqCst);
                return Err(why);
            }
            if over.load(Ordering::SeqCst) {
                return Err(format!("the agent did not {what} within {:?}", deadline()));
            }
            bell.wait().map_err(|e| e.to_string())?;
        }
    }

    /// Blocks until the agent has said `ev` `count` times.
    pub fn wait_for(&self, ev: &'static str, count: usize) -> Result<Vec<Value>, String> {
        self.wait(ev, move |events| {
            events.iter().filter(|e| e["ev"] == ev).count() >= count
        })
    }

    /// Lets a command that the agent started finish.
    pub fn release_command(&self, name: &str) -> io::Result<()> {
        match ring(&self.dir.release_path(name)) {
            Ok(true) => Ok(()),
            Ok(false) => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "that command is not running",
            )),
            Err(e) => Err(e),
        }
    }

    /// The process number of a command the agent started.
    pub fn command_pid(&self, name: &str) -> Option<u32> {
        std::fs::read_to_string(self.dir.pid_path(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    pub fn write(&self, text: &str) -> io::Result<()> {
        self.order(&json!({"op":"write","text":text}))
    }

    pub fn end_turn(&self) -> io::Result<()> {
        self.order(&json!({"op":"end"}))
    }
}
