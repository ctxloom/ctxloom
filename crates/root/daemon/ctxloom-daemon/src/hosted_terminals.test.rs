//! What the daemon reads back of a frontend's reports, and what a prepared
//! session's end says on its watch.

use angzarr_embedded::v1::{event_page, EventPage};
use angzarr_embedded::Any;

use super::seen_in;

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
    let seen = seen_in(std::slice::from_ref(&started), &[]);
    assert_eq!(seen.started, Some(7));
    assert_eq!(seen.exited, None);
    let seen = seen_in(&[started, ended.clone()], &[]);
    assert_eq!(seen.exited.map(|e| e.code), Some(Some(3)));
    assert!(seen.failed.is_none());
    // An end before any start: it never started.
    let seen = seen_in(&[ended], &[]);
    assert!(seen.failed.is_some());
    assert!(!seen.closed);
}

#[test]
fn the_daemon_reads_the_session_closed() {
    let closed = page(any_of(&sessions::SessionClosed {
        cause: "user".to_string(),
        requester: None,
    }));
    assert!(seen_in(&[], &[closed]).closed);
}
