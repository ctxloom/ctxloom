//! The look at the lock of every run that the session has as running, ending or settling: it follows no event and changes nothing in its
//! own right. It reports a fact. The lock is the one that the runner of the run holds, whoever started that runner (the daemon, or a
//! person's own command for a one-off request): the system lets go of it the moment its holder is gone, however it went, and the wait is
//! on the system, so nothing polls. The runs are those that the list `looks` has, which is made from the session's own phase, not from
//! the runs that the runners told of themselves. A lock that is free is a runner that is lost, and the session records `RunnerLost` (the
//! third loss of one session is its giving up), which has a runner started that settles it. At a start of the daemon every run that
//! lived is looked at, a settling one too.
//!
//! A run that is settling is not looked at again while the daemon lives: the lock is free before the runner that settles has taken it,
//! and a second look would count that as a loss. What the daemon started and has seen exit is told when it exits, and that covers a
//! runner that settles and is lost itself; a runner that another daemon started is found at the next start `[inferred]`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use angzarr_embedded::angzarr_bus::Stop;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Payload as _;
use session::domain::{SessionClient, SessionRoot};
use session_app::Runners;
use session_views::Views;
use worker_ports::Clock;

use crate::new_core::Shop;

/// How long a run that was starting when the daemon began, and whose lock is still free, has to get its runner to take it: the call
/// that asked for the start died with the daemon, so after this the start is over. Not a setting. It is longer than the longest pause
/// between two tries of a command (`Patience::commands`, which a test of `ctxloom-next` holds to it), so that the command that repeats
/// its call finds its start before it is judged; and it ends the moment that call has come back.
pub const START_GRACE: std::time::Duration = std::time::Duration::from_secs(20);

/// The runs whose command has come back to the daemon with its call (the call that stays open for the start): it says by itself when its
/// command is gone, so the watch does not judge such a start by the grace. A command that repeats its call has more than one open for a
/// run, and a call that breaks says something of the run only if it was the last.
#[derive(Clone, Default)]
pub(crate) struct Claims {
    runs: Arc<Mutex<HashSet<String>>>,
    open: Arc<Mutex<std::collections::HashMap<String, usize>>>,
    told: Arc<tokio::sync::Notify>,
}

/// A call of a command that stays open for `run`, until it is dropped.
pub(crate) struct OpenCall {
    claims: Claims,
    run: String,
    left: bool,
}

impl OpenCall {
    /// Ends this call, and says whether it was the last open for its run: decided and dropped under one lock, so that two calls that
    /// end together are not each the other's reason to say nothing.
    pub(crate) fn leave(mut self) -> bool {
        self.left = true;
        let mut open = self
            .claims
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let last = open.get(&self.run).is_none_or(|count| *count <= 1);
        Self::drop_one(&mut open, &self.run);
        last
    }

    fn drop_one(open: &mut std::collections::HashMap<String, usize>, run: &str) {
        if let Some(count) = open.get_mut(run) {
            *count -= 1;
            if *count == 0 {
                open.remove(run);
            }
        }
    }
}

impl Drop for OpenCall {
    fn drop(&mut self) {
        if self.left {
            return;
        }
        let mut open = self
            .claims
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Self::drop_one(&mut open, &self.run);
    }
}

impl Claims {
    /// The command of `run` has come back with a call that it keeps open.
    pub(crate) fn open_call(&self, run: &str) -> OpenCall {
        *self
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(run.to_owned())
            .or_default() += 1;
        self.runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run.to_owned());
        self.told.notify_waiters();
        OpenCall {
            claims: self.clone(),
            run: run.to_owned(),
            left: false,
        }
    }

    /// Whether a command of `run` has a call open now: its start has not yet been taken by its runner, and its person is looking at it.
    pub(crate) fn is_open(&self, run: &str) -> bool {
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(run)
    }

    pub(crate) fn is_claimed(&self, run: &str) -> bool {
        self.runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(run)
    }

    /// Returns when `run` is claimed.
    async fn claimed(&self, run: &str) {
        loop {
            let told = self.told.notified();
            tokio::pin!(told);
            // Listening before looking: a claim that comes between the two is not missed.
            told.as_mut().enable();
            if self.is_claimed(run) {
                return;
            }
            told.await;
        }
    }
}

/// Begins the watch, on a task of its own, until `stopped`. The grace of a start that was found is waited for on `clock`.
pub(crate) async fn begin(
    app: &Arc<Shop>,
    views: &Views,
    runners: &Arc<dyn Runners>,
    clock: &Arc<dyn Clock>,
    claims: &Claims,
    stopped: &Stop,
    matter: &crate::new_core::Matter,
) -> tokio::task::JoinHandle<()> {
    // The runs that the daemon finds as it begins, taken once, before any waiting: only these are starts that nobody may have been kept
    // for, and a run that is settling is looked at (once) only if it was found so. A run that comes later was never found.
    // A list that cannot be read is not an empty one: the runs behind it would not be looked after. It is read again until it can be.
    let found: Vec<(String, String)> = loop {
        match views.looks().await {
            Ok(looks) => {
                break looks
                    .into_iter()
                    .map(|(run, _, phase)| (run, phase))
                    .collect()
            }
            Err(e) => {
                eprintln!("lock watch: the runs that live could not be read: {e}");
                // The door says it, until the list can be read: nothing is served on a list that is not there.
                matter.send_replace(Some(format!(
                    "the list of runs cannot be read ({e}); the daemon reads it again every second: see the daemon's log"
                )));
                tokio::select! {
                    biased;
                    () = stopped.fired() => return tokio::spawn(async {}),
                    () = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
                }
            }
        }
    };
    tokio::spawn(watch(
        Arc::clone(app),
        views.clone(),
        Arc::clone(runners),
        Arc::clone(clock),
        claims.clone(),
        found,
        stopped.clone(),
    ))
}

/// Watches until `stopped`.
async fn watch(
    app: Arc<Shop>,
    views: Views,
    runners: Arc<dyn Runners>,
    clock: Arc<dyn Clock>,
    claims: Claims,
    found: Vec<(String, String)>,
    stopped: Stop,
) {
    let mut watched: HashSet<String> = HashSet::new();
    let found_as = |run: &str, phase: &str| found.iter().any(|(r, p)| r == run && p == phase);
    loop {
        let fresh = |(run, _, phase): &(String, String, String)| {
            !watched.contains(run)
                && (matches!(phase.as_str(), "starting" | "running" | "ending")
                    || (phase == "settling" && found_as(run, "settling")))
        };
        let looks = tokio::select! {
            biased;
            () = stopped.fired() => return,
            looks = views.until_looks(|looks| looks.iter().any(fresh)) => match looks {
                Ok(looks) => looks,
                // The list could not be read: that is said, and the watch goes on, or no loss would ever be found again.
                Err(e) => {
                    eprintln!("lock watch: the runs that live could not be read: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    continue;
                }
            },
        };
        let wanted: Vec<(String, String, bool)> = looks
            .iter()
            .filter(|look| fresh(look))
            .map(|(run, session, phase)| {
                (
                    run.clone(),
                    session.clone(),
                    phase == "starting" && found_as(run, "starting"),
                )
            })
            .collect();
        for (run, session, found_starting) in wanted {
            watched.insert(run.clone());
            tokio::spawn(lost(
                Arc::clone(&app),
                Arc::clone(&runners),
                Arc::clone(&clock),
                claims.clone(),
                views.clone(),
                session,
                run,
                found_starting,
            ));
        }
    }
}

/// How often a run that is starting is asked whether its runner has taken the lock yet. What is left for it: a runner that the daemon
/// itself started (a child's, a settling one). The runner of her own command is kept by the door's call that stays open (see
/// `keep_start`), which says by itself when it is gone, so that the look is not what finds a command that died before its lock.
pub(crate) const TOOK_LOOK: std::time::Duration = std::time::Duration::from_millis(200);

/// Waits for the lock of `session` to be free, and says that the runner of `run` is gone.
#[allow(clippy::too_many_arguments)]
async fn lost(
    app: Arc<Shop>,
    runners: Arc<dyn Runners>,
    clock: Arc<dyn Clock>,
    claims: Claims,
    views: Views,
    session: String,
    run: String,
    found_starting: bool,
) {
    // A run that was starting when the daemon began, and whose lock is free: the call that asked for it died with the daemon, and a
    // runner that is on its way has the grace to take the lock, or the command to come back with its call (the call then says by itself
    // if the command goes). After the grace the start is over, as for a runner that never came.
    if found_starting {
        let end = clock
            .now()
            .checked_add(START_GRACE)
            .unwrap_or(worker_rules::At::EPOCH);
        let graced = tokio::select! {
            () = clock.sleep_until(end) => true,
            () = claims.claimed(&run) => false,
        };
        // A command that came back as the time ran out has come back: both may be ready when this task is polled.
        let graced = graced && !claims.is_claimed(&run);
        let starting = views.looks().await.is_ok_and(|looks| {
            looks
                .iter()
                .any(|(r, _, phase)| *r == run && phase == "starting")
        });
        if graced && starting && !runners.runner_took_lock(&session, &run) {
            record_gone(&app, &session, &run, &format!("{run}/never-came")).await;
            return;
        }
    }
    // A run that is starting has no runner to lose until one has taken the lock: it is looked at from then on, for as long as the run is
    // looked at at all. The system tells when the lock is let go of; what tells that it was taken is what the runner writes of itself.
    while !runners.runner_took_lock(&session, &run) {
        let still = views
            .looks()
            .await
            .is_ok_and(|looks| looks.iter().any(|(r, _, _)| *r == run));
        if !still {
            return;
        }
        tokio::time::sleep(TOOK_LOOK).await;
    }
    let waited = {
        let session = session.clone();
        tokio::task::spawn_blocking(move || runners.wait_until_free(&session)).await
    };
    if !matches!(waited, Ok(true)) {
        return;
    }
    // One fact for each loss: it is named by the run and by how many losses of it are on record, so that the same loss seen again (the
    // daemon began again) is recognised, and the next one, which comes after a settling that was lost, is another.
    let seen = losses(&app, &session, &run).await;
    record_gone(&app, &session, &run, &format!("{run}/gone/{seen}")).await;
}

/// How many losses of the runner of `run` the session has on record. A page that cannot be read may be one, and is counted as one: a
/// loss that is told under the name of an earlier one would count as that, and a runner that is lost is then not told. A stream that
/// cannot be read at all is read again until it can be.
async fn losses(app: &Arc<Shop>, session: &str, run: &str) -> usize {
    let cover = angzarr_embedded::v1::Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::session_root(session))),
        edition: None,
    };
    loop {
        match app.events(&cover).await {
            Ok(pages) => {
                return pages
                    .iter()
                    .filter(|page| {
                        match angzarr_embedded::angzarr_router::page_event(page)
                            .and_then(|any| session::domain::SessionEvent::from_any(any).ok())
                        {
                            Some(e) => {
                                matches!(e, session::domain::SessionEvent::RunnerLost(l) if l.run == run && !l.again)
                            }
                            None => true,
                        }
                    })
                    .count();
            }
            Err(e) => {
                eprintln!("lock watch: the record of {session} could not be read: {e}");
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }
    }
}

/// Records that the runner of `run` is gone, under `id` (a repeat counts once), until it is on record. The watch follows a lock and no
/// event, so no handler of angzarr's is given the loss again: this call is the sender, and a sender whose call fails sends again under the
/// same id (the pause grows to a few seconds). A fact that the session refuses is answered, and is on record or changes nothing.
pub(crate) async fn record_gone(app: &Arc<Shop>, session: &str, run: &str, id: &str) {
    tell_until_recorded(
        || async {
            SessionClient::new(Arc::clone(app))
                .record_runner_gone(SessionRoot::of(Uuid::from_bytes(
                    worker_rules::session_root(session),
                )))
                .run(run.to_owned())
                .send_with(
                    angzarr_embedded::SendOptions::new(id)
                        .within(std::time::Duration::from_secs(10)),
                )
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        |attempt| async move {
            let pause = std::time::Duration::from_millis(500 * u64::from(attempt.min(10)));
            tokio::time::sleep(pause).await;
        },
        run,
    )
    .await;
}

/// Sends until a send is answered; `pause` is waited between two sends, given how many have failed.
async fn tell_until_recorded<Send, Sent, Pause, Paused>(mut send: Send, pause: Pause, run: &str)
where
    Send: FnMut() -> Sent,
    Sent: std::future::Future<Output = Result<(), String>>,
    Pause: Fn(u32) -> Paused,
    Paused: std::future::Future<Output = ()>,
{
    let mut attempt = 0u32;
    loop {
        attempt = attempt.saturating_add(1);
        match send().await {
            Ok(()) => return,
            Err(e) => {
                eprintln!("lock watch: the loss of the runner of {run} could not be recorded ({attempt}): {e}");
                pause(attempt).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_loss_that_cannot_be_recorded_is_told_again_until_it_is() {
        let tries = std::sync::atomic::AtomicU32::new(0);
        let pauses = std::sync::Mutex::new(Vec::new());
        tell_until_recorded(
            || async {
                // The first six sends fail: more than the five that the watch once made.
                if tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 6 {
                    Err("the store is away".to_owned())
                } else {
                    Ok(())
                }
            },
            |failed| {
                pauses.lock().expect("pauses").push(failed);
                std::future::ready(())
            },
            "w.1.1",
        )
        .await;
        assert_eq!(tries.load(std::sync::atomic::Ordering::SeqCst), 7);
        assert_eq!(*pauses.lock().expect("pauses"), [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn of_two_calls_that_leave_for_one_run_exactly_the_second_is_the_last() {
        let claims = Claims::default();
        let (first, second) = (claims.open_call("w.1.1"), claims.open_call("w.1.1"));
        assert!(!first.leave(), "another call of the run is open");
        assert!(second.leave(), "no other is open");
    }

    #[test]
    fn a_call_that_is_dropped_is_no_longer_open() {
        let claims = Claims::default();
        let (first, second) = (claims.open_call("w.1.1"), claims.open_call("w.1.1"));
        drop(first);
        assert!(second.leave());
        let other = claims.open_call("w.1.2");
        assert!(other.leave(), "calls of another run are not counted");
    }
}
