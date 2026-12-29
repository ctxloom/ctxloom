//! Putting back what was set aside. angzarr goes on with the stream by itself afterwards: once the event is handled, what the
//! stream recorded since follows in order, as the bus's ordinary work, so nothing here catches a handler up. (The tests of
//! `daemon-node` that show no message is left waiting behind a put-back one are the proof, and stay.)

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::{Backoff, Stop};
use angzarr_embedded::angzarr_proto_transport_distributed::v1::replay_dead_letters_request::Which;
use angzarr_embedded::SignedDuration;
use angzarr_embedded::Time;
use angzarr_embedded_host::App;
use angzarr_store_sqlite::SqliteStore;
use tokio::sync::Notify;

/// How long angzarr waits before it sends again an event that is held because what it needs is away: 1 s, each wait 1.6 times the one
/// before, at most 3 s (angzarr's own is 120 s at most). [inferred] A catch-up of the stream, driven to its end, sends a held event at
/// once, but at angzarr `d6363c09` the stream's next event still waits out the old pause. So the largest pause is kept small: a runner
/// or a daemon that comes back is told within seconds, and nothing of ours waits or polls.
pub const HELD_RETRY: Backoff = Backoff {
    initial: SignedDuration::from_secs(1),
    multiplier: 1.6,
    max: SignedDuration::from_secs(3),
    jitter: 0.2,
};

/// The application that both programs host.
pub type Shop = App<Arc<SqliteStore>>;

/// What was set aside for `which` put back. What failed, as lines for the log; none when all went well.
pub async fn put_back(app: &Shop, which: Which) -> Vec<String> {
    let mut failed = Vec::new();
    match app.put_back(&(), Some(which)).await {
        Ok(mut back) => {
            while let Some(one) = back.next().await {
                if let Err(why) = one {
                    failed.push(format!("what was set aside could not be put back: {why}"));
                }
            }
        }
        Err(why) => failed.push(format!("what was set aside could not be put back: {why}")),
    }
    failed
}

/// Every `every` of `time`, and whenever `notice` is told, until `stopped`: what was set aside for each of `handlers` put back. The task that stands where the App's own put-back by age would.
pub async fn every(
    app: Arc<Shop>,
    time: Arc<dyn Time>,
    every: Duration,
    handlers: Vec<&'static str>,
    notice: Arc<Notify>,
    stopped: Stop,
    report: impl Fn(&str) + Send,
) {
    loop {
        tokio::select! {
            () = time.sleep(every) => {}
            () = notice.notified() => {}
            () = stopped.fired() => return,
        }
        for handler in &handlers {
            for line in put_back(&app, Which::Handler((*handler).to_owned())).await {
                report(&line);
            }
        }
    }
}
