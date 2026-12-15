//! The inbound fact port (plan 4.2, 4.3). RED (S5): stubs.

use std::sync::Arc;

use run_ports::Edge;

use angzarr_embedded::v1::{DeliveryOutcome, Uuid};
use angzarr_embedded::Answered;

use crate::fakes::{uuid, World, SESSION_ME};
use crate::{turn_fed_book, AppError, Facts, Identity, ModelFact, Recorded, RunnerFact};

fn identity() -> Identity {
    Identity {
        run: Uuid::from_bytes(
            *uuid::Uuid::parse_str("a1a1a1a1-0000-5000-8000-000000000001")
                .unwrap()
                .as_bytes(),
        ),
        session: uuid(SESSION_ME),
        incarnation: 1,
        harp: "amber-swift-owl".to_string(),
        depth: 0,
    }
}

const RUN: &str = "a1a1a1a1-0000-5000-8000-000000000001";

fn turn_started(turn: u64) -> RunnerFact {
    RunnerFact::TurnStarted(runs::RecordTurnStarted {
        turn,
        message_ids: Vec::new(),
    })
}

fn exited() -> RunnerFact {
    RunnerFact::RunExited(runs::RecordRunExited {
        code: 0,
        signal: 0,
        diagnosis: Default::default(),
    })
}

fn bound(native_id: &str) -> RunnerFact {
    RunnerFact::EngineSessionBound(sessions::BindEngineSession {
        native_id: native_id.to_string(),
        transcript_path: "/t".to_string(),
        engine_version: None,
    })
}

/// A turn of session messages is keyed by its first message id and phase whatever turn number it
/// carries, so redelivery and the driver's copy are DUPLICATE.
#[test]
fn a_turn_of_messages_is_identified_by_its_first_message() {
    let who = identity();
    let ids = vec!["m1".to_string(), "m2".to_string()];
    let started = RunnerFact::TurnStarted(runs::RecordTurnStarted {
        turn: 4,
        message_ids: ids.clone(),
    });
    let completed = RunnerFact::TurnCompleted(runs::RecordTurnCompleted {
        turn: 4,
        native_key: String::new(),
        exit_code: 0,
        message_ids: ids.clone(),
        answer: String::new(),
    });
    let failed = RunnerFact::TurnFailed(runs::RecordTurnFailed {
        turn: 9,
        class: runs::TurnFailureClass::Interrupted,
        detail: String::new(),
        message_ids: ids,
    });
    assert_eq!(started.external_id(&who), format!("turn:{RUN}:m1:started"));
    assert_eq!(
        completed.external_id(&who),
        format!("turn:{RUN}:m1:completed")
    );
    assert_eq!(failed.external_id(&who), format!("turn:{RUN}:m1:failed"));
}

/// A turn fact's external id is derived from the run, turn and phase, never a counter, so a retry
/// after any crash rebuilds the same id.
#[test]
fn turn_facts_are_identified_by_run_and_turn() {
    let who = identity();
    let completed = RunnerFact::TurnCompleted(runs::RecordTurnCompleted {
        turn: 4,
        native_key: String::new(),
        exit_code: 0,
        message_ids: Vec::new(),
        answer: String::new(),
    });
    let failed = RunnerFact::TurnFailed(runs::RecordTurnFailed {
        turn: 4,
        class: runs::TurnFailureClass::EngineError,
        detail: String::new(),
        message_ids: Vec::new(),
    });
    assert_eq!(
        turn_started(4).external_id(&who),
        format!("turn:{RUN}:4:started")
    );
    assert_eq!(
        completed.external_id(&who),
        format!("turn:{RUN}:4:completed")
    );
    assert_eq!(failed.external_id(&who), format!("turn:{RUN}:4:failed"));
}

/// A run's exit is keyed by the run alone (one terminal) and a runner attach by the run and runner
/// id.
#[test]
fn the_exit_and_the_attach_are_identified_by_the_run() {
    let who = identity();
    assert_eq!(exited().external_id(&who), format!("exit:{RUN}"));
    let attached = RunnerFact::RunnerAttached(runs::RecordRunnerAttached {
        runner_id: "r1".to_string(),
        protocol: "v1".to_string(),
    });
    assert_eq!(attached.external_id(&who), format!("attach:{RUN}:r1"));
}

/// The launcher's start of a runner is keyed by the run alone and addressed to the run's stream.
#[test]
fn the_runner_start_is_identified_by_the_run() {
    let who = identity();
    let started = RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
        runtime: "claude-code".to_string(),
        workspace: "/w".to_string(),
        pid: 7,
    });
    assert_eq!(started.external_id(&who), format!("started:{RUN}"));
    assert_eq!(started.cover(&who), who.run_cover());
}

/// An engine session bind is keyed by session and native id and lands on the caller's own session
/// stream, not the run's.
#[test]
fn the_engine_session_bind_is_identified_by_session_and_native_id() {
    let who = identity();
    let bound = RunnerFact::EngineSessionBound(sessions::BindEngineSession {
        native_id: "native-1".to_string(),
        transcript_path: "/t".to_string(),
        engine_version: None,
    });
    assert_eq!(
        bound.external_id(&who),
        format!("bind:{SESSION_ME}:native-1")
    );
    assert_eq!(bound.cover(&who), who.session_cover());
}

/// A model's claim gets its external id from the run, turn and stamped ordinal, never a counter the
/// model supplies, and addresses its own run.
#[test]
fn claims_are_identified_by_run_and_turn() {
    let who = identity();
    let summary = ModelFact::SummaryReported(runs::RecordSummaryReported {
        turn: 3,
        ordinal: 2,
        scope: "progress".to_string(),
        text_ref: "t".to_string(),
    });
    let done = ModelFact::FinalReported(runs::RecordFinalReported {
        turn: 3,
        text_ref: "t".to_string(),
    });
    assert_eq!(summary.external_id(&who), format!("report:{RUN}:3:2"));
    assert_eq!(done.external_id(&who), format!("final:{RUN}:3"));
    assert_eq!(summary.cover(&who), who.run_cover());
    assert_eq!(done.cover(&who), who.run_cover());
}

/// The stream a fact lands on is chosen by its variant and the caller's identity, never by the
/// payload, so it is always the caller's own run or session.
#[test]
fn a_fact_addresses_only_the_callers_own_run_or_session() {
    let who = identity();
    let covers = RunnerFact::samples()
        .iter()
        .map(|f| (f.type_url(), f.cover(&who)))
        .chain(
            ModelFact::samples()
                .iter()
                .map(|f| (f.type_url(), f.cover(&who))),
        )
        .collect::<Vec<_>>();
    for (url, cover) in covers {
        assert!(
            cover == who.run_cover() || cover == who.session_cover(),
            "{url} addresses {cover:?}"
        );
    }
    assert_eq!(turn_started(1).cover(&who), who.run_cover());
    assert_eq!(bound("n").cover(&who), who.session_cover());
}

/// Every fact is sent as a Fact body carrying its origin external id, never as a Command body.
#[test]
fn a_fact_is_sent_as_a_fact_body_with_its_external_id() {
    let who = identity();
    let books = RunnerFact::samples()
        .iter()
        .map(|f| (f.type_url(), f.book(&who), f.external_id(&who)))
        .chain(
            ModelFact::samples()
                .iter()
                .map(|f| (f.type_url(), f.book(&who), f.external_id(&who))),
        )
        .collect::<Vec<_>>();
    for (url, book, external_id) in books {
        let page = book.page.expect("a page");
        assert!(
            matches!(
                page.provenance,
                Some(angzarr_embedded::v1::fact_page::Provenance::External(_))
            ),
            "{url}"
        );
        assert_eq!(crate::fakes::origin_of(&page).external_id, external_id);
    }
}

/// Recording a fact on the caller's own run applies it once; the same fact again answers DUPLICATE
/// and appends nothing.
#[tokio::test]
async fn a_fact_on_the_callers_own_run_is_applied_and_again_is_duplicate() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    assert_eq!(facts.record(who, exited()).await, Ok(Recorded::Applied));
    let before = world.edge.pages(&who.run_cover()).await.len();
    assert_eq!(facts.record(who, exited()).await, Ok(Recorded::Duplicate));
    assert_eq!(world.edge.pages(&who.run_cover()).await.len(), before);
}

/// A session-scoped fact adds one page to the caller's session stream and none to its run stream.
#[tokio::test]
async fn a_session_fact_lands_on_the_callers_session_and_not_its_run() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    let session_before = world.edge.pages(&who.session_cover()).await.len();
    let run_before = world.edge.pages(&who.run_cover()).await.len();
    assert_eq!(facts.record(who, bound("n1")).await, Ok(Recorded::Applied));
    assert_eq!(
        world.edge.pages(&who.session_cover()).await.len(),
        session_before + 1
    );
    assert_eq!(world.edge.pages(&who.run_cover()).await.len(), run_before);
}

/// A fact that loses every write race is answered a failure after exactly one kernel call, persists
/// nothing and leaves no dead letter: angzarr no longer dead-letters a client's fact (decision
/// 14.120: it is answered and its sender resends), so the sender's hold keeps it for a retry.
#[tokio::test]
async fn a_fact_at_the_race_cap_is_a_failure_the_sender_holds_and_nothing_is_kept() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    let before = world.edge.pages(&who.run_cover()).await.len();
    world.edge.lose_every_race();
    let answered = facts.record(who, turn_started(1)).await;
    let Err(AppError::Failed { reason }) = answered else {
        panic!("a failure the sender retries: {answered:?}");
    };
    assert!(reason.contains("RETRY_CAP_EXHAUSTED"), "{reason}");
    assert_eq!(world.edge.pages(&who.run_cover()).await.len(), before);
    assert!(
        world.edge.dead_letters(&who.run_cover()).await.is_empty(),
        "the kernel keeps no letter for a client's fact"
    );
}

/// Model claims (summary and final) are applied once then DUPLICATE on the run's stream, and are
/// advisory: the run does not end.
#[tokio::test]
async fn a_claim_is_recorded_and_ends_nothing() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    let claims = [
        ModelFact::SummaryReported(runs::RecordSummaryReported {
            turn: 1,
            ordinal: 0,
            scope: "progress".to_string(),
            text_ref: "t:1".to_string(),
        }),
        ModelFact::FinalReported(runs::RecordFinalReported {
            turn: 1,
            text_ref: "t:final".to_string(),
        }),
    ];
    for claim in claims {
        assert_eq!(
            facts.record(who, claim.clone()).await,
            Ok(Recorded::Applied)
        );
        assert_eq!(facts.record(who, claim).await, Ok(Recorded::Duplicate));
    }
    let pages = world.edge.events(&who.run_cover(), 0).await.unwrap();
    let ended = pages.iter().any(|page| match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
            any.type_url.ends_with(".RunEnded")
        }
        _ => false,
    });
    assert!(!ended, "the run is still live");
}

/// Every agent fact is applied or DUPLICATE in every run state (live, turn in flight, stop
/// requested, ended), never refused or parked.
#[tokio::test]
async fn every_agent_fact_applies_in_every_state() {
    use crate::fakes::command_book;
    let states = ["live", "turn in flight", "stop requested", "ended"];
    for state in states {
        let world = World::new().await;
        let facts = Facts::new(Arc::clone(&world.edge));
        let me = &world.me;
        match state {
            "turn in flight" => {
                let queue = runs::QueueTurn {
                    session: String::new(),
                    prompt_ref: "p".to_string(),
                    resume: false,
                    message_ids: Vec::new(),
                    delivery: runs::TurnDelivery::Wake,
                    requester: None,
                };
                world
                    .edge
                    .handle(command_book(me.identity.run_cover(), queue))
                    .await
                    .unwrap();
            }
            "stop requested" => {
                let stop = runs::RequestStop {
                    reason: "x".to_string(),
                    requester: None,
                    cause: String::new(),
                };
                world
                    .edge
                    .handle(command_book(me.identity.run_cover(), stop))
                    .await
                    .unwrap();
            }
            "ended" => world.end(me).await,
            _ => {}
        }
        let mut outcomes = Vec::new();
        for fact in RunnerFact::samples() {
            let url = fact.type_url();
            outcomes.push((url, facts.record(&me.identity, fact).await));
        }
        for fact in ModelFact::samples() {
            let url = fact.type_url();
            outcomes.push((url, facts.record(&me.identity, fact).await));
        }
        for (url, outcome) in outcomes {
            assert!(
                matches!(outcome, Ok(Recorded::Applied | Recorded::Duplicate)),
                "{url} in state {state}: {outcome:?}"
            );
        }
    }
}

/// The recorded answer maps the spec's Applied and Duplicate delivery outcomes and nothing else; an
/// unspecified outcome maps to none.
#[test]
fn recorded_is_the_specs_delivery_outcome() {
    let answered = |delivery| Answered::Accepted {
        events: None,
        delivery,
    };
    assert_eq!(
        Recorded::of(&answered(DeliveryOutcome::Applied)),
        Some(Recorded::Applied)
    );
    assert_eq!(
        Recorded::of(&answered(DeliveryOutcome::Duplicate)),
        Some(Recorded::Duplicate)
    );
    assert_eq!(Recorded::of(&answered(DeliveryOutcome::Unspecified)), None);
}

/// A launch that never started is recorded once on its run and ends it with the launch-failed cause
/// and detail; a redelivery is DUPLICATE.
#[tokio::test]
async fn a_launch_that_never_started_ends_the_run_once() {
    use angzarr_embedded::Payload;
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    assert_eq!(
        facts.launch_failed(&who.run, true, "no claude").await,
        Ok(Recorded::Applied)
    );
    let pages = world.edge.pages(&who.run_cover()).await;
    let ended: Vec<runs::RunEnded> = pages
        .iter()
        .filter_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                match runs::RunEvent::from_any(any) {
                    Ok(runs::RunEvent::RunEnded(ended)) => Some(ended),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].cause, runs::EndCause::LaunchFailed);
    assert_eq!(ended[0].detail, "no claude");
    // The same launch, redelivered, is the one fact.
    assert_eq!(
        facts.launch_failed(&who.run, true, "no claude").await,
        Ok(Recorded::Duplicate)
    );
    assert_eq!(world.edge.pages(&who.run_cover()).await.len(), pages.len());
}

/// A frontend's launch-failed book is the same keyed fact the core records, so reporting it twice
/// collapses into one.
#[tokio::test]
async fn a_launch_failed_book_is_the_one_the_core_records() {
    let world = World::new().await;
    let who = &world.me.identity;
    let book = crate::launch_failed_book(&who.run, true, "no claude");
    assert_eq!(book.cover, Some(who.run_cover()));
    let Some(fact) = book.page.clone() else {
        panic!("a fact body")
    };
    let run = uuid::Uuid::from_slice(&who.run.value).unwrap().hyphenated();
    assert_eq!(
        crate::fakes::origin_of(&fact).external_id.clone(),
        format!("launch-failed:{run}")
    );
    assert!(world.edge.record(book).await.is_ok());
    let facts = Facts::new(Arc::clone(&world.edge));
    assert_eq!(
        facts.launch_failed(&who.run, true, "no claude").await,
        Ok(Recorded::Duplicate)
    );
}

/// A runner's hook observation lands once on its own session's stream and a resend is DUPLICATE.
#[tokio::test]
async fn an_observation_lands_on_the_sessions_stream_once_and_only_for_the_runner() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    let observation = crate::observe(&surface_ports::HookEvent {
        event: "turn_start".to_string(),
        prompt_id: "p1".to_string(),
        prompt: "echo hi".to_string(),
        ..surface_ports::HookEvent::default()
    })
    .remove(0);
    let before = world.edge.pages(&who.run_cover()).await.len();
    assert_eq!(
        facts.observe(who, &observation).await,
        Ok(Recorded::Applied)
    );
    assert_eq!(world.edge.pages(&who.run_cover()).await.len(), before + 1);
    assert_eq!(
        facts.observe(who, &observation).await,
        Ok(Recorded::Duplicate)
    );
    assert_eq!(world.edge.pages(&who.run_cover()).await.len(), before + 1);
}

/// The record that a turn was fed is a fact on the run's stream keyed by the turn and the range of
/// messages it covers.
#[test]
fn a_turn_fed_is_a_fact_on_the_runs_stream_keyed_by_its_range() {
    let run = identity().run;
    let book = turn_fed_book(&run, 3, &["m-1".to_string(), "m-2".to_string()]);
    let cover = book.cover.unwrap();
    assert_eq!(
        (cover.aggregate.as_str(), cover.root),
        (runs::RUN_DOMAIN, Some(run))
    );
    let Some(fact) = book.page else {
        panic!("a fact");
    };
    assert_eq!(
        crate::fakes::origin_of(&fact).external_id.clone(),
        format!("fed:{RUN}:3:m-1:2")
    );
    assert!(fact.payload.unwrap().type_url.ends_with("RecordTurnFed"));
}

/// The daemon's own turn-fed record is applied once and a resend is the same fact, appending
/// nothing.
#[tokio::test]
async fn a_turn_fed_is_recorded_once_through_the_unexposed_path() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let run = &world.me.identity.run;
    let fed = ["m-1".to_string()];
    assert_eq!(facts.turn_fed(run, 3, &fed).await, Ok(Recorded::Applied));
    let pages = world.edge.pages(&world.me.identity.run_cover()).await.len();
    assert_eq!(facts.turn_fed(run, 3, &fed).await, Ok(Recorded::Duplicate));
    assert_eq!(
        world.edge.pages(&world.me.identity.run_cover()).await.len(),
        pages
    );
}

/// A credential's record is one fact on the run's stream keyed by run and kind, so a second issue
/// of a kind reuses the key.
#[test]
fn a_credential_is_recorded_as_a_fact_keyed_by_run_and_kind() {
    let run = uuid(RUN_TEXT);
    let key_of = |kind| {
        let book = crate::credential_book(&run, kind, &[7; 32]);
        assert_eq!(book.cover.as_ref().unwrap().aggregate, runs::RUN_DOMAIN);
        crate::fakes::origin_of(&book.page.unwrap())
            .external_id
            .clone()
    };
    assert_eq!(
        key_of(runs::CredentialKind::Bootstrap),
        format!("credential:{RUN_TEXT}:bootstrap")
    );
    assert_eq!(
        key_of(runs::CredentialKind::Attach),
        format!("credential:{RUN_TEXT}:attach")
    );
}

const RUN_TEXT: &str = "5f0c7a52-1111-5111-8111-000000000001";

/// The grant of an outage warning is a fact of the run's own stream, keyed by the run and the
/// attach: one attach's grant resent is the same fact, the next attach's is another.
#[test]
fn test_the_outage_warning_grant_is_keyed_by_run_and_attach_on_the_runs_stream() {
    use angzarr_embedded::v1::fact_page::Provenance;
    let run = identity().run;
    let key = |attach| {
        let book = crate::outage_warn_book(&run, attach);
        assert_eq!(book.cover.expect("a cover").aggregate, runs::RUN_DOMAIN);
        match book.page.expect("a page").provenance {
            Some(Provenance::External(origin)) => origin.external_id,
            other => panic!("not an external fact: {other:?}"),
        }
    };
    assert_eq!(key(2), format!("outage-warn:{RUN}:2"));
    assert_eq!(key(2), key(2));
    assert_ne!(key(2), key(3));
}

/// That the daemon is back is recorded on the run's stream, keyed by run and attach apart from the
/// grant's key: one attach's record resent is the same fact.
#[test]
fn test_the_outage_back_record_is_keyed_by_run_and_attach_on_the_runs_stream() {
    use angzarr_embedded::v1::fact_page::Provenance;
    let run = identity().run;
    let key = |attach| {
        let book = crate::outage_back_book(&run, attach);
        assert_eq!(book.cover.expect("a cover").aggregate, runs::RUN_DOMAIN);
        match book.page.expect("a page").provenance {
            Some(Provenance::External(origin)) => origin.external_id,
            other => panic!("not an external fact: {other:?}"),
        }
    };
    assert_eq!(key(2), format!("outage-back:{RUN}:2"));
    assert_eq!(key(2), key(2));
    assert_ne!(key(2), key(3));
}
