//! The terminal's watch of the permission asks: driven by hand on tokio's
//! paused clock, so that a call made on a timer shows as a call, and none
//! waits on real time.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use daemon_api_client::Backoff;
use daemon_ports::{ApprovalSnapshots, Called, NextApprovals};
use daemon_proto::v1;

use super::tell_pushed;

const BACKOFF: Duration = Duration::from_millis(50);

type Listed = Result<v1::ListApprovalsResponse, Called>;

/// A stream of lists the test pushes by hand: it tells each in order, and is
/// otherwise silent, as a daemon with nothing to say is.
struct Pushed(tokio::sync::mpsc::UnboundedReceiver<Listed>);

impl ApprovalSnapshots for Pushed {
    fn next(&mut self) -> NextApprovals<'_> {
        Box::pin(async move { self.0.recv().await })
    }
}

/// What the watch opened: the pushing end of each stream it was given, and
/// how many times it asked for one.
#[derive(Clone, Default)]
struct Daemon {
    opened: Arc<AtomicUsize>,
    streams: Arc<Mutex<VecDeque<Pushed>>>,
    refusal: Arc<Mutex<Option<Called>>>,
}

impl Daemon {
    /// A stream the next open is given, and the end to push its lists into.
    fn will_serve(&self) -> tokio::sync::mpsc::UnboundedSender<Listed> {
        let (push, heard) = tokio::sync::mpsc::unbounded_channel();
        self.streams.lock().unwrap().push_back(Pushed(heard));
        push
    }

    fn opens(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    fn open(&self) -> impl Future<Output = Option<Result<Box<dyn ApprovalSnapshots>, Called>>> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        let answer = match self.refusal.lock().unwrap().take() {
            Some(refused) => Some(Err(refused)),
            None => self
                .streams
                .lock()
                .unwrap()
                .pop_front()
                .map(|stream| Ok(Box::new(stream) as Box<dyn ApprovalSnapshots>)),
        };
        std::future::ready(answer)
    }
}

fn ask(name: &str) -> v1::Approval {
    v1::Approval {
        name: format!("projects/calm-otter/approvals/{name}"),
        state: "waiting".to_string(),
        ..v1::Approval::default()
    }
}

fn listing(asks: &[&str]) -> Listed {
    Ok(v1::ListApprovalsResponse {
        approvals: asks.iter().map(|name| ask(name)).collect(),
        ..v1::ListApprovalsResponse::default()
    })
}

/// The watch under test, held to be polled by hand, and what it heard.
struct Watch {
    future: Pin<Box<dyn Future<Output = ()>>>,
    heard: Arc<Mutex<Vec<Vec<String>>>>,
    over: Option<tokio::sync::oneshot::Sender<()>>,
    /// The notices the watch said of a daemon that refused it.
    said: Arc<Mutex<Vec<library_application::Notice>>>,
}

impl Watch {
    fn begin(daemon: &Daemon) -> Watch {
        let (over, ended) = tokio::sync::oneshot::channel::<()>();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&heard);
        let said = Arc::new(Mutex::new(Vec::new()));
        let say = Arc::clone(&said);
        let daemon = daemon.clone();
        let future = Box::pin(async move {
            let mut until: Pin<Box<dyn Future<Output = ()> + Send>> = Box::pin(async move {
                let _ = ended.await;
            });
            tell_pushed(
                || daemon.open(),
                &mut until,
                Backoff::new(BACKOFF, BACKOFF),
                |asks| {
                    record
                        .lock()
                        .unwrap()
                        .push(asks.iter().map(|a| a.name.clone()).collect());
                },
                |notice| say.lock().unwrap().push(notice),
            )
            .await;
        });
        Watch {
            future,
            heard,
            over: Some(over),
            said,
        }
    }

    /// Polls once, with nothing to wake it: whether it is finished.
    fn poll(&mut self) -> bool {
        let mut cx = Context::from_waker(Waker::noop());
        matches!(self.future.as_mut().poll(&mut cx), Poll::Ready(()))
    }

    fn heard(&self) -> Vec<Vec<String>> {
        self.heard.lock().unwrap().clone()
    }

    fn end(&mut self) {
        let _ = self.over.take().expect("not ended yet").send(());
    }
}

/// An idle terminal asks the daemon for nothing: one stream is opened, and however long it then stays silent no second call is made.
#[tokio::test(start_paused = true)]
async fn an_idle_terminal_makes_no_periodic_calls() {
    let daemon = Daemon::default();
    let push = daemon.will_serve();
    push.send(listing(&[])).unwrap();
    let mut watch = Watch::begin(&daemon);
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 1, "one stream is opened");
    for _ in 0..3 {
        tokio::time::advance(Duration::from_secs(3600)).await;
        assert!(!watch.poll());
    }
    assert_eq!(daemon.opens(), 1, "an hour of silence opened nothing more");
    assert_eq!(watch.heard(), vec![Vec::<String>::new()]);
}

/// What the daemon pushes is told at once, with no polling interval.
#[tokio::test(start_paused = true)]
async fn a_new_ask_reaches_the_terminal_without_a_poll() {
    let daemon = Daemon::default();
    let push = daemon.will_serve();
    push.send(listing(&[])).unwrap();
    let mut watch = Watch::begin(&daemon);
    assert!(!watch.poll());
    push.send(listing(&["ask-tidy-wren"])).unwrap();
    assert!(!watch.poll());
    assert_eq!(
        watch.heard(),
        vec![
            Vec::<String>::new(),
            vec!["projects/calm-otter/approvals/ask-tidy-wren".to_string()]
        ]
    );
    assert_eq!(daemon.opens(), 1);
}

/// A stream the daemon ended is reopened after the backoff and not before, and the next daemon's list is heard.
#[tokio::test(start_paused = true)]
async fn a_broken_stream_is_opened_again_after_the_backoff_and_not_before() {
    let daemon = Daemon::default();
    let first = daemon.will_serve();
    let mut watch = Watch::begin(&daemon);
    assert!(!watch.poll());
    let second = daemon.will_serve();
    second.send(listing(&["ask-tidy-wren"])).unwrap();
    drop(first);
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 1, "the backoff has not passed");
    tokio::time::advance(BACKOFF).await;
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 2);
    assert_eq!(watch.heard().len(), 1, "the new daemon's list is heard");
}

/// A daemon that does not implement the watch (an older one) ends it, and the watch never asks again.
#[tokio::test(start_paused = true)]
async fn a_daemon_that_does_not_serve_the_watch_is_left_alone() {
    let daemon = Daemon::default();
    *daemon.refusal.lock().unwrap() = Some(Called::Unimplemented {
        method: "/ctxloom.v2.CtxloomService/WatchApprovals".to_string(),
    });
    let mut watch = Watch::begin(&daemon);
    assert!(watch.poll(), "nothing is left to watch");
    assert_eq!(daemon.opens(), 1);
}

/// With no daemon to open a stream on, the watch retries after the backoff rather than at once.
#[tokio::test(start_paused = true)]
async fn no_daemon_is_asked_again_after_the_backoff_and_not_before() {
    let daemon = Daemon::default();
    let mut watch = Watch::begin(&daemon);
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 1);
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 1, "not before the backoff");
    tokio::time::advance(BACKOFF).await;
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 2);
}

/// The watch ends when the terminal is over, whatever it was waiting on.
#[tokio::test(start_paused = true)]
async fn the_watch_ends_when_the_terminal_is_over() {
    let daemon = Daemon::default();
    let _push = daemon.will_serve();
    let mut watch = Watch::begin(&daemon);
    assert!(!watch.poll());
    watch.end();
    assert!(watch.poll());
}

/// A daemon of another build that refuses the watch over the revision of the terminal's offer is
/// said once, as a notice, and the watch is asked again after the backoff, never ended silently.
#[tokio::test(start_paused = true)]
async fn a_watch_refused_over_the_offer_is_said_once_and_tried_again() {
    use daemon_ports::Any;
    let refused = || Called::Refused {
        code: 9,
        refusal: Any::from_msg(&v1::ClientRevisionNewer {
            package: "ctxloom.sessions.v99".to_string(),
            current: 1,
            accepts: daemon_api_contract::accepts(),
        })
        .unwrap(),
    };
    let daemon = Daemon::default();
    *daemon.refusal.lock().unwrap() = Some(refused());
    let mut watch = Watch::begin(&daemon);
    assert!(!watch.poll(), "a refused offer does not end the watch");
    assert_eq!(daemon.opens(), 1);
    assert_eq!(watch.said.lock().unwrap().len(), 1, "said at once");
    *daemon.refusal.lock().unwrap() = Some(refused());
    tokio::time::advance(BACKOFF).await;
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 2, "asked again after the backoff");
    assert_eq!(watch.said.lock().unwrap().len(), 1, "said once");
    let push = daemon.will_serve();
    push.send(listing(&["ask-tidy-wren"])).unwrap();
    tokio::time::advance(BACKOFF).await;
    assert!(!watch.poll());
    assert_eq!(watch.heard().len(), 1, "a daemon that accepts is heard");
}

fn not_found() -> Called {
    use daemon_ports::Any;
    Called::Refused {
        code: 5,
        refusal: Any::from_msg(&v1::RunNotFound {
            name: "projects/p/runs/r-1".to_string(),
        })
        .unwrap(),
    }
}

/// B3: a daemon that does not know what is watched yet (a new one, its board
/// still filling) is asked again after the backoff, as one that cannot be reached is.
#[tokio::test(start_paused = true)]
async fn a_watch_the_daemon_does_not_know_yet_is_tried_again_after_the_backoff() {
    let daemon = Daemon::default();
    *daemon.refusal.lock().unwrap() = Some(not_found());
    let mut watch = Watch::begin(&daemon);
    assert!(!watch.poll(), "not found does not end the watch");
    assert_eq!(daemon.opens(), 1);
    let push = daemon.will_serve();
    push.send(listing(&["ask-tidy-wren"])).unwrap();
    tokio::time::advance(BACKOFF).await;
    assert!(!watch.poll());
    assert_eq!(daemon.opens(), 2, "asked again after the backoff");
    assert_eq!(
        watch.heard().len(),
        1,
        "the daemon that came to know it is heard"
    );
    assert!(watch.said.lock().unwrap().is_empty());
}

/// B3: a daemon that goes on not knowing it ends the retry after a bound, and
/// the end is said.
#[tokio::test(start_paused = true)]
async fn a_watch_the_daemon_never_comes_to_know_ends_after_the_bound_and_is_said() {
    let daemon = Daemon::default();
    let mut watch = Watch::begin(&daemon);
    let mut ended = false;
    for _ in 0..=crate::frontend::UNKNOWN_RUN_TRIES {
        *daemon.refusal.lock().unwrap() = Some(not_found());
        if watch.poll() {
            ended = true;
            break;
        }
        tokio::time::advance(BACKOFF).await;
    }
    assert!(ended || watch.poll(), "the retry is bounded");
    assert_eq!(daemon.opens() as u32, crate::frontend::UNKNOWN_RUN_TRIES);
    let said = watch.said.lock().unwrap();
    assert!(
        matches!(
            said.as_slice(),
            [library_application::Notice::FollowNotFound { .. }]
        ),
        "said once, in words: {} notices",
        said.len()
    );
}
