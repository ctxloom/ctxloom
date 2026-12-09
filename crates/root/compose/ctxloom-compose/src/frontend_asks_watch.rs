//! The terminal's watch of the permission asks, the pushed half: a stream the
//! daemon tells the asks of the project on, from which each new ask is told
//! to the human. It asks the daemon for nothing while the stream is quiet:
//! one stream is opened, and opened again only when it breaks.

use std::future::Future;
use std::pin::Pin;

use daemon_api_client::Backoff;
use daemon_ports::{ApprovalSnapshots, Called};
use daemon_proto::v1;

use crate::frontend::{first, First};

/// A future that is ready once the terminal is over.
pub(crate) type Until<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

/// Tell `hear` of the asks of each list the stream `open` yields pushes,
/// until `until` is ready. A stream that breaks, or that no daemon could be
/// asked for, is opened again after `backoff`; a daemon that does not serve
/// the watch (a refusal, or no such method) has nothing to say of asks, and
/// ends it.
pub(crate) async fn tell_pushed<Open, Opening>(
    mut open: Open,
    until: &mut Until<'_>,
    mut backoff: Backoff,
    mut hear: impl FnMut(&[v1::Approval]),
) where
    Open: FnMut() -> Opening,
    Opening: Future<Output = Option<Result<Box<dyn ApprovalSnapshots>, Called>>> + Send,
{
    loop {
        let mut snapshots = match first(Box::pin(open()), until).await {
            First::Right(()) => return,
            First::Left(Some(Ok(snapshots))) => {
                backoff.restart();
                snapshots
            }
            First::Left(Some(Err(Called::Refused { .. } | Called::Unimplemented { .. }))) => return,
            First::Left(_) => {
                if wait(backoff.next_delay(), until).await {
                    return;
                }
                continue;
            }
        };
        loop {
            match first(snapshots.next(), until).await {
                First::Right(()) => return,
                First::Left(Some(Ok(listed))) => hear(&listed.approvals),
                First::Left(_) => break,
            }
        }
        if wait(backoff.next_delay(), until).await {
            return;
        }
    }
}

/// Whether `until` was ready before `delay` had passed.
async fn wait(delay: std::time::Duration, until: &mut Until<'_>) -> bool {
    matches!(
        first(Box::pin(tokio::time::sleep(delay)), until).await,
        First::Right(())
    )
}

#[cfg(test)]
#[path = "frontend_asks_watch.test.rs"]
mod tests;
