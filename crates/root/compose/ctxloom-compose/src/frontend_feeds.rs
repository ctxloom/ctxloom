//! The terminal run's client, the feeding half of `ctxloom run` on claude:
//! once the TUI's messaging socket exists, it attaches to the daemon's runner
//! service with the run's credential, resuming after the last sequence it
//! handled (kept on disk beside the session's fact hold), and posts each
//! message the daemon feeds it as a user line on that socket, which starts a
//! turn in the idle TUI. A stop the daemon sends ends the TUI as a `WatchRun`
//! stop does. A link that is lost is attached again from the hold, so a
//! daemon that restarts mid-run feeds on from where the client was, and a
//! feed already handled is answered and not posted twice.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_proto::v1;
use file_system::Fs;
use run_control::frontend::{follow_feeds, Fed, FeedsEnd, ResumeHold, WakePoster};
use run_ports::{Launch, TerminalWake as _};

use crate::daemon::Reach;
use crate::frontend::{first, First, Over, StopCause};
use crate::runner::{attach_run, post_cited, Unlinked, DIAL_TIMEOUT};
use crate::Wiring;

/// The engine this client feeds.
const ENGINE: &str = "claude-code";

/// The flag that names the socket claude listens for messages on.
const SOCKET_FLAG: &str = "--messaging-socket-path";

/// How often the TUI's socket is looked for, until it is bound.
const SOCKET_LOOK: Duration = Duration::from_millis(100);

/// What a terminal run's client feeds from: its run and session, the
/// credential it attaches with, and the socket it posts on.
pub(crate) struct Feeding {
    credential: String,
    run: String,
    session: String,
    socket: PathBuf,
    resume: Arc<DiskResume>,
}

impl Feeding {
    /// The client of the run `answer` names, when the daemon gave it a
    /// credential and its engine is claude: its `launch` told where claude
    /// listens, and that a run client feeds it (so its MCP server posts no
    /// wake of its own).
    pub(crate) fn of(wiring: &Wiring, answer: &v1::Run, launch: &mut Launch) -> Option<Feeding> {
        if answer.attach_credential.is_empty() || launch.engine != ENGINE {
            return None;
        }
        let (run, session) = (launch.at.run.clone(), launch.at.session.clone());
        let socket = wiring.env().temp_dir().join(format!("ctxloom-{run}.sock"));
        launch.args.push(SOCKET_FLAG.to_string());
        launch.args.push(socket.display().to_string());
        launch
            .env
            .insert(run_ports::RUN_CLIENT_VARIABLE.to_string(), "1".to_string());
        let spool = fact_spool::Spool::at_home(wiring.fs(), wiring.home());
        let hold = sessions::parse_id(&session)
            .map(|id| spool.hold_path(&id))
            .ok()?;
        Some(Feeding {
            credential: answer.attach_credential.clone(),
            run,
            session,
            socket,
            resume: Arc::new(DiskResume::at(wiring.fs(), hold.with_extension("resumed"))),
        })
    }
}

/// The last run-stream sequence the client handled, on disk and in memory.
pub(crate) struct DiskResume {
    fs: Arc<dyn Fs>,
    path: PathBuf,
    after: AtomicU64,
}

impl DiskResume {
    /// The hold at `path`: what it holds, else none handled.
    pub(crate) fn at(fs: Arc<dyn Fs>, path: PathBuf) -> DiskResume {
        let after = fs
            .read_to_string(&path)
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0);
        DiskResume {
            fs,
            path,
            after: AtomicU64::new(after),
        }
    }
}

impl ResumeHold for DiskResume {
    fn after(&self) -> u64 {
        self.after.load(Ordering::SeqCst)
    }

    /// Moves forward only, and writes through: a hold that cannot be written
    /// is the next attach feeding once more what was handled (at least once).
    fn advance(&self, sequence: u64) {
        if self.after.fetch_max(sequence, Ordering::SeqCst) >= sequence {
            return;
        }
        let _ = self.fs.write_atomic(
            &self.path,
            sequence.to_string().as_bytes(),
            file_system::Perms::Exact(os::Mode::from_bits(0o600)),
        );
    }
}

/// Posts a fed message to claude's messaging socket as the turn it queued.
pub(crate) struct SocketWake {
    feed: Arc<dyn agent_feed_port::AgentFeed>,
    run: String,
}

impl SocketWake {
    /// A poster on the socket at `socket`, for the run `run`.
    pub(crate) fn at(socket: &Path, run: &str) -> Option<SocketWake> {
        let path = socket.display().to_string();
        let exported = |name: &str| (name == engine_claude::SOCKET_VARIABLE).then(|| path.clone());
        engine_claude::TerminalWake
            .bind(&exported)
            .map(|feed| SocketWake {
                feed,
                run: run.to_string(),
            })
    }
}

impl WakePoster for SocketWake {
    fn post(&self, fed: &Fed) -> Result<(), String> {
        let cause = agent_feed_port::Cause {
            stream: format!("runs/{}", self.run),
            sequence: fed.sequence,
        };
        post_cited(self.feed.as_ref(), &cause, &fed.text)
    }
}

/// For the TUI's life: wait for its socket, then attach and post what is
/// fed, attached again from the hold whenever the link is lost; a stop ends
/// the TUI. It ends with the TUI.
pub(crate) async fn follow_run(
    reach: &Reach<'_>,
    wiring: &Wiring,
    feeding: Option<&Feeding>,
    (stop, stopped): (&host_launcher::Stop, &Mutex<Option<StopCause>>),
    over: &Over,
) {
    let Some(feeding) = feeding else { return };
    let Some(poster) = SocketWake::at(&feeding.socket, &feeding.run) else {
        return;
    };
    let mut ended: crate::frontend_asks_watch::Until<'_> = Box::pin(over.ended());
    while !wiring.fs().exists(&feeding.socket).unwrap_or(false) {
        let look = Box::pin(tokio::time::sleep(SOCKET_LOOK));
        if let First::Right(()) = first(look, &mut ended).await {
            return;
        }
    }
    let mut credential = feeding.credential.clone();
    let mut backoff = reach.backoff();
    loop {
        let attached = async {
            let files = crate::daemon::files_of(wiring);
            let found = crate::daemon::serving_here(wiring, &files).ok()??;
            let channel = local_dial::pinned_channel(&found.endpoint, &found.cert, DIAL_TIMEOUT)
                .await
                .ok()?;
            Some(
                attach_run(
                    channel,
                    &credential,
                    &feeding.session,
                    feeding.resume.after(),
                )
                .await,
            )
        };
        match first(Box::pin(attached), &mut ended).await {
            First::Right(()) => return,
            First::Left(Some(Ok(mut link))) => {
                backoff.restart();
                credential = link.attach_key().to_string();
                let fed = follow_feeds(&mut link, &poster, feeding.resume.as_ref());
                match first(Box::pin(fed), &mut ended).await {
                    First::Right(()) => return,
                    First::Left(FeedsEnd::Stopped) => {
                        *stopped.lock().unwrap_or_else(|e| e.into_inner()) = Some(StopCause::Asked);
                        stop.request();
                        return;
                    }
                    First::Left(FeedsEnd::LinkLost) => {}
                }
            }
            // The daemon sent the run's client away: it has no run to feed.
            First::Left(Some(Err(Unlinked::Dismissed(_)))) => return,
            First::Left(_) => {}
        }
        let wait = Box::pin(tokio::time::sleep(backoff.next_delay()));
        if let First::Right(()) = first(wait, &mut ended).await {
            return;
        }
    }
}

#[cfg(test)]
#[path = "frontend_feeds.test.rs"]
mod tests;
