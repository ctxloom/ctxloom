//! A command that needs the daemon gets it: when none serves, the supervisor is started, detached from the terminal (a
//! session of its own, its output in a file), and the command waits until the daemon serves.
//!
//! - What tells the waiter is the system, not a look at an interval: a file put in the daemon's folder (the daemon writes
//!   its record when it serves) and the end of the supervisor it started. Both are in [`Wake`].
//! - Two commands at once start two supervisors and one of them keeps the home (the supervisor's own lock); the other ends
//!   at once, well, and its command waits for the daemon of the first.
//! - The wait has a limit. Past it, the error names the supervisor's log.

use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use file_system::{Fs, Open};
use os::Mode;
use seat_host::Places;

use crate::error::{boxed, Failure, NextError};
use crate::health::{serving, Daemon};
use crate::wake::{Wake, Woke};

/// How long a command waits for the daemon it started. [inferred] The bus is not waited for: the daemon serves without it.
pub const LIMIT: Duration = Duration::from_secs(30);

/// The command that runs this program's supervisor for the home of `places`.
pub fn own_supervisor(places: &Places, nats_server: Option<&Path>) -> Result<Command, Failure> {
    let me = std::env::current_exe().map_err(|e| {
        boxed(NextError::ThisProgram {
            ext_err_txt: e.to_string(),
        })
    })?;
    let mut command = Command::new(me);
    command.args(["supervise", "--data"]).arg(places.root());
    if let Some(nats) = nats_server {
        command.arg("--nats-server").arg(nats);
    }
    Ok(command)
}

/// Starts `supervisor` apart from this process: its own session, no input, its output appended to `log`.
fn detach(
    fs: &dyn Fs,
    places: &Places,
    mut supervisor: Command,
) -> Result<std::process::Child, Failure> {
    let log = places.supervisor_log();
    let program = supervisor.get_program().to_string_lossy().into_owned();
    let cannot = |why: String| {
        boxed(NextError::CannotStartSupervisor {
            program: program.clone(),
            ext_err_txt: why,
            log: log.display().to_string(),
        })
    };
    places
        .make_dir(fs, &places.supervisor_dir())
        .map_err(boxed)?;
    let out = fs
        .open(&log, Open::Append(Mode::PRIVATE_FILE))
        .map_err(|e| cannot(e.to_string()))?;
    let err = out.try_clone().map_err(|e| cannot(e.to_string()))?;
    supervisor
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    // SAFETY: setsid is async-signal-safe and touches no memory of ours; it runs in the child between fork and exec.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut supervisor, || match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    supervisor.spawn().map_err(|e| cannot(e.to_string()))
}

/// The daemon of `places`, served: found if it serves, else started by `supervisor` and waited for up to `limit`.
pub async fn ensure(
    fs: &dyn Fs,
    places: &Places,
    supervisor: Command,
    limit: Duration,
) -> Result<Daemon, Failure> {
    places.make_dir(fs, &places.daemon_dir()).map_err(boxed)?;
    // The folder is watched before the first look, so a daemon that serves between the look and the wait is not missed.
    let wake = Wake::new(&places.daemon_dir()).map_err(|e| {
        boxed(NextError::WatchFailed {
            ext_err_txt: e.to_string(),
        })
    })?;
    if let Some(daemon) = serving(fs, places).await {
        return Ok(daemon);
    }
    let mut child = detach(fs, places, supervisor)?;
    let ended: Arc<Mutex<Option<ExitStatus>>> = Arc::default();
    let ring = wake.ring().map_err(|e| {
        boxed(NextError::WatchFailed {
            ext_err_txt: e.to_string(),
        })
    })?;
    let told = Arc::clone(&ended);
    // The one thread that waits for the supervisor, so that it is not left a zombie and its end is heard.
    std::thread::spawn(move || {
        let status = child.wait().ok();
        *told.lock().unwrap_or_else(|e| e.into_inner()) = status;
        ring();
    });
    let log = places.supervisor_log().display().to_string();
    let wait = async {
        let mut watch_end = true;
        loop {
            let woke = wake.next(watch_end).await.map_err(|e| {
                boxed(NextError::WatchFailed {
                    ext_err_txt: e.to_string(),
                })
            })?;
            if let Some(daemon) = serving(fs, places).await {
                return Ok(daemon);
            }
            if woke == Woke::Ended {
                let status =
                    (*ended.lock().unwrap_or_else(|e| e.into_inner())).filter(|s| !s.success());
                if let Some(status) = status {
                    return Err(boxed(NextError::SupervisorEnded {
                        status: status.to_string(),
                        log: log.clone(),
                    }));
                }
                // It ended well: another supervisor keeps the home, and its daemon is on its way.
                watch_end = false;
            }
        }
    };
    match tokio::time::timeout(limit, wait).await {
        Ok(done) => done,
        Err(_) => Err(boxed(NextError::DaemonNotServing {
            seconds: limit.as_secs(),
            log,
        })),
    }
}

#[cfg(test)]
#[path = "start.test.rs"]
mod tests;
