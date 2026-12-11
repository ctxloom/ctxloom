//! What a run's end says to its watchers, as the stream records it.

use daemon_proto::v1;
use run_application::{Done, RunError};
use run_control::{Answer, Ended};

use super::events_of;

fn answered(text: &str) -> Done<Answer> {
    Done {
        result: Ok(Answer {
            harp: "h".to_string(),
            session: "s".to_string(),
            engine: "claude-code".to_string(),
            answer: text.to_string(),
        }),
        notices: vec![library_application::Notice::AgentNotDefinedYet {
            agent: "noticed".to_string(),
        }],
    }
}

/// An answered run tells its watchers the notices first, then the reply, then
/// the end, in that order.
#[test]
fn test_an_answered_run_says_its_notices_its_reply_then_its_end() {
    let events = events_of(&answered("HELLO"), Some("HELLO"));
    assert_eq!(events.len(), 3);
    assert!(matches!(
        events[0].event,
        Some(v1::run_event::Event::Notice(_))
    ));
    assert_eq!(
        events[1].event,
        Some(v1::run_event::Event::Reply("HELLO".to_string()))
    );
    assert_eq!(
        events[2].event,
        Some(v1::run_event::Event::End(v1::RunEnd::default()))
    );
}

/// A session that ended without an answer sends no reply event, only its end.
#[test]
fn test_a_session_that_ended_says_no_reply() {
    let ended = Done::<Ended> {
        result: Ok(Ended {
            harp: "h".to_string(),
            session: "s".to_string(),
            engine: "claude-code".to_string(),
            code: Some(0),
        }),
        notices: Vec::new(),
    };
    let events = events_of(&ended, None);
    assert_eq!(events.len(), 1);
}

/// A failed run reports its error code as the end event instead of a reply.
#[test]
fn test_a_run_that_failed_says_its_error_as_its_end() {
    let failed = Done::<Answer> {
        result: Err(RunError::NotEnded {
            run: "r".to_string(),
        }),
        notices: Vec::new(),
    };
    let events = events_of(&failed, None);
    assert!(matches!(
        &events[0].event,
        Some(v1::run_event::Event::End(end)) if end.code == "run-application-not-ended"
    ));
}
