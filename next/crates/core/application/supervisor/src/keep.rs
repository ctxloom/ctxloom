use std::sync::Arc;
use std::time::Duration;

use futures::future::{join_all, BoxFuture};
use tokio::sync::watch;
use worker_ports::Clock;
use worker_rules::{At, Patience};

use crate::watch::{Due, Watch};

/// A program that has been started, or found alive. The adapter holds whatever tells it apart: a child, or a process
/// found by its lock and its number and start time.
pub trait Running: Send {
    /// Resolves when the program has ended, however; may be dropped and asked again.
    fn ended(&mut self) -> BoxFuture<'_, ()>;
    /// Ends it: asks, and after `grace` insists. Returns when it is gone.
    fn end(&mut self, grace: Duration) -> BoxFuture<'_, ()>;
}

/// A program the supervisor keeps.
pub trait Program: Send + Sync {
    fn name(&self) -> &str;
    /// The program an earlier supervisor left, if one lives: found by its lock and process identity, never by name or
    /// number alone.
    fn adopt(&self) -> Option<Box<dyn Running>>;
    /// Starts it. The error is told as it is, rendered.
    fn start(&self) -> Result<Box<dyn Running>, String>;
}

/// Whether the supervisor was told to stop on purpose. `asked` is the fact, read before anything is started again; `arrives`
/// is the wake-up. The fact comes first: a stop that crosses a crash is seen by `asked` though its wake-up has not come.
pub trait StopAsked: Send + Sync {
    fn asked(&self) -> bool;
    /// Resolves once a stop is asked; at once if it was.
    fn arrives(&self) -> BoxFuture<'_, ()>;
}

/// What the supervisor tells, for the log of whoever runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Adopted {
        program: String,
    },
    Started {
        program: String,
    },
    /// It ended unasked; it is started again at `next`.
    Ended {
        program: String,
        next: At,
    },
    /// It could not be started; the next try is at `next`.
    CannotStart {
        program: String,
        why: String,
        next: At,
    },
    /// A stop is asked: what runs is ended, nothing is started.
    Stopping,
    Stopped {
        program: String,
    },
}

pub trait Report: Send + Sync {
    fn said(&self, event: Event);
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub patience: Patience,
    /// A run this long counts as well: the next crash waits the first wait again.
    pub well: Duration,
    /// How long a program is asked to end before it is made to.
    pub grace: Duration,
}

impl Default for Settings {
    /// [inferred] the waits are `Patience`'s defaults (5 seconds doubling to 5 minutes); a run of 10 minutes is well; a
    /// program is given 10 seconds to end.
    fn default() -> Self {
        Settings {
            patience: Patience::default(),
            well: Duration::from_secs(600),
            grace: Duration::from_secs(10),
        }
    }
}

/// A stop that is a flag in memory: asked once, for ever.
#[derive(Debug)]
pub struct Stopper {
    flag: watch::Sender<bool>,
}

impl Stopper {
    pub fn new() -> Stopper {
        Stopper {
            flag: watch::channel(false).0,
        }
    }

    pub fn ask(&self) {
        self.flag.send_replace(true);
    }
}

impl Default for Stopper {
    fn default() -> Self {
        Stopper::new()
    }
}

impl StopAsked for Stopper {
    fn asked(&self) -> bool {
        *self.flag.borrow()
    }

    fn arrives(&self) -> BoxFuture<'_, ()> {
        let mut seen = self.flag.subscribe();
        Box::pin(async move {
            let _ = seen.wait_for(|asked| *asked).await;
        })
    }
}

/// Keeps programs: each started, or taken over if it lives, and started again after every end that nobody asked for.
pub struct Supervisor {
    clock: Arc<dyn Clock>,
    settings: Settings,
}

impl Supervisor {
    pub fn new(clock: Arc<dyn Clock>, settings: Settings) -> Supervisor {
        Supervisor { clock, settings }
    }

    /// Keeps `programs` until a stop is asked, then ends them in the reverse order of the list (the last started is the
    /// first ended). Returns when all are ended; never because one of them gave trouble.
    pub async fn run(
        &self,
        programs: Vec<Box<dyn Program>>,
        stop: &dyn StopAsked,
        report: &dyn Report,
    ) {
        let left = join_all(
            programs
                .iter()
                .map(|program| self.keep(program.as_ref(), stop, report)),
        )
        .await;
        report.said(Event::Stopping);
        for (program, running) in programs.iter().zip(left).rev() {
            if let Some(mut running) = running {
                running.end(self.settings.grace).await;
            }
            report.said(Event::Stopped {
                program: program.name().to_string(),
            });
        }
    }

    /// One program, until a stop: what is left running at that moment.
    async fn keep(
        &self,
        program: &dyn Program,
        stop: &dyn StopAsked,
        report: &dyn Report,
    ) -> Option<Box<dyn Running>> {
        let name = || program.name().to_string();
        let mut watch = Watch::new(self.settings.patience, self.settings.well);
        let mut running = None;
        if !stop.asked() {
            if let Some(found) = program.adopt() {
                watch.running(self.clock.now());
                report.said(Event::Adopted { program: name() });
                running = Some(found);
            }
        }
        loop {
            if stop.asked() {
                return running;
            }
            let Some(mut live) = running.take() else {
                match watch.due(self.clock.now()) {
                    Due::Now => match program.start() {
                        Ok(started) => {
                            watch.running(self.clock.now());
                            report.said(Event::Started { program: name() });
                            running = Some(started);
                        }
                        Err(why) => {
                            let next = watch.not_started(self.clock.now());
                            report.said(Event::CannotStart {
                                program: name(),
                                why,
                                next,
                            });
                        }
                    },
                    Due::At(at) => {
                        tokio::select! {
                            biased;
                            () = stop.arrives() => {}
                            () = self.clock.sleep_until(at) => {}
                        }
                    }
                    Due::Running => {
                        unreachable!("nothing runs here: the watch is told when it does")
                    }
                }
                continue;
            };
            tokio::select! {
                biased;
                () = stop.arrives() => return Some(live),
                () = live.ended() => {
                    // The fact of a stop before the end: a program that ended with the stop was not a crash.
                    if stop.asked() {
                        return None;
                    }
                    let next = watch.ended(self.clock.now());
                    report.said(Event::Ended { program: name(), next });
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "keep.test.rs"]
mod tests;
