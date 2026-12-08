//! A live session's hooks reach what they carry THROUGH THE DAEMON in ONE
//! call (the lean hook RPC, owner budget 2026-11-18: under 20 ms added per
//! hook at p95): `DeliverHookContext` of the hook's session
//! (`CTXLOOM_SESSION`) as a caller of the user's daemon, within the hook's
//! bound. Its daemon is the one the discovery file names, asked with no
//! health check first (a TLS connection of its own); only when it cannot
//! be reached is it probed, and started, as every hook's daemon is. With no
//! session named, or no daemon in time, the hook carries nothing.

use std::sync::Arc;
use std::time::Instant;

use daemon_api_client::Caller;
use hook_relay::Offered;
use process_env::EnvSnapshot;
use setup_application::{HookCarried, HookContexts, Unanswered};

use crate::hook_library::HookDaemons;

/// The hook's session's one call over the user's daemon.
pub struct DaemonHookContexts {
    pub env: Arc<EnvSnapshot>,
    /// The binary's stamp, which the daemon admits only when it is its own.
    pub stamp: String,
    /// When the hook's bound ends.
    pub until: Instant,
}

impl DaemonHookContexts {
    /// A hook's call, its bound starting now.
    pub fn starting_now(env: Arc<EnvSnapshot>, stamp: &str) -> DaemonHookContexts {
        DaemonHookContexts {
            env,
            stamp: stamp.to_string(),
            until: Instant::now() + crate::daemon::HOOK_BOUND,
        }
    }
}

/// Whether a delivery the hook printed is still held for want of a daemon
/// (owner ruling 2026-12-05, R4): a command in the session's hold keyed
/// `deliver:<session>:`. Not read (the hold unreadable) is not waiting: the
/// hook fails open, and a message offered twice is tolerated, never lost.
fn printed_waits(held: &dyn run_ports::HeldFacts, session: &sessions::SessionName) -> bool {
    held.holds_command(&session.id(), &format!("deliver:{}:", session.uid()))
        .unwrap_or(false)
}

/// What a hook asks the daemon to offer: `urgencies`, unless a printed
/// delivery waits in its hold, in which case no message (the daemon's record
/// of what was printed is behind, so it would offer it again).
fn deliveries_asked<'a>(waiting: bool, urgencies: &'a [&'a str]) -> &'a [&'a str] {
    if waiting {
        &[]
    } else {
        urgencies
    }
}

impl DaemonHookContexts {
    /// The hook's session as a caller of the user's daemon, and the
    /// working directory it speaks from; None with no session named.
    fn caller(&self) -> Option<(Caller<HookDaemons>, String, Arc<fact_spool::Spool>)> {
        let session = self.env.non_empty(run_ports::SESSION_VARIABLE)?;
        let session = session.to_string_lossy().into_owned();
        let starts = self
            .env
            .utf8(run_ports::ENDPOINT_VARIABLE)
            .is_none_or(str::is_empty);
        let daemons = HookDaemons::trusting(Arc::clone(&self.env), &self.stamp, self.until, starts);
        // Its session's hold, as its facts are held: what it prints is
        // recorded as a fact, and held there while no daemon serves.
        let wiring = crate::Wiring::new(Arc::clone(&self.env)).ok()?;
        let spool = Arc::new(fact_spool::Spool::at_home(wiring.fs(), wiring.home()));
        let caller = Caller::new(
            daemons,
            &session,
            crate::daemon::caller_of(&self.env, daemon_proto::v1::client::Kind::Hook, &self.stamp),
            Box::new(crate::daemon::request_id),
        )
        .ok()?
        .outboxed(daemon_api_client::Outbox::new(
            Arc::clone(&spool) as Arc<dyn run_ports::HeldFacts>,
            crate::daemon::own_stamp(&self.env, &self.stamp),
            crate::daemon::own_offer(&self.env),
            crate::capture::held_at,
        ));
        let cwd = self
            .env
            .cwd()
            .map(|cwd| cwd.display().to_string())
            .unwrap_or_default();
        Some((caller, cwd, spool))
    }

    /// `call` on a runtime of its own, within what is left of the hook's
    /// bound.
    fn within<T>(&self, call: impl std::future::Future<Output = T>) -> Option<T> {
        let within = self.until.saturating_duration_since(Instant::now());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        runtime
            .block_on(async { tokio::time::timeout(within, call).await })
            .ok()
    }
}

impl HookContexts for DaemonHookContexts {
    fn hook_context(
        &self,
        hook: &str,
        urgencies: &[&str],
        wake: &str,
        budget: usize,
    ) -> Result<HookCarried, Unanswered> {
        // No session named: nothing waits for it, which is an answer.
        if self.env.non_empty(run_ports::SESSION_VARIABLE).is_none() {
            return Ok(HookCarried::default());
        }
        let (caller, cwd, spool) = self.caller().ok_or(Unanswered)?;
        // A printed delivery still waiting for a daemon: ask for no messages
        // (R4); the wake and what is owed go on as ever.
        let waiting = caller
            .session()
            .is_some_and(|session| printed_waits(&*spool, session));
        let urgencies = deliveries_asked(waiting, urgencies);
        let answered = self
            .within(caller.hook_context(hook, (urgencies, wake), budget, &cwd))
            .ok_or(Unanswered)?
            .map_err(|_| Unanswered)?;
        Ok(HookCarried {
            context: answered.context,
            offered: answered.offered,
        })
    }

    /// What the hook printed, recorded as a fact AFTER it printed and
    /// flushed (owner ruling 2026-12-05: at-least-once, "printed" is a fact):
    /// through the session's outbox, so a daemon that is not there is no
    /// error and the fact is held and flushed later. Not answered in time, it
    /// is not recorded: the messages stay pending and are offered again.
    fn acknowledge(&self, offered: &Offered) -> bool {
        let Some((caller, _, _)) = self.caller() else {
            return false;
        };
        self.within(caller.deliver(&offered.ids, &offered.wake))
            .is_some_and(|printed| printed.is_ok())
    }
}

#[cfg(test)]
#[path = "hook_messages.test.rs"]
mod tests;
