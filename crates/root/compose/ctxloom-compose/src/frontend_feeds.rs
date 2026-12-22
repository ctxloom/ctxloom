//! The terminal run's client, the feeding half of `ctxloom run` on claude:
//! once the TUI's messaging socket exists, it attaches to the daemon's runner
//! service with the run's credential, resuming after the last sequence it
//! handled of THIS run (a new run starts from its own first), and posts each
//! message the daemon feeds it as a user line on that socket, which starts a
//! turn in the idle TUI. A stop the daemon sends ends the TUI as a `WatchRun`
//! stop does. A link that is lost is attached again from the hold, so a
//! daemon that restarts mid-run feeds on from where the client was, and a
//! feed already handled is answered and not posted twice.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_proto::v1;
use file_system::Fs;
use run_control::frontend::{follow_feeds, Fed, FeedsEnd, ResumeHold, WakePoster};
use run_ports::{Launch, TerminalWake};

use crate::daemon::Reach;
use crate::frontend::{first, First, Over, StopCause};
use crate::runner::{attach_run, offering, post_cited, Unlinked, DIAL_TIMEOUT};
use crate::Wiring;

/// The engines whose terminal can be fed; an engine not among them, or that
/// answers none, has no run client.
fn engines(wiring: &Wiring) -> [Box<dyn TerminalWake>; 2] {
    [
        Box::new(engine_claude::TerminalWake),
        Box::new(engine_opencode::TerminalWake::new(wiring.fs())),
    ]
}

/// How often the TUI's rendezvous is looked for, until it is bound.
const SOCKET_LOOK: Duration = Duration::from_millis(100);

/// What a terminal run's client feeds from: its run and session, the
/// credential it attaches with, and the socket it posts on.
pub(crate) struct Feeding {
    credential: String,
    session: String,
    socket: PathBuf,
    poster: SocketWake,
    resume: Arc<DiskResume>,
}

impl Feeding {
    /// The client of the run `answer` names, when the daemon gave it a
    /// credential and whose engine has a feed: its `launch` told where the
    /// engine takes a fed message. None for an engine with no feed.
    pub(crate) fn of(wiring: &Wiring, answer: &v1::Run, launch: &mut Launch) -> Option<Feeding> {
        let held = engines(wiring);
        let held: Vec<&dyn TerminalWake> = held.iter().map(AsRef::as_ref).collect();
        Feeding::among(&held, wiring, answer, launch)
    }

    /// `of`, over the engines given.
    fn among(
        engines: &[&dyn TerminalWake],
        wiring: &Wiring,
        answer: &v1::Run,
        launch: &mut Launch,
    ) -> Option<Feeding> {
        if answer.attach_credential.is_empty() {
            return None;
        }
        let (run, session) = (launch.at.run.clone(), launch.at.session.clone());
        let socket = wiring.env().temp_dir().join(format!("ctxloom-{run}.sock"));
        let hold = sessions::parse_id(&session)
            .map(|id| fact_spool::Spool::at_home(wiring.fs(), wiring.home()).hold_path(&id))
            .ok()?;
        let feed = run_ports::feed_of(engines, launch, &socket)?;
        Some(Feeding {
            credential: answer.attach_credential.clone(),
            poster: SocketWake::new(feed, &run),
            session,
            socket,
            resume: Arc::new(DiskResume::fresh(
                wiring.fs(),
                hold.with_extension("resumed"),
            )),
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
    /// The hold of a run that is starting, at `path`: none handled. The file
    /// is the session's and a sequence is its run's own, so what an earlier
    /// run left there names nothing of this one, and is removed. One that
    /// cannot be removed is still not read.
    pub(crate) fn fresh(fs: Arc<dyn Fs>, path: PathBuf) -> DiskResume {
        let _ = fs.remove_file(&path);
        DiskResume {
            fs,
            path,
            after: AtomicU64::new(0),
        }
    }

    /// The hold at `path`: what it holds, else none handled. No run reads
    /// another's, so only a test looks.
    #[cfg(test)]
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

/// Posts a fed message by the engine's feed, as the turn it queued.
pub(crate) struct SocketWake {
    feed: Arc<dyn agent_feed_port::AgentFeed>,
    run: String,
}

impl Feeding {
    /// What the engine sent and could not confirm, each said once: the notices of the run's end.
    pub(crate) fn unconfirmed(&self) -> Vec<library_application::Notice> {
        self.poster
            .feed
            .unconfirmed()
            .iter()
            .map(|said| library_application::Notice::FeedUnconfirmed {
                detail: said.to_string(),
            })
            .collect()
    }
}

/// The notices of a run's end for what its feed could not confirm, none for a run with no feed.
pub(crate) fn unconfirmed(feeding: Option<&Feeding>) -> Vec<library_application::Notice> {
    feeding.map(Feeding::unconfirmed).unwrap_or_default()
}

/// The feed port's kind for the session's: the delivery the daemon recorded,
/// as the engine's terminal places the message by it.
fn message_delivery(delivery: sessions::Delivery) -> agent_feed_port::MessageDelivery {
    use agent_feed_port::MessageDelivery;
    match delivery {
        sessions::Delivery::Wake => MessageDelivery::Wake,
        sessions::Delivery::Steer => MessageDelivery::Steer,
        sessions::Delivery::Urgent => MessageDelivery::Urgent,
        sessions::Delivery::Interrupt => MessageDelivery::Interrupt,
    }
}

impl SocketWake {
    /// A poster on `feed`, for the run `run`.
    pub(crate) fn new(feed: Arc<dyn agent_feed_port::AgentFeed>, run: &str) -> SocketWake {
        SocketWake {
            feed,
            run: run.to_string(),
        }
    }
}

impl WakePoster for SocketWake {
    /// On a blocking thread of the runtime's, so a post that takes its time (an HTTP request to a
    /// TUI) never parks the task that also reads the run's stops.
    fn post<'a>(&'a self, fed: &'a Fed) -> run_ports::BoxFuture<'a, Result<(), String>> {
        let cause = agent_feed_port::Cause {
            stream: format!("runs/{}", self.run),
            sequence: fed.sequence,
        };
        let (feed, text) = (Arc::clone(&self.feed), fed.text.clone());
        let delivery = message_delivery(fed.delivery);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || post_cited(feed.as_ref(), &cause, delivery, &text))
                .await
                .unwrap_or_else(|e| Err(format!("the post did not finish: {e}")))
        })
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
    let poster = &feeding.poster;
    let mut ended: crate::frontend_asks_watch::Until<'_> = Box::pin(over.ended());
    while !wiring.fs().exists(&feeding.socket).unwrap_or(false) {
        let look = Box::pin(tokio::time::sleep(SOCKET_LOOK));
        if let First::Right(()) = first(look, &mut ended).await {
            return;
        }
    }
    let mut credential = feeding.credential.clone();
    let mut backoff = reach.backoff();
    let mut told_refusal = false;
    loop {
        let attached = async {
            let files = crate::daemon::files_of(wiring);
            let found = crate::daemon::serving_here(wiring, &files).ok()??;
            let channel = local_dial::pinned_channel(
                &found.endpoint,
                &found.cert,
                DIAL_TIMEOUT,
                local_record::Keepalive::default(),
            )
            .await
            .ok()?;
            let offer = crate::daemon::runner_offer_of(wiring.env());
            let channel = offering(channel, &offer)?;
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
                let fed = follow_feeds(&mut link, poster, feeding.resume.as_ref());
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
            // A daemon of another build that does not accept this client's
            // packages: said once, at once, and tried again (a daemon that
            // accepts them may serve next).
            First::Left(Some(Err(Unlinked::Attach(status)))) => {
                let called = daemon_client::called("Attach", &status);
                if !told_refusal {
                    if let Some(notice) = crate::frontend::refused_by_revision(&called) {
                        told_refusal = true;
                        crate::frontend::show_on_stderr(
                            &coded_diagnostic::Report::of(&notice).to_string(),
                        );
                    }
                }
            }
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
