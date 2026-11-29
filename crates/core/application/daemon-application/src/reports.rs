//! A stop asked of a hosted run is `runs.RequestStop` on its own stream
//! ([`RunRecord::stop`]); a watch tails it (`RunTail`), so no table of events
//! and no wake channel stands between a hosting thread and its watchers. How a
//! run ended is its `RunEnded`'s.

use daemon_proto::v1;
use library_application::Notice;
use run_application::client::{answered, end_of, notice_of};
use run_application::Done;

/// Where a hosting thread records the stop a frontend is to be told: on the
/// run's own stream, as `runs.RequestStop`. A run's end, and how it ended, is
/// the run's own `RunEnded`, recorded by its host with the exit; nothing here
/// carries it.
pub trait RunRecord: Send + Sync {
    /// Record that `run` is asked to stop, for `reason`, once.
    fn stop(&self, run: &str, reason: &str);

    /// Record what `run`'s host said after its end (`notices`), once: a fact
    /// of its own on the run's stream, apart from the end.
    fn noticed(&self, run: &str, notices: &[&Notice]);
}

/// What a terminal session's daemon says after its frontend's exit: the
/// checkout it could not take and the workspace it could not have. What the
/// run said before its terminal started went to its frontend with its launch.
pub(crate) fn after_exit(notices: &[Notice]) -> Vec<&Notice> {
    notices
        .iter()
        .filter(|notice| {
            matches!(
                notice,
                Notice::CheckoutLeft { .. } | Notice::WorkspaceUnavailable { .. }
            )
        })
        .collect()
}

/// The events a one-shot's `done` stands for, in the order told: what it
/// noticed, its reply and its end.
pub(crate) fn events_of<T>(done: &Done<T>, reply: Option<&str>) -> Vec<v1::RunEvent> {
    let event = |event| v1::RunEvent {
        event: Some(event),
        ..Default::default()
    };
    let mut events: Vec<v1::RunEvent> = done
        .notices
        .iter()
        .map(|notice| event(v1::run_event::Event::Notice(notice_of(notice))))
        .collect();
    match &done.result {
        Ok(_) => {
            if let Some(reply) = reply {
                events.push(event(v1::run_event::Event::Reply(reply.to_string())));
            }
            events.push(event(v1::run_event::Event::End(answered())));
        }
        Err(error) => events.push(event(v1::run_event::Event::End(end_of(error)))),
    }
    events
}

#[cfg(test)]
#[path = "reports.test.rs"]
mod tests;
