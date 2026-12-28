//! Putting back what was set aside. angzarr goes on with the stream by itself afterwards: once the event is handled, what the
//! stream recorded since follows in order, as the bus's ordinary work, so nothing here catches a handler up. (The tests of
//! `daemon-node` that show no message is left waiting behind a put-back one are the proof, and stay.)

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Stop;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::replay_dead_letters_request::Which;
use angzarr_embedded::Time;
use angzarr_embedded_host::App;
use angzarr_store_sqlite::SqliteStore;
use tokio::sync::Notify;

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
    handlers: &'static [&'static str],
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
        for handler in handlers {
            for line in put_back(&app, Which::Handler((*handler).to_owned())).await {
                report(&line);
            }
        }
    }
}
