//! What the daemon reads back of a frontend's reports, and what a prepared
//! session's end says on its watch.

use angzarr_embedded::v1::{event_page, EventPage};
use angzarr_embedded::Any;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::{CommandBook, Cover};
use angzarr_embedded::{Answered, Failure, Rejected, StoreError};
use daemon_application::{FrontendReports, Seen};
use run_ports::{Arrival, Edge, LaunchAt, Unserved};

use super::{seen_in, StoreReports};

fn page(any: Any) -> EventPage {
    EventPage {
        body: Some(event_page::Body::Event(any)),
        ..EventPage::default()
    }
}

fn any_of<M: angzarr_embedded::markup::DomainMessage>(message: &M) -> Any {
    Any::from_msg(&message.to_wire()).unwrap()
}

#[test]
fn the_daemon_reads_the_start_then_the_end_as_the_exit() {
    let started = page(any_of(&runs::RunnerStartedRecorded {
        runtime: "claude-code".to_string(),
        workspace: String::new(),
        pid: 7,
    }));
    let ended = page(any_of(&runs::RunEnded {
        cause: runs::EndCause::RunnerExit,
        exit_code: Some(3),
        detail: String::new(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
    }));
    let seen = seen_in(Seen::default(), std::slice::from_ref(&started), &[]);
    assert_eq!(seen.started, Some(7));
    assert_eq!(seen.exited, None);
    let seen = seen_in(Seen::default(), &[started, ended.clone()], &[]);
    assert_eq!(seen.exited.map(|e| e.code), Some(Some(3)));
    assert!(seen.failed.is_none());
    // An end before any start: it never started.
    let seen = seen_in(Seen::default(), &[ended], &[]);
    assert!(seen.failed.is_some());
    assert!(!seen.closed);
}

#[test]
fn the_daemon_reads_the_session_closed() {
    let closed = page(any_of(&sessions::SessionClosed {
        cause: "user".to_string(),
        requester: None,
    }));
    assert!(seen_in(Seen::default(), &[], &[closed]).closed);
}

/// An edge over streams held in memory, counting the pages it hands out.
struct Counting {
    streams: Mutex<Vec<(String, Vec<EventPage>)>>,
    handed: AtomicUsize,
}

impl Counting {
    fn push(&self, domain: &str, any: Any) {
        let mut streams = self.streams.lock().unwrap();
        let at = match streams.iter().position(|(d, _)| d == domain) {
            Some(at) => at,
            None => {
                streams.push((domain.to_string(), Vec::new()));
                streams.len() - 1
            }
        };
        let pages = &mut streams[at].1;
        let mut next = page(any);
        next.sequence = pages.len() as u64;
        pages.push(next);
    }
}

impl Edge for Counting {
    async fn serve(&self, _: CommandBook, _: Arrival) -> Result<Answered, Unserved> {
        std::future::pending().await
    }

    async fn handle(&self, _: CommandBook) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        let pages: Vec<EventPage> = self
            .streams
            .lock()
            .unwrap()
            .iter()
            .filter(|(domain, _)| *domain == cover.domain)
            .flat_map(|(_, pages)| pages.iter().filter(|p| p.sequence >= from).cloned())
            .collect();
        self.handed.fetch_add(pages.len(), Ordering::SeqCst);
        Ok(pages)
    }
}

fn renewed() -> Any {
    any_of(&runs::LeaseRenewed::default())
}

// A terminal's finish asks every 100 ms: what a pass decodes must be what the
// streams gained since the last pass, not the streams from their start.
#[test]
fn a_pass_reads_only_what_the_streams_gained_since_the_last() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let edge = Arc::new(Counting {
        streams: Mutex::new(Vec::new()),
        handed: AtomicUsize::new(0),
    });
    let reports = StoreReports {
        edge: Arc::clone(&edge),
        runtime: runtime.handle().clone(),
        followed: Mutex::default(),
    };
    let at = LaunchAt {
        run: uuid::Uuid::new_v4().to_string(),
        session: uuid::Uuid::new_v4().to_string(),
        ..LaunchAt::default()
    };
    for _ in 0..500 {
        edge.push(runs::RUN_DOMAIN, renewed());
    }
    edge.push(
        runs::RUN_DOMAIN,
        any_of(&runs::RunnerStartedRecorded {
            runtime: "claude-code".to_string(),
            workspace: String::new(),
            pid: 7,
        }),
    );
    for _ in 0..500 {
        edge.push(sessions::SESSION_DOMAIN, renewed());
    }
    assert_eq!(reports.seen(&at).started, Some(7));

    edge.handed.store(0, Ordering::SeqCst);
    for _ in 0..3 {
        edge.push(runs::RUN_DOMAIN, renewed());
    }
    let seen = reports.seen(&at);
    assert_eq!(edge.handed.load(Ordering::SeqCst), 3);
    assert_eq!(seen.started, Some(7), "what was seen is kept");

    edge.handed.store(0, Ordering::SeqCst);
    assert_eq!(reports.seen(&at).started, Some(7));
    assert_eq!(edge.handed.load(Ordering::SeqCst), 0);

    edge.push(
        sessions::SESSION_DOMAIN,
        any_of(&sessions::SessionClosed {
            cause: "user".to_string(),
            requester: None,
        }),
    );
    assert!(reports.seen(&at).closed);
}

// A stream is the one its id names: an id that is no UUID names none, and is
// refused rather than followed or written as the nil UUID's stream.
#[test]
fn a_stream_id_that_is_no_uuid_has_no_cover() {
    for id in ["not a uuid", "", "00000000-0000-0000-0000-000000000000"] {
        assert!(super::cover(runs::RUN_DOMAIN, id).is_err(), "{id:?}");
    }
    assert!(super::cover(
        sessions::SESSION_DOMAIN,
        "0195f0a4-7b1e-7000-8000-000000000001"
    )
    .is_ok());
}
