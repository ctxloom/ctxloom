//! `fragment|command distill` served (step 10b): how a write that was not
//! made ends the run. The ask, the
//! run and the write end to end are content_distill.feature's (the mock
//! engine as the model).

use coded_diagnostic::Diagnostic;
use daemon_proto::v1;
use exit_code::{Exit, ExitClass};

use super::*;
use daemon_api_contract::ApiRefusal;

const RUN: &str = "0195f0a4-7b1e-7000-8000-000000000001";

/// The write is keyed by its run: the same outcome told twice is one write
/// (a DUPLICATE), and two runs' are two.
#[test]
fn test_a_distill_s_write_is_keyed_by_its_run() {
    let key = write_key(RUN);
    assert_eq!(key, format!("distill:{RUN}"));
    let id = keyed_request_id(&key);
    assert!(uuid::Uuid::parse_str(&id).is_ok(), "a uuid: {id}");
    assert_eq!(id, keyed_request_id(&write_key(RUN)), "stable");
    assert_ne!(
        id,
        keyed_request_id(&write_key("0195f0a4-7b1e-7000-8000-000000000002")),
        "one per run"
    );
}

/// A distill write that was not made ends the run under the code of the refusal or failure that stopped it, refusals exiting as refused and other errors as failed.
#[test]
fn test_a_write_not_made_ends_the_run_in_its_own_words() {
    let stale = ApiError::Refused(crate::library_refusal(
        &library_tree::LibraryTreeRejection::PlanStale {
            path: "bundles/lore/fragments/rules.distilled.md".to_string(),
            expected: "a".to_string(),
            found: "b".to_string(),
        },
    ));
    let ended = unwritten(&stale);
    assert_eq!(ended.code(), "library-tree-plan-stale");
    assert_eq!(ended.exit(), Exit::REFUSED);

    let moved = ApiError::Refused(ApiRefusal::of(&v1::LibraryDistillSourceMoved {
        reference: "lore#fragments/rules".to_string(),
    }));
    let ended = unwritten(&moved);
    assert_eq!(ended.code(), "library-application-distill-source-moved");
    assert_eq!(ended.exit(), Exit::REFUSED);

    let broke = ApiError::Failed {
        detail: "the store".to_string(),
    };
    let ended = unwritten(&broke);
    assert_eq!(ended.code(), "daemon-api-contract-failed");
    assert_eq!(ended.exit(), Exit::FAILED);
}

// Owner 2026-11-28: what a distill's write came to is a fact of its run, and
// the run's watch says it past the run's own end.

const SESSION_ID: &str = "5f0c7a52-4444-5444-8444-000000000004";
const FRAGMENT: &str = "projects/calm-quiet-heron/bundles/demo/fragments/x";

/// The run of `session`'s first incarnation, as text.
fn run_text(session: &str) -> String {
    uuid::Uuid::from_slice(&runs::run_root(session, 1).value)
        .unwrap()
        .hyphenated()
        .to_string()
}

fn run_cover(session: &str) -> angzarr_embedded::v1::Cover {
    angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(session, 1)),
        edition: None,
    }
}

/// A distill run of `session` with its answer recorded, as the policy finds
/// it.
async fn answered_run(f: &crate::server::tests::Fixture, session: &str) {
    use angzarr_embedded::CommandBookExt as _;
    let cover = run_cover(session);
    let enqueue = runs::EnqueueRun {
        face: None,
        session: session.to_string(),
        incarnation: 1,
        mode: runs::RunMode::Structured,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: Some(runs::LaunchSpec {
            distill: Some(runs::DistillPurpose {
                reference: FRAGMENT.to_string(),
                kind: "fragment".to_string(),
                digest: "d1".to_string(),
                etag: "3".to_string(),
                cwd: "/work".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        session_runtime: String::new(),
        harp: String::new(),
        owner: None,
        open_incarnation: None,
        location: None,
    };
    let queue = runs::QueueTurn {
        session: String::new(),
        prompt_ref: String::new(),
        resume: false,
        message_ids: Vec::new(),
        delivery: runs::TurnDelivery::Wake,
        requester: None,
        retry: false,
    };
    for command in [
        runs::RunCommand::from(enqueue),
        runs::RunCommand::from(queue),
    ] {
        f.world
            .handle(angzarr_embedded::v1::CommandBook::command_of(
                cover.clone(),
                &command,
            ))
            .await
            .unwrap();
    }
    let completed = runs::RecordTurnConcluded {
        turn: 1,
        message_ids: Vec::new(),
        outcome: runs::RecordTurnConcludedOutcome::Completed(runs::RecordTurnConcludedCompleted {
            answer: "SHORT".to_string(),
            ..Default::default()
        }),
    };
    f.world
        .record(sessions::fact_book(cover, &completed, "turn:d:1:concluded"))
        .await
        .unwrap();
}

/// What the run's stream recorded of the write: its end and its notices.
async fn recorded(
    f: &crate::server::tests::Fixture,
    session: &str,
) -> Option<(Vec<u8>, Vec<Vec<u8>>)> {
    use angzarr_embedded::Payload as _;
    use run_ports::Edge as _;
    f.world
        .events(&run_cover(session), 0)
        .await
        .unwrap()
        .into_iter()
        .find_map(|page| {
            let Some(angzarr_embedded::v1::event_page::Body::Event(any)) = page.body else {
                return None;
            };
            match runs::RunEvent::from_any(&any) {
                Ok(runs::RunEvent::DistillWritten(written)) => Some((written.end, written.notices)),
                _ => None,
            }
        })
}

fn notice_of(text: &str) -> v1::Notice {
    v1::Notice {
        text: text.to_string(),
        ..v1::Notice::default()
    }
}

fn event_end(exit: i32, code: &str) -> v1::RunEvent {
    v1::RunEvent {
        event: Some(v1::run_event::Event::End(v1::RunEnd {
            exit,
            code: code.to_string(),
            ..v1::RunEnd::default()
        })),
        ..Default::default()
    }
}

/// How the run ended, recorded on its stream as its host records it (the
/// exit fact carrying the diagnosis): the run's `notices` (each by its code)
/// and its end (none: it answered).
async fn reported(
    f: &crate::server::tests::Fixture,
    session: &str,
    notices: &[&str],
    end: Option<v1::RunEnd>,
) {
    let end = end.unwrap_or_default();
    let fact = runs::RecordRunExited {
        code: 0,
        signal: 0,
        diagnosis: runs::RunDiagnosis {
            exit_status: end.exit,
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
        },
    };
    f.world
        .record(sessions::fact_book(
            run_cover(session),
            &fact,
            &format!("exit:{session}"),
        ))
        .await
        .unwrap();
    f.catch_up().await;
}

/// The watch of `session`'s run, from the first, read to its end.
async fn watched_distill(f: &crate::server::tests::Fixture, session: &str) -> Vec<v1::RunEvent> {
    let mut watch = crate::RunStream::of(
        Arc::clone(&f.world),
        Arc::clone(&f.world) as _,
        &run_text(session),
        0,
    );
    let mut told = Vec::new();
    while let Some(event) =
        tokio::time::timeout(std::time::Duration::from_secs(5), watch.next_event())
            .await
            .expect("the watch ends")
            .unwrap()
    {
        told.push(event);
    }
    told
}

/// A written distill is recorded as a fact of its run, carrying the notices the write said and no end of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_written_distill_is_recorded_on_its_run_with_the_notices_it_said() {
    let f = crate::server::tests::fixture();
    answered_run(&f, SESSION_ID).await;
    assert!(recorded(&f, SESSION_ID).await.is_none(), "not yet");
    let said = v1::Notice {
        text: "distilled".to_string(),
        ..v1::Notice::default()
    };
    f.api
        .record_outcome(&run_text(SESSION_ID), Ok(vec![said.clone()]))
        .await
        .unwrap();
    let (end, notices) = recorded(&f, SESSION_ID).await.expect("DistillWritten");
    assert!(end.is_empty(), "written: the run ends as its engine did");
    let [notice] = notices.as_slice() else {
        panic!("one notice");
    };
    assert_eq!(
        <v1::Notice as prost::Message>::decode(notice.as_slice()).unwrap(),
        said
    );
}

/// A distill refused because its source moved is recorded on its run, and the run's watch says what the run said and then ends with that refusal.
#[tokio::test(flavor = "multi_thread")]
async fn a_stale_source_is_recorded_as_the_refusal_that_ends_the_runs_watch() {
    let f = crate::server::tests::fixture();
    answered_run(&f, SESSION_ID).await;
    let moved = ApiError::Refused(ApiRefusal::of(&v1::LibraryDistillSourceMoved {
        reference: "demo#fragments/x".to_string(),
    }));
    f.api
        .record_outcome(&run_text(SESSION_ID), Err(moved))
        .await
        .unwrap();
    let (end, _) = recorded(&f, SESSION_ID).await.expect("DistillWritten");
    let end = <v1::RunEnd as prost::Message>::decode(end.as_slice()).unwrap();
    assert_eq!(end.code, "library-application-distill-source-moved");
    assert_eq!(end.exit, i32::from(Exit::REFUSED.code(false)));
    // The run itself ended well; its watch ends as the write was refused,
    // after the notices it had said.
    reported(&f, SESSION_ID, &["before"], None).await;
    f.catch_up().await;
    let events = watched_distill(&f, SESSION_ID).await;
    let ended = events.last().expect("an end");
    let Some(v1::run_event::Event::End(ended)) = &ended.event else {
        panic!("an end: {events:?}");
    };
    assert_eq!(ended.code, "library-application-distill-source-moved");
    assert!(
        matches!(&events[0].event, Some(v1::run_event::Event::Notice(n)) if n.code == "before"),
        "what the run said comes first: {events:?}"
    );
}

/// The watch of a written distill says the write's notices, then ends as the run itself ended.
#[tokio::test(flavor = "multi_thread")]
async fn a_written_distills_watch_says_its_notices_then_ends_as_the_run_did() {
    let f = crate::server::tests::fixture();
    answered_run(&f, SESSION_ID).await;
    let said = v1::Notice {
        text: "distilled".to_string(),
        ..v1::Notice::default()
    };
    f.api
        .record_outcome(&run_text(SESSION_ID), Ok(vec![said.clone()]))
        .await
        .unwrap();
    reported(&f, SESSION_ID, &[], None).await;
    f.catch_up().await;
    let events = watched_distill(&f, SESSION_ID).await;
    let kinds: Vec<_> = events.iter().map(|e| e.event.clone()).collect();
    assert!(
        kinds.contains(&Some(v1::run_event::Event::Notice(said))),
        "the write's notice: {events:?}"
    );
    let Some(v1::run_event::Event::End(end)) = &events.last().unwrap().event else {
        panic!("an end");
    };
    assert_eq!(end.exit, 0, "then the run's own end");
}

/// A distill whose run failed ends its watch at once as a failed distill with the run's exit, without waiting for a write outcome that will never come.
#[tokio::test(flavor = "multi_thread")]
async fn a_distill_run_that_failed_ends_as_a_failed_distill_without_waiting() {
    let f = crate::server::tests::fixture();
    answered_run(&f, SESSION_ID).await;
    let failed = match event_end(32, "run-application-engine-failed").event {
        Some(v1::run_event::Event::End(end)) => end,
        _ => unreachable!(),
    };
    reported(&f, SESSION_ID, &[], Some(failed)).await;
    let events = watched_distill(&f, SESSION_ID).await;
    let [only] = events.as_slice() else {
        panic!("one end: {events:?}");
    };
    let Some(v1::run_event::Event::End(end)) = &only.event else {
        panic!("an end");
    };
    assert_eq!(end.code, "library-application-distill-failed");
    assert_eq!(end.exit, 32);
}

/// A distill's watch parks on the stream, no thread and no poll, once its run
/// reported its end, until the policy records what the answer came to: forced,
/// the outcome recorded only once the watch is seen parked on the board.
#[tokio::test(flavor = "multi_thread")]
async fn a_distills_watch_parks_on_its_stream_until_the_outcome_is_recorded() {
    let f = crate::server::tests::fixture();
    answered_run(&f, SESSION_ID).await;
    reported(&f, SESSION_ID, &["before"], None).await;
    let mut watch = crate::RunStream::of(
        Arc::clone(&f.world),
        Arc::clone(&f.world) as _,
        &run_text(SESSION_ID),
        0,
    );
    let first = watch
        .next_event()
        .await
        .unwrap()
        .expect("what the run said");
    assert!(matches!(first.event, Some(v1::run_event::Event::Notice(_))));
    let reply = watch.next_event().await.unwrap().expect("its reply");
    assert!(matches!(reply.event, Some(v1::run_event::Event::Reply(_))));
    let ending = tokio::spawn(async move { (watch.next_event().await, watch) });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!ending.is_finished(), "the end is held for the outcome");
    f.api
        .record_outcome(&run_text(SESSION_ID), Ok(vec![notice_of("distilled")]))
        .await
        .unwrap();
    f.catch_up().await;
    let (told, mut watch) = tokio::time::timeout(std::time::Duration::from_secs(5), ending)
        .await
        .expect("the outcome wakes the watch")
        .unwrap();
    assert!(
        matches!(told.unwrap().expect("its notice").event, Some(v1::run_event::Event::Notice(n)) if n.text == "distilled")
    );
    let end = watch.next_event().await.unwrap().expect("then its end");
    assert!(matches!(end.event, Some(v1::run_event::Event::End(_))));
    assert!(
        watch.next_event().await.unwrap().is_none(),
        "and nothing after it"
    );
}

/// What the distill-run stream of `request_id` holds, in events.
async fn distill_handed(f: &crate::server::tests::Fixture, request_id: &str) -> usize {
    use run_ports::Edge as _;
    let cover = angzarr_embedded::v1::Cover {
        aggregate: distill_runs::DISTILL_RUN_DOMAIN.to_string(),
        root: Some(distill_runs::distill_run_root(request_id)),
        edition: None,
    };
    f.world.events(&cover, 0).await.unwrap().len()
}

/// Rule 6, D28 (owner ruling 2026-12-05): the distiller's launch is recorded on
/// its request id's own stream before it is made, once, so a client's resend
/// (or a daemon that restarts) launches no second one; another request is its
/// own.
#[tokio::test]
async fn a_distill_is_handed_once_per_request_id() {
    let f = crate::server::tests::fixture();
    let first = f.api.hand_distill("r-1").await.unwrap();
    assert!(
        first.is_some(),
        "the first recording is the right to launch"
    );
    assert_eq!(distill_handed(&f, "r-1").await, 1);
    assert!(
        f.api.hand_distill("r-1").await.unwrap().is_none(),
        "a resend is a DUPLICATE and launches nothing"
    );
    assert_eq!(distill_handed(&f, "r-1").await, 1, "recorded once");
    assert!(f.api.hand_distill("r-2").await.unwrap().is_some());
}

/// The base a write is judged fresh against is the file's own content id when it is there,
/// and none when the plan found no file (its etag then names the absence, not an id).
#[test]
fn test_a_distills_base_is_the_forms_own_id_or_none_when_it_was_not_there() {
    let path = "content/fragments/rules.distilled.md";
    assert_eq!(base_oid_of("abc123", path), "abc123");
    let absent = library_tree::etag_of(&[library_tree::DirtyPath {
        path: path.to_string(),
        oid: String::new(),
    }]);
    assert_eq!(base_oid_of(&absent, path), "");
}
