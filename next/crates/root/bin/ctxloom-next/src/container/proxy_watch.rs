//! The proxy of a request is kept up. If its box ends, it is made again where it was; after three failed starts in a row ctxloom gives
//! up, says why, and does not end the run: the agent's connections fail, and if the agent then fails that is its end as any other. What
//! the proxy says is kept as it writes it, in a file beside the run's record, and goes with the record.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use container_app::{Containers, Way, WaySpec};
use container_ports::ContainerRuntime;
use file_system::{Fs, Perms};
use os::Mode;

/// How many starts in a row may fail before ctxloom gives up.
pub(crate) const FAILED_STARTS: u32 = 3;

/// The pause after a start that failed, and after a wait that could not be answered.
const PACE: Duration = Duration::from_secs(1);

/// How long one wait for the proxy's end lasts before the way is looked at again.
const WAIT_SLICE: Duration = Duration::from_secs(10);

/// What a look at the proxy came to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Looked {
    /// It runs, or ctxloom has given up on it.
    Fine,
    /// It had ended and is made again.
    Restarted,
    /// It had ended and could not be made again; the number of failed starts in a row so far.
    Failed(u32),
    /// The third failed start in a row: no more are tried. Why.
    GaveUp(String),
}

#[derive(Default)]
pub(crate) struct Watch {
    failed: u32,
    gave_up: bool,
    /// What the box that is found ended said was kept already.
    logged: bool,
}

impl Watch {
    /// Whether what the box said is to be kept now: once for each box that is found ended, and never after the giving up.
    pub(crate) fn log_due(&mut self, alive: bool) -> bool {
        if alive {
            self.logged = false;
            return false;
        }
        let due = !self.gave_up && !self.logged;
        self.logged |= due;
        due
    }

    /// One look: `alive` is whether the proxy runs; `restart` makes it again.
    pub(crate) fn look(
        &mut self,
        alive: bool,
        restart: &mut dyn FnMut() -> Result<(), String>,
    ) -> Looked {
        if alive || self.gave_up {
            return Looked::Fine;
        }
        match restart() {
            Ok(()) => {
                self.failed = 0;
                Looked::Restarted
            }
            Err(why) => {
                self.failed += 1;
                if self.failed >= FAILED_STARTS {
                    self.gave_up = true;
                    return Looked::GaveUp(why);
                }
                Looked::Failed(self.failed)
            }
        }
    }
}

/// The file that the proxy's log is kept in: beside the run's record, `<run>.proxy.log` where the record is `<run>.door`.
pub(crate) fn log_path(record: &Path) -> PathBuf {
    record.with_extension("proxy.log")
}

/// The record that a proxy's log lies beside: `<run>.door` where the log is `<run>.proxy.log`.
fn record_of(log: &Path) -> PathBuf {
    let name = log.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    log.with_file_name(format!(
        "{}door",
        name.strip_suffix("proxy.log").unwrap_or(name)
    ))
}

/// `text` after what the file holds.
pub(crate) fn append(fs: &Arc<dyn Fs>, at: &Path, text: &str) {
    if text.is_empty() {
        return;
    }
    // The log goes with the record: where the record is gone already, nothing is put beside it (the file would stay for ever).
    if fs.metadata(&record_of(at)).is_err() {
        return;
    }
    let mut all = fs.read_to_string(at).unwrap_or_default();
    all.push_str(text);
    if !all.ends_with('\n') {
        all.push('\n');
    }
    if let Err(e) = fs.write_atomic(at, all.as_bytes(), Perms::Exact(Mode::PRIVATE_FILE)) {
        crate::tell::line(&format!(
            "the proxy's log could not be kept in {}: {e}",
            at.display()
        ));
    }
}

/// What one wait for the proxy's end came to.
#[derive(Debug)]
pub(crate) enum Waited {
    /// The way was taken away: there is nothing to keep up.
    WayGone,
    /// The box still runs after the slice.
    StillRuns,
    /// The box has ended.
    Ended,
    /// The runtime could not say.
    Unanswered,
}

/// The loop of the watch: a wait, and when the box has ended, one round of the policy. It returns when the way is gone and when the
/// policy has given up: a box that stays ended is waited for and is found ended at once, so a loop that went on would spin.
pub(crate) fn keep_up(
    pace: Duration,
    mut wait: impl FnMut() -> Waited,
    mut ended: impl FnMut() -> Option<Looked>,
) {
    loop {
        match wait() {
            Waited::WayGone => return,
            Waited::StillRuns => continue,
            // A wait that could not be answered is no death: asked again after a pause.
            Waited::Unanswered => {
                std::thread::sleep(pace);
                continue;
            }
            Waited::Ended => {}
        }
        match ended() {
            None | Some(Looked::GaveUp(_)) => return,
            Some(Looked::Failed(_)) => {
                // A pause before the next start: one that ends at once is not started in a spin.
                std::thread::sleep(pace);
            }
            Some(Looked::Fine | Looked::Restarted) => {}
        }
    }
}

/// A thread that waits for the proxy's end until the way is taken away or the proxy is given up.
#[allow(clippy::too_many_arguments, reason = "what the look needs, all of it")]
pub(crate) fn spawn(
    containers: Arc<Containers>,
    runtime: Arc<dyn ContainerRuntime>,
    fs: Arc<dyn Fs>,
    way: Arc<Mutex<Option<Way>>>,
    spec: WaySpec,
    log: Option<PathBuf>,
    pace: Option<Duration>,
) {
    let pace = pace.unwrap_or(PACE);
    let slice = pace.max(WAIT_SLICE);
    let _ = std::thread::Builder::new()
        .name("proxy-watch".to_owned())
        .spawn(move || {
            let mut watch = Watch::default();
            keep_up(
                pace,
                || {
                    // The look is asked with no lock held: an answer that is slow does not hold up the end of the request.
                    let name = {
                        let held = way.lock().unwrap_or_else(PoisonError::into_inner);
                        let Some(way) = held.as_ref() else {
                            return Waited::WayGone;
                        };
                        way.proxy_box.clone()
                    };
                    // The proxy's end is waited for (the runtime's own wait): heard when it comes, not looked for on a clock. The wait
                    // is cut into slices so that a way that was taken away is noticed.
                    match runtime.wait_ended(&name, slice) {
                        Ok(false) => Waited::StillRuns,
                        Ok(true) => Waited::Ended,
                        Err(_) => Waited::Unanswered,
                    }
                },
                || {
                    let alive = false;
                    // The lock is held while the proxy is made again, which is bounded: the end of the request waits for that alone.
                    let held = way.lock().unwrap_or_else(PoisonError::into_inner);
                    let way = held.as_ref()?;
                    // What the box that ended said is kept before it goes.
                    if watch.log_due(alive) {
                        if let (Some(at), Ok(said)) = (&log, containers.proxy_log(&*runtime, way)) {
                            append(&fs, at, &said);
                        }
                    }
                    let looked = watch.look(alive, &mut || {
                        containers
                            .restart_proxy(&*runtime, way, &spec)
                            .map_err(|e| e.to_string())
                    });
                    match &looked {
                        Looked::Fine => {}
                        Looked::Restarted => {
                            // A box that runs again: the next end it has is a new one, and its log is kept again.
                            watch.log_due(true);
                            crate::tell::line("the proxy had ended and is started again");
                        }
                        Looked::Failed(n) => {
                            crate::tell::tell!("the proxy had ended and could not be started again ({n} of {FAILED_STARTS})");
                        }
                        Looked::GaveUp(why) => crate::tell::tell!(
                            "the proxy had ended and could not be started {FAILED_STARTS} times in a row, so it is given up: {why}. The agent's connections fail; the run goes on"
                        ),
                    }
                    Some(looked)
                },
            );
        });
}

#[cfg(test)]
#[path = "proxy_watch.test.rs"]
mod tests;
