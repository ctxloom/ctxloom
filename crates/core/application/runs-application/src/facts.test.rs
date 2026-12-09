//! The inbound fact port (plan 4.2, 4.3). RED (S5): stubs.

use std::sync::Arc;

use run_ports::Edge;

use angzarr_embedded::v1::{DeliveryOutcome, Uuid};
use angzarr_embedded::Answered;

use crate::fakes::{uuid, World, SESSION_ME};
use crate::{turn_fed_book, Facts, Identity, ModelFact, Recorded, RunnerFact};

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

// NEW-DESIGN (D28 S-b): a turn of the session's messages is keyed by them,
// `turn:<run>:<first message id>:<phase>`, so the delivery's redelivery and
// the driver's are DUPLICATE whatever number the turn carries.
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

// NEW-DESIGN (plan 4.3 table): the external_id is derived from the fact's
// cause, never from a counter, so a retry after any crash rebuilds the same id.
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

// NEW-DESIGN (plan 4.3: `exit:<run>`, one terminal; `attach` is this plan's
// addition, review question 9).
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

// Owner ruling 2026-11-08: the launcher's start of a runner is keyed by the
// run alone, `started:<run>`, and is on the run's stream.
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

// NEW-DESIGN, owner ruling 2026-11-04 (S5 review item 8; plan 4.3 table
// `bind:<session>:<native_id>`): the engine session bind is an AgentFact on the
// caller's own session. The hook-cli `session-bind` hook reaches it through
// the sessions use case, whose book is `sessions::bind_book` (hook-cli's own
// code needs no change; its tests stay as they are).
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

// NEW-DESIGN, owner ruling 2026-11-04 (item 16): a claim's external id is
// derived by the RUNNER side from the run and turn (and, for a progress report,
// the ordinal it stamps), never from a counter the model supplies, and it
// addresses the caller's own run.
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

// NEW-DESIGN (plan 4.2 narrowness 3): a fact may address only the caller's own
// run, or its own session: the stream is chosen by the
// variant and the identity, never by the payload.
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

// NEW-DESIGN (plan 4.2 narrowness 1 and 4): the book is a Fact body, with its
// origin, and never a Command body.
#[test]
fn a_fact_is_sent_as_a_fact_body_with_its_external_id() {
    use angzarr_embedded::v1::command_page::Body;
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
        assert!(matches!(page.body, Some(Body::Fact(_))), "{url}");
        let Some(Body::Fact(fact)) = page.body else {
            unreachable!("asserted a fact above")
        };
        assert_eq!(fact.origin.expect("an origin").external_id, external_id);
    }
}

// PORTED-FROM-GO: S5 plan red test "a fact on the caller's own run is APPLIED,
// and the same fact again is DUPLICATE" (Go: facts are journaled once by id,
// internal/core/coord/facts.go).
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

// NEW-DESIGN: a session fact (the bind) lands on the caller's session stream,
// not its run's.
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

// PORTED-FROM-GO: S5 plan red test "a fact at the race cap is PARKED, and the
// client stops retrying it" (spec DeliveryOutcome PARKED; plan 4.3 "At the
// cap (D13)"): the fact loses every race, the answer is Parked, nothing is
// persisted, and the port asked the kernel exactly once.
#[tokio::test]
async fn a_fact_at_the_race_cap_is_parked_and_asked_once() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    let before = world.edge.pages(&who.run_cover()).await.len();
    world.edge.lose_every_race();
    let served = world.edge.served();
    assert_eq!(
        facts.record(who, turn_started(1)).await,
        Ok(Recorded::Parked)
    );
    assert_eq!(world.edge.served(), served + 1, "no retry of a parked fact");
    assert_eq!(world.edge.pages(&who.run_cover()).await.len(), before);
}

// NEW-DESIGN, owner ruling 2026-11-04 (S5 review Q5, keep + re-pin to
// angzarr-embedded ffc58aa, which contains 7873207: "a fact answered with a
// rejection is dead-lettered"). The kernel, not this crate, dead-letters a fact
// it cannot take: the answer is `Parked`, nothing is persisted on the stream,
// and the kernel's own letter about the run's stream is readable from the
// store (`DeadLetterStore`). A markup `#[handles_fact]` cannot return a
// rejection, so the case is provoked the way it can happen, a write that loses
// every race; the kernel treats a bare handler's rejection the same way.
// Replaces the earlier test that expected `Err(Refused)` and a `DeadLetters` port.
#[tokio::test]
async fn a_fact_the_kernel_dead_letters_is_parked_and_its_letter_is_in_the_store() {
    let world = World::new().await;
    let facts = Facts::new(Arc::clone(&world.edge));
    let who = &world.me.identity;
    assert!(world.edge.dead_letters(&who.run_cover()).await.is_empty());
    world.edge.lose_every_race();
    assert_eq!(
        facts.record(who, turn_started(1)).await,
        Ok(Recorded::Parked)
    );
    let letters = world.edge.dead_letters(&who.run_cover()).await;
    assert_eq!(letters.len(), 1, "the kernel's own dead letter");
    assert_eq!(letters[0].stream, who.run_cover());
}

// NEW-DESIGN, owner ruling 2026-11-04 (item 16): claims are facts the model
// makes, applied once and then DUPLICATE, on the run's stream. They are
// advisory: the run does not end.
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

// NEW-DESIGN, owner ruling 2026-11-04 (item 16, totality): every AgentFact
// applies in every state of the run and its session, and is never refused,
// errored or parked: live, a turn in flight, a stop ordered, ended. A fact
// that has nothing to do records nothing.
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

// NEW-DESIGN: the answer maps the spec's two delivery outcomes and no others;
// a fact the kernel dead-letters is not an outcome but a failure
// (`ANGZARR_REASON_FACT_DEAD_LETTERED`), which `record` answers `Parked`.
#[test]
fn recorded_is_the_specs_delivery_outcome() {
    let answered = |delivery| Answered {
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

// Step 1b-ii: the launcher is the core's own, not the agent's runner, so the
// launch that never started is a fact of its own kind: recorded on the run it
// was for through the unexposed path, keyed by the run (once), and it ends the
// run with the cause the aggregate gives a failed launch.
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

// U5: a frontend reports a launch it never started with the same book the
// core's own launcher records it with, so the two are one fact.
#[tokio::test]
async fn a_launch_failed_book_is_the_one_the_core_records() {
    use angzarr_embedded::v1::command_page::Body;
    let world = World::new().await;
    let who = &world.me.identity;
    let book = crate::launch_failed_book(&who.run, true, "no claude");
    assert_eq!(book.cover, Some(who.run_cover()));
    let Some(Body::Fact(fact)) = book.page.clone().and_then(|page| page.body) else {
        panic!("a fact body")
    };
    let run = uuid::Uuid::from_slice(&who.run.value).unwrap().hyphenated();
    assert_eq!(
        fact.origin.expect("an origin").external_id,
        format!("launch-failed:{run}")
    );
    assert!(world.edge.handle(book).await.is_ok());
    let facts = Facts::new(Arc::clone(&world.edge));
    assert_eq!(
        facts.launch_failed(&who.run, true, "no claude").await,
        Ok(Recorded::Duplicate)
    );
}

// Hook capture: the runner's observation lands on its own session's stream,
// once; the model's credential cannot record one and nothing is sent.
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
    let before = world.edge.pages(&who.session_cover()).await.len();
    assert_eq!(
        facts.observe(who, &observation).await,
        Ok(Recorded::Applied)
    );
    assert_eq!(
        world.edge.pages(&who.session_cover()).await.len(),
        before + 1
    );
    assert_eq!(
        facts.observe(who, &observation).await,
        Ok(Recorded::Duplicate)
    );
    assert_eq!(
        world.edge.pages(&who.session_cover()).await.len(),
        before + 1
    );
}

// Rule 6 (owner 2026-12-05): the daemon's record that a turn was fed is a fact
// on the run's stream, keyed by the range it covers.
#[test]
fn a_turn_fed_is_a_fact_on_the_runs_stream_keyed_by_its_range() {
    use angzarr_embedded::v1::command_page;
    let run = identity().run;
    let book = turn_fed_book(&run, 3, &["m-1".to_string(), "m-2".to_string()]);
    let cover = book.cover.unwrap();
    assert_eq!(
        (cover.domain.as_str(), cover.root),
        (runs::RUN_DOMAIN, Some(run))
    );
    let Some(command_page::Body::Fact(fact)) = book.page.unwrap().body else {
        panic!("a fact");
    };
    assert_eq!(
        fact.origin.unwrap().external_id,
        format!("fed:{RUN}:3:m-1:2")
    );
    assert!(fact.payload.unwrap().type_url.ends_with("RecordTurnFed"));
}

// A runner's record that a message was fed is the daemon's own book, through
// the unexposed path: recorded once, and a resend of it is the same fact.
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

// A credential's record is one fact on the run's stream, keyed by its kind: a
// second issue of a kind is the same key.
#[test]
fn a_credential_is_recorded_as_a_fact_keyed_by_run_and_kind() {
    use angzarr_embedded::v1::command_page::Body;
    let run = uuid(RUN_TEXT);
    let key_of = |kind| {
        let book = crate::credential_book(&run, kind, &[7; 32]);
        assert_eq!(book.cover.as_ref().unwrap().domain, runs::RUN_DOMAIN);
        match book.page.unwrap().body.unwrap() {
            Body::Fact(fact) => fact.origin.unwrap().external_id,
            Body::Command(_) => panic!("a fact"),
        }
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
