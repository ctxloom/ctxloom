//! A run's stream as the events its watchers are told: derived from the
//! run's pages, the same for any daemon that reads them.

use angzarr_embedded::v1::{event_page, EventPage};
use angzarr_embedded::Payload as _;
use daemon_proto::v1;

use super::derive;

fn page(sequence: u64, event: impl Into<runs::RunEvent>) -> EventPage {
    EventPage {
        sequence,
        body: Some(event_page::Body::Event(event.into().to_any())),
        ..Default::default()
    }
}

/// A run's end as its host records it: its notices by code, its exit status
/// and diagnostic (none: it answered).
fn reported(notices: &[&str], end: Option<v1::RunEnd>) -> runs::RunEnded {
    let end = end.unwrap_or_default();
    runs::RunEnded {
        cause: runs::EndCause::RunnerExit,
        exit_code: Some(0),
        detail: String::new(),
        code: end.code.clone(),
        args: end
            .args
            .iter()
            .map(|arg| runs::DiagnosticArg {
                name: arg.name.clone(),
                text: arg.value.clone(),
            })
            .collect(),
        refusals: Vec::new(),
        notices: notices
            .iter()
            .map(|code| runs::RunDiagnostic {
                code: (*code).to_string(),
                args: Vec::new(),
            })
            .collect(),
        exit_status: end.exit,
    }
}

fn completed(answer: &str) -> runs::TurnCompletedRecorded {
    runs::TurnCompletedRecorded {
        turn: 1,
        answer: answer.to_string(),
        ..Default::default()
    }
}

fn kinds(told: &[daemon_application::Logged]) -> Vec<&'static str> {
    told.iter()
        .map(|logged| match logged.event.event {
            Some(v1::run_event::Event::Notice(_)) => "notice",
            Some(v1::run_event::Event::Reply(_)) => "reply",
            Some(v1::run_event::Event::End(_)) => "end",
            Some(v1::run_event::Event::Stop(_)) => "stop",
            Some(v1::run_event::Event::Told(_)) => "told",
            None => "none",
        })
        .collect()
}

// What the hosting thread reported, with the reply the run's turn answered,
// is what a watcher is told: each event at its page's sequence (pages are
// discrete), so a page's events are one unit.
#[test]
fn test_an_answered_run_is_told_its_notices_its_reply_and_its_end() {
    let pages = [
        page(0, completed("HELLO")),
        page(1, reported(&["noticed"], None)),
    ];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["notice", "reply", "end"]);
    assert!(told.iter().all(|logged| logged.sequence == 1));
    assert_eq!(
        told[1].event.event,
        Some(v1::run_event::Event::Reply("HELLO".to_string()))
    );
    assert!(told
        .iter()
        .all(|logged| logged.event.position == logged.sequence));
}

// What a run's watchers (and the distiller, which reads the same stream) are
// told never carries the engine's words from a turn that was cut: the
// recorded interruption is no reply.
#[test]
fn test_a_cut_turns_output_is_never_a_reply_a_watcher_or_the_distiller_is_told() {
    let cut = runs::TurnInterrupted {
        turn: 1,
        message_ids: Vec::new(),
        requester: None,
        cause: "interrupted".to_string(),
        output: "STOP what you are doing".to_string(),
    };
    let pages = [page(0, cut), page(1, reported(&[], None))];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["end"]);
    assert!(
        !format!("{told:?}").contains("STOP what you are doing"),
        "{told:?}"
    );
}

#[test]
fn test_a_run_that_failed_is_told_its_end_and_no_reply() {
    let failed = v1::RunEnd {
        exit: 32,
        code: "run-application-turn-failed".to_string(),
        ..Default::default()
    };
    let pages = [
        page(0, completed("ignored")),
        page(1, reported(&[], Some(failed.clone()))),
    ];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["end"]);
    assert_eq!(told[0].event.event, Some(v1::run_event::Event::End(failed)));
}

#[test]
fn test_a_stop_asked_is_told_where_the_stream_recorded_it() {
    let pages = [page(
        3,
        runs::StopRequested {
            reason: "SIGTERM".to_string(),
            requester: None,
            cause: String::new(),
        },
    )];
    let told = derive(&pages);
    assert_eq!(kinds(&told), ["stop"]);
    assert_eq!(told[0].sequence, 3);
}

#[test]
fn test_a_stream_that_reported_nothing_tells_nothing() {
    assert!(derive(&[page(0, completed("x"))]).is_empty());
}

// A terminal session's end waits for what its daemon said after the exit
// (`RunNoticed`): they are one page, the notices then the end, so a frontend
// that reads up to the end has them, and one resumed after that page repeats
// none.
#[test]
fn test_a_terminal_sessions_end_is_told_with_what_was_said_after_its_exit() {
    let enqueued = runs::RunEnqueued {
        session: "s".to_string(),
        incarnation: 1,
        mode: runs::RunMode::Interactive,
        grant: None,
        spec: None,
    };
    let noticed = runs::RunNoticed {
        notices: vec![runs::RunDiagnostic {
            code: "library-application-notice-checkout-left".to_string(),
            args: Vec::new(),
        }],
    };
    let exit = || page(2, reported(&[], None));
    let before = derive(&[page(1, enqueued.clone()), exit()]);
    assert!(
        before.is_empty(),
        "no end until the daemon has spoken: {before:?}"
    );
    let told = derive(&[page(1, enqueued), exit(), page(3, noticed)]);
    assert_eq!(kinds(&told), ["notice", "end"]);
    assert!(told.iter().all(|logged| logged.sequence == 3));
}
