//! The terminal wake's poster at work (owner ruling 2026-11-18): while
//! `mcp serve` runs for a primary terminal session (its session named, and
//! its engine's messaging socket exported to it), it watches its own
//! session (`WatchSession`) and does what [`daemon_api_client::Waker`] decides with
//! each signal: a wake due is issued (journaled), then posted on the socket
//! and timed; one not answered in [`daemon_api_client::DISARM_AFTER`] is disarmed;
//! one whose post fails is disarmed at once; one not issued is tried again
//! at the next signal. A watch that ends (the daemon
//! gone) is opened again after the shared backoff ([`Backoff`]), restarted by
//! each watch that opens, the poster's state kept.
//! Nothing here is a message: what the wake is for, the session's next
//! prompt's hook delivers.

use std::pin::Pin;
use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use daemon_api_client::{
    wake_line, AgentFeed, Backoff, Caller, Daemons, Gate, Recorded, WakeAct, Waker,
};

/// What the poster posts on, and how it mints a wake's nonce.
pub struct Wakes {
    pub post: Arc<dyn AgentFeed>,
    pub mint: Box<dyn Fn() -> String + Send + Sync>,
    /// The delays between looks for a daemon to watch through, once a watch
    /// is lost.
    pub backoff: Backoff,
    /// Where a wake that was not issued is said: what it was (its nonce and
    /// session) and why.
    pub log: Log,
}

/// A delivery problem said: the wake it was about, then its diagnostic.
pub type Log = Box<dyn Fn(&str, &dyn Diagnostic) + Send + Sync>;

/// The armed wake's timer: its nonce, and when its time runs out.
type Timer = Option<(String, Pin<Box<tokio::time::Sleep>>)>;

/// The timer's end; never, with none armed.
async fn ran_out(timer: &mut Timer) {
    match timer {
        Some((_, sleep)) => sleep.as_mut().await,
        None => std::future::pending().await,
    }
}

/// Keep `caller`'s own session awake, for as long as the server runs.
pub async fn keep_awake<D>(caller: Arc<Caller<D>>, wakes: Wakes)
where
    D: Daemons + Send + Sync + 'static,
    D::Api: Send + Sync,
{
    let mut waker = Waker::new();
    let mut timer: Timer = None;
    let mut backoff = wakes.backoff;
    loop {
        if let Ok(Some(mut signals)) = caller.watch_own().await {
            // A watch opened: the next one lost is looked for quickly again.
            backoff.restart();
            loop {
                tokio::select! {
                    next = signals.next() => {
                        let Some(Ok(signal)) = next else { break };
                        let act = waker.heard(&signal, || (wakes.mint)());
                        act_on(&caller, &wakes, &mut waker, &mut timer, act).await;
                    }
                    () = ran_out(&mut timer) => expire(&caller, &mut waker, &mut timer).await,
                }
            }
        }
        let again = tokio::time::sleep(backoff.next_delay());
        tokio::pin!(again);
        loop {
            tokio::select! {
                () = &mut again => break,
                () = ran_out(&mut timer) => expire(&caller, &mut waker, &mut timer).await,
            }
        }
    }
}

/// The armed wake's time ran out: disarmed, if the waker still holds it.
async fn expire<D>(caller: &Caller<D>, waker: &mut Waker, timer: &mut Timer)
where
    D: Daemons,
{
    let Some((nonce, _)) = timer.take() else {
        return;
    };
    if let Some(WakeAct::Disarm(nonce)) = waker.expired(&nonce) {
        let _ = caller.disarm_wake(&nonce).await;
    }
}

/// Do `act`: a wake issued, then posted and timed (its post failed:
/// disarmed at once; its issue refused or a DUPLICATE: forgotten), or a wake disarmed.
async fn act_on<D>(
    caller: &Caller<D>,
    wakes: &Wakes,
    waker: &mut Waker,
    timer: &mut Timer,
    act: Option<WakeAct>,
) where
    D: Daemons,
{
    match act {
        Some(WakeAct::Wake(nonce)) => {
            // Record, then post: only a first recording of the wake is the
            // right to post it. A DUPLICATE is one issued before, and posting
            // it again would start another turn; it is forgotten as a refused
            // one is.
            let recorded = match caller.issue_wake(&nonce, waker.armed_ids()).await {
                Ok(applied) => Recorded::applied(Gate::WakeIssued, applied),
                Err(error) => {
                    // Nothing was posted for it, and it may yet be held
                    // outstanding by the daemon: the next signal says.
                    let session = caller
                        .session()
                        .map(ToString::to_string)
                        .unwrap_or_default();
                    (wakes.log)(&format!("wake {nonce} of {session}"), &error);
                    None
                }
            };
            let Some(recorded) = recorded else {
                waker.not_issued(&nonce);
                return;
            };
            match wakes.post.post_wake(recorded, &wake_line(&nonce)) {
                Ok(()) => {
                    let sleep = Box::pin(tokio::time::sleep(daemon_api_client::DISARM_AFTER));
                    *timer = Some((nonce, sleep));
                }
                Err(_) => {
                    waker.failed(&nonce);
                    let _ = caller.disarm_wake(&nonce).await;
                }
            }
        }
        Some(WakeAct::Disarm(nonce)) => {
            let _ = caller.disarm_wake(&nonce).await;
        }
        None => {}
    }
}

#[cfg(test)]
#[path = "wake.test.rs"]
mod tests;
