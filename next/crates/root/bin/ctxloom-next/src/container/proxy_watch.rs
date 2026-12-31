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

/// How often the proxy is looked at.
const PACE: Duration = Duration::from_secs(1);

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

/// `text` after what the file holds.
pub(crate) fn append(fs: &Arc<dyn Fs>, at: &Path, text: &str) {
    if text.is_empty() {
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

/// A thread that looks at the proxy every `pace` until the way is taken away.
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
    let _ = std::thread::Builder::new()
        .name("proxy-watch".to_owned())
        .spawn(move || {
            let mut watch = Watch::default();
            loop {
                std::thread::sleep(pace);
                // The look is asked with no lock held: an answer that is slow does not hold up the end of the request.
                let name = {
                    let held = way.lock().unwrap_or_else(PoisonError::into_inner);
                    let Some(way) = held.as_ref() else { return };
                    way.proxy_box.clone()
                };
                let asked = runtime.is_running(&name);
                // A look that could not be answered (it timed out) is no death.
                let Ok(alive) = asked else { continue };
                // The lock is held while the proxy is made again, which is bounded: the end of the request waits for that alone.
                let held = way.lock().unwrap_or_else(PoisonError::into_inner);
                let Some(way) = held.as_ref() else { return };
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
                match looked {
                    Looked::Fine => {}
                    Looked::Restarted => crate::tell::line("the proxy had ended and is started again"),
                    Looked::Failed(n) => {
                        crate::tell::tell!("the proxy had ended and could not be started again ({n} of {FAILED_STARTS})");
                    }
                    Looked::GaveUp(why) => crate::tell::tell!(
                        "the proxy had ended and could not be started {FAILED_STARTS} times in a row, so it is given up: {why}. The agent's connections fail; the run goes on"
                    ),
                }
            }
        });
}

#[cfg(test)]
#[path = "proxy_watch.test.rs"]
mod tests;
