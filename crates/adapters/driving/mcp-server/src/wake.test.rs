//! The terminal wake's poster at work (owner ruling 2026-11-18), against a
//! fake daemon whose watch the test feeds and a fake socket that records.
//! Time is tokio's paused clock: a wake's 60 s pass when the test advances
//! it, never by waiting; each race is forced by the order of the feed.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_api_client::{Called, CommandBook, Synced};
use daemon_proto::v1;

use crate::wake::{keep_awake, Wakes};

const ME: &str = "projects/calm-quiet-heron/sessions/amber-quiet-heron";
const N1: &str = "0123456789abcdef";

#[derive(Default)]
struct Seen {
    /// Each command's type name, in order.
    commands: Vec<String>,
    /// Each line posted.
    posted: Vec<String>,
    /// When each watch of the session was asked for.
    watches: Vec<tokio::time::Instant>,
}

#[derive(Clone)]
struct Daemon {
    seen: Arc<Mutex<Seen>>,
    feed: Arc<Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<v1::SessionSignal>>>>,
    refusing: bool,
    /// Answers every write as one it had already.
    duplicate: bool,
}

impl daemon_api_client::Daemons for Daemon {
    type Api = Daemon;

    async fn serving(&self) -> Result<Option<Daemon>, daemon_api_client::Unreached> {
        Ok(Some(self.clone()))
    }

    async fn reach(&self) -> Result<Daemon, daemon_api_client::Unreached> {
        Ok(self.clone())
    }
}

struct Fed(tokio::sync::mpsc::UnboundedReceiver<v1::SessionSignal>);

impl daemon_api_client::SessionSignals for Fed {
    fn next(&mut self) -> daemon_api_client::NextSignal<'_> {
        Box::pin(async move { self.0.recv().await.map(Ok) })
    }
}

macro_rules! never {
    ($($method:ident($request:ident) -> $response:ident),* $(,)?) => {
        $(
            async fn $method(&self, _: v1::$request) -> Result<v1::$response, Called> {
                unreachable!()
            }
        )*
    };
}

impl daemon_api_client::DaemonApi for Daemon {
    never!(
        get_daemon(GetDaemonRequest) -> Daemon,
        stop_daemon(StopDaemonRequest) -> Daemon,
        resolve_project(ResolveProjectRequest) -> Project,
        get_project(GetProjectRequest) -> Project,
        list_sessions(ListSessionsRequest) -> ListSessionsResponse,
        search_sessions(SearchSessionsRequest) -> ListSessionsResponse,
    );

    /// A write with no projection back is read back (as the session).
    async fn get_session(&self, r: v1::GetSessionRequest) -> Result<v1::Session, Called> {
        Ok(v1::Session {
            name: r.name,
            ..v1::Session::default()
        })
    }

    async fn watch_session(
        &self,
        request: v1::WatchSessionRequest,
    ) -> Result<Box<dyn daemon_api_client::SessionSignals>, Called> {
        assert_eq!(request.name, ME, "its own session");
        self.seen
            .lock()
            .unwrap()
            .watches
            .push(tokio::time::Instant::now());
        match self.feed.lock().unwrap().take() {
            Some(feed) => Ok(Box::new(Fed(feed))),
            None => Err(Called::Unreachable {
                detail: "watched once".to_string(),
            }),
        }
    }

    async fn handle_sync(&self, book: CommandBook, _: Vec<String>) -> Result<Synced, Called> {
        let Some(angzarr_embedded::v1::command_page::Body::Command(command)) =
            book.page.as_ref().and_then(|page| page.body.clone())
        else {
            panic!("a command");
        };
        let name = command
            .payload
            .unwrap()
            .type_url
            .rsplit('.')
            .next()
            .unwrap()
            .to_string();
        self.seen.lock().unwrap().commands.push(name);
        if self.refusing {
            return Err(Called::Refused {
                code: 9,
                refusal: prost_types::Any::default(),
            });
        }
        Ok(Synced {
            applied: !self.duplicate,
            projections: Vec::new(),
        })
    }
}

/// The socket claude exported: records each post, or fails each.
struct Socket {
    seen: Arc<Mutex<Seen>>,
    failing: bool,
}

impl daemon_api_client::AgentFeed for Socket {
    fn post_wake(&self, _: daemon_api_client::Recorded, line: &str) -> Result<(), String> {
        if self.failing {
            return Err("no listener".to_string());
        }
        self.seen.lock().unwrap().posted.push(line.to_string());
        Ok(())
    }
}

struct World {
    seen: Arc<Mutex<Seen>>,
    feed: tokio::sync::mpsc::UnboundedSender<v1::SessionSignal>,
}

impl World {
    fn commands(&self) -> Vec<String> {
        self.seen.lock().unwrap().commands.clone()
    }

    fn posted(&self) -> Vec<String> {
        self.seen.lock().unwrap().posted.clone()
    }

    fn signal(&self, wakes: &[&str], outstanding: &str) {
        self.feed
            .send(v1::SessionSignal {
                wakes: wakes.iter().map(ToString::to_string).collect(),
                outstanding_wake: outstanding.to_string(),
                woken: Vec::new(),
            })
            .unwrap();
    }
}

/// Let the poster's task run until it waits again.
async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// A poster for `ME` started, over a daemon that refuses every write when
/// `refusing` and a socket that fails every post when `failing`.
fn started(refusing: bool, failing: bool) -> World {
    started_as(refusing, failing, false)
}

/// As [`started`], over a daemon that answers every write a DUPLICATE when
/// `duplicate`.
fn started_as(refusing: bool, failing: bool, duplicate: bool) -> World {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (feed, fed) = tokio::sync::mpsc::unbounded_channel();
    let daemon = Daemon {
        seen: Arc::clone(&seen),
        feed: Arc::new(Mutex::new(Some(fed))),
        refusing,
        duplicate,
    };
    let caller =
        daemon_api_client::Caller::new(daemon, ME, v1::Caller::default(), Box::new(String::new))
            .unwrap_or_else(|_| panic!("a name"));
    let wakes = Wakes {
        post: Arc::new(Socket {
            seen: Arc::clone(&seen),
            failing,
        }),
        mint: Box::new(|| N1.to_string()),
        backoff: daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT),
    };
    tokio::spawn(keep_awake(Arc::new(caller), wakes));
    World { seen, feed }
}

#[tokio::test(start_paused = true)]
async fn a_pending_wake_is_issued_then_posted() {
    let world = started(false, false);
    world.signal(&["m1"], "");
    settle().await;
    assert_eq!(world.commands(), ["IssueWake"]);
    assert_eq!(world.posted(), [daemon_api_client::wake_line(N1)]);
}

// Rule 6: a wake the daemon already had (a DUPLICATE answer) is one that was
// issued before, and posting it again would start a second turn. Nothing is
// posted; it is forgotten, and what it was for is woken for again at the next
// signal.
#[tokio::test(start_paused = true)]
async fn a_wake_the_daemon_answers_as_a_duplicate_is_never_posted() {
    let world = started_as(false, false, true);
    world.signal(&["m1"], "");
    settle().await;
    assert_eq!(world.commands(), ["IssueWake"]);
    assert!(world.posted().is_empty(), "{:?}", world.posted());
}

// Not answered in its time: disarmed, its messages left for the next
// prompt.
#[tokio::test(start_paused = true)]
async fn a_wake_not_answered_in_its_time_is_disarmed() {
    let world = started(false, false);
    world.signal(&["m1"], "");
    settle().await;
    world.signal(&["m1"], N1);
    settle().await;
    tokio::time::advance(daemon_api_client::DISARM_AFTER - Duration::from_secs(1)).await;
    settle().await;
    assert_eq!(world.commands(), ["IssueWake"], "not yet");
    tokio::time::advance(Duration::from_secs(1)).await;
    settle().await;
    assert_eq!(world.commands(), ["IssueWake", "DisarmWake"]);
}

// The race, its turn first: redeemed before its time, never disarmed.
#[tokio::test(start_paused = true)]
async fn a_wake_answered_before_its_time_is_not_disarmed() {
    let world = started(false, false);
    world.signal(&["m1"], "");
    settle().await;
    world.signal(&["m1"], N1);
    settle().await;
    world.signal(&[], "");
    settle().await;
    tokio::time::advance(daemon_api_client::DISARM_AFTER * 2).await;
    settle().await;
    assert_eq!(world.commands(), ["IssueWake"]);
}

// A wake the daemon refuses is never posted, and is tried again at the
// next signal (its keepalive).
#[tokio::test(start_paused = true)]
async fn a_wake_the_daemon_refuses_is_never_posted_and_is_tried_again() {
    let world = started(true, false);
    world.signal(&["m1"], "");
    settle().await;
    assert_eq!(world.commands(), ["IssueWake"]);
    assert!(world.posted().is_empty());
    world.signal(&["m1"], "");
    settle().await;
    assert_eq!(world.commands(), ["IssueWake", "IssueWake"]);
    assert!(world.posted().is_empty());
}

// A post that fails: the wake issued for it is disarmed at once.
#[tokio::test(start_paused = true)]
async fn a_wake_whose_post_fails_is_disarmed_at_once() {
    let world = started(false, true);
    world.signal(&["m1"], "");
    settle().await;
    assert_eq!(world.commands(), ["IssueWake", "DisarmWake"]);
}

// A watch that ends (the daemon gone) is opened again after the shared
// backoff: a short wait first, each following wait twice the last, none
// longer than the cap; not a fixed second.
#[tokio::test(start_paused = true)]
async fn a_watch_that_ends_is_opened_again_at_growing_delays_to_the_cap() {
    let world = started(false, false);
    // The feed's end is the watch's: the daemon is gone.
    drop(world.feed);
    tokio::time::sleep(Duration::from_secs(30)).await;
    let passes = {
        let mut watches = world.seen.lock().unwrap().watches.clone();
        watches.dedup();
        watches
    };
    let gaps: Vec<Duration> = passes.windows(2).map(|w| w[1] - w[0]).collect();
    let ms = Duration::from_millis;
    assert_eq!(
        gaps[..8],
        [50, 100, 200, 400, 800, 1600, 2000, 2000].map(ms),
        "first {passes:?}"
    );
}
