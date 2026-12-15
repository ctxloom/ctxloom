//! What the machine says up, carried to the daemon: each fact a `Record`, held and resent in
//! order when the daemon cannot take it ([`Held`]), each answer to an order up the control
//! stream. The transport is a closure, so the loop is the same on the wire and under test.

use std::future::Future;

use daemon_api_client::Backoff;
use daemon_proto::runner::{self as v1, attach_request, AttachRequest, RecordRequest};
use runner_core::Applied;
use runs_application::Identity;
use tokio::sync::mpsc;
use tonic::Status;

use super::held::{Held, Pass};
use super::machine::Upward;

/// How many resends the facts still held get once the engine has ended, before they are said
/// lost: the runner ends with the engine, and a daemon that never returns must not hold it
/// for ever.
pub(crate) const RESENDS_AFTER_END: u32 = 8;

/// Send what `from_machine` says up, in order, until it says the engine has ended. Each fact
/// is recorded through `record` before the next; one that fails for a reason a resend may
/// mend is held, with the facts after it, and resent under its key on `backoff` until it is
/// recorded, while the answers to orders still go up `control`. `identity` is the runner's
/// own and `transcripts` where its engine writes them. What is said goes through `say`.
pub(crate) async fn carry<F, Fut>(
    record: F,
    mut backoff: Backoff,
    (who, transcripts): (&Identity, Option<&str>),
    control: mpsc::Sender<AttachRequest>,
    mut from_machine: mpsc::UnboundedReceiver<Upward>,
    say: impl Fn(String),
) where
    F: Fn(RecordRequest) -> Fut,
    Fut: Future<Output = Result<v1::RecordResponse, Status>>,
{
    let mut held = Held::default();
    loop {
        let upward = if held.is_empty() {
            from_machine.recv().await
        } else {
            tokio::select! {
                upward = from_machine.recv() => upward,
                () = tokio::time::sleep(backoff.next_delay()) => {
                    if held.pass(&record, &say).await == Pass::Empty {
                        backoff.restart();
                    }
                    continue;
                }
            }
        };
        match upward {
            Some(Upward::Fact(fact)) => {
                for written in runner_core::written(&fact, transcripts) {
                    held.hold(super::record_of(&written, who));
                }
                if held.pass(&record, &say).await == Pass::Empty {
                    backoff.restart();
                }
            }
            Some(Upward::Applied { number, applied }) => {
                let outcome = match applied {
                    Applied::Done => v1::AppliedOutcome::Done,
                    Applied::NotApplicable => v1::AppliedOutcome::NotApplicable,
                };
                let applied = AttachRequest {
                    kind: Some(attach_request::Kind::Applied(v1::Applied {
                        number,
                        outcome: outcome.into(),
                        why: String::new(),
                    })),
                };
                let _ = control.send(applied).await;
            }
            Some(Upward::Ended) | None => break,
        }
    }
    for _ in 0..RESENDS_AFTER_END {
        if held.pass(&record, &say).await == Pass::Empty {
            return;
        }
        tokio::time::sleep(backoff.next_delay()).await;
    }
    say(format!(
        "{} facts not recorded: the daemon did not take them before the runner ended",
        held.len()
    ));
}

#[cfg(test)]
#[path = "upward.test.rs"]
mod tests;
