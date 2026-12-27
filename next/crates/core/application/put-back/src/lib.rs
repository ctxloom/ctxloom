//! Putting back what was set aside, and then catching the handler up.
//!
//! What must hold: after a put-back, nothing of the stream is left waiting. A dead letter holds its handler's later events of the
//! same stream behind it, and a put-back handles the one event only; those behind are handled by nothing until the stream gets
//! another event, which may never come. So a put-back is always followed by a catch-up of the handlers that read the stream, and
//! this is the one place that does both. A catch-up that meets an event that fails again ends there: the next round goes on.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::Stop;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::catch_up_request::Scope;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::replay_dead_letters_request::Which;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::CatchUpBehind;
use angzarr_embedded::Time;
use angzarr_embedded_host::App;
use angzarr_store_sqlite::SqliteStore;
use tokio::sync::Notify;

/// The application that both programs host.
pub type Shop = App<Arc<SqliteStore>>;

/// What was set aside for `which` put back, and then each of `handlers` caught up: on the one stream when `which` is a stream, on
/// every stream it is behind on otherwise. What failed, as lines for the log; none when all went well.
pub async fn put_back(app: &Shop, which: Which, handlers: &[&str]) -> Vec<String> {
    let mut failed = Vec::new();
    let scope = match &which {
        Which::Stream(cover) => Scope::Stream(cover.clone()),
        _ => Scope::Behind(CatchUpBehind { aggregate: None }),
    };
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
    for handler in handlers {
        match app.catch_up(&(), handler, scope.clone()).await {
            Ok(mut caught) => {
                while let Some(one) = caught.next().await {
                    if let Err(why) = one {
                        failed.push(format!("catching up {handler} failed: {why}"));
                    }
                }
            }
            Err(why) => failed.push(format!("catching up {handler} could not begin: {why}")),
        }
    }
    failed
}

/// Every `every` of `time`, and whenever `notice` is told, until `stopped`: what was set aside for each of `handlers` put back and the
/// handler caught up. The task that stands where the App's own put-back by age would, which leaves what waited behind the letter.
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
            for line in put_back(&app, Which::Handler((*handler).to_owned()), &[handler]).await {
                report(&line);
            }
        }
    }
}
