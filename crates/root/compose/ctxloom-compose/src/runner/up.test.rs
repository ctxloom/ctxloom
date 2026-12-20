//! A runner's records go up under the keys the daemon's recorder writes them
//! with, on the stream each belongs to: whichever hosts a child, each fact of
//! it is recorded once, and a resend is a DUPLICATE.

use angzarr_embedded::v1::{ReferenceBook, Uuid};
use daemon_proto::runner::{OwnStream, RecordRequest};
use runner_core::Written;
use runs_application::{Identity, Observation, RunnerFact};

use super::record_of;

const RUN: &str = "0b6c2f1e-6b0d-5a43-9e0f-2d1f4c3b2a10";
const SESSION: &str = "7f3e9d2c-1a4b-4c5d-8e6f-0a1b2c3d4e5f";

fn uuid(text: &str) -> Uuid {
    Uuid {
        value: uuid::Uuid::parse_str(text)
            .unwrap()
            .as_bytes()
            .to_vec()
            .into(),
    }
}

fn who() -> Identity {
    Identity {
        run: uuid(RUN),
        session: uuid(SESSION),
        incarnation: 1,
        harp: "brisk-copper-moth".to_string(),
        depth: 1,
    }
}

fn completed() -> Written {
    Written::Runner(RunnerFact::TurnConcluded(runs::RecordTurnConcluded {
        turn: 0,
        message_ids: vec!["m-1".to_string(), "m-2".to_string()],
        outcome: runs::RecordTurnConcludedOutcome::Completed(runs::RecordTurnConcludedCompleted {
            native_key: "S1".to_string(),
            answer: String::new(),
        }),
    }))
}

fn bound() -> Written {
    Written::Runner(RunnerFact::EngineSessionBound(
        sessions::BindEngineSession {
            native_id: "S1".to_string(),
            transcript_path: "/t/S1.jsonl".to_string(),
            engine_version: None,
        },
    ))
}

fn fed() -> Written {
    Written::Fed(runs::RecordTurnFed {
        turn: 9,
        message_ids: vec!["m-1".to_string()],
    })
}

fn held_lost() -> Written {
    held_lost_by(0)
}

fn held_lost_by(ordinal: u32) -> Written {
    Written::Unhanded(
        runs::RecordFeedRefused {
            turn: 9,
            message_ids: vec!["m-1".to_string()],
            held_lost: true,
        },
        ordinal,
    )
}

fn cleared() -> Written {
    Written::Observed(Observation::Cleared(runs::RecordConversationCleared {
        native_session: "S2".to_string(),
        trigger: "clear".to_string(),
        ..Default::default()
    }))
}

/// The fact a book records, and its key.
fn fact_of(book: &ReferenceBook) -> (String, Vec<u8>, String) {
    let page = book.page.clone().expect("a fact page");
    let Some(angzarr_embedded::v1::fact_page::Provenance::External(origin)) = page.provenance
    else {
        panic!("a fact book: {book:?}")
    };
    let payload = page.payload.expect("a payload");
    (payload.type_url, payload.value.to_vec(), origin.external_id)
}

/// The book the daemon's recorder writes `written` as.
fn daemon_book(written: &Written) -> ReferenceBook {
    match written {
        Written::Runner(fact) => fact.book(&who()),
        Written::Observed(observation) => observation.book(&who().session, &who().run),
        Written::Fed(fed) => {
            runs_application::turn_fed_book(&who().run, fed.turn, &fed.message_ids)
        }
        Written::Unhanded(lost, ordinal) => {
            runs_application::held_lost_book(&who().run, lost.turn, &lost.message_ids, *ordinal)
        }
    }
}

fn sent(request: &RecordRequest) -> Option<(String, Vec<u8>, String)> {
    let fact = request.fact.clone()?;
    Some((fact.type_url, fact.value, request.fact_id.clone()))
}

/// A turn's completion goes up on the run's own stream, keyed by the run and the turn's first message, as the daemon keys it.
#[test]
fn a_turns_completion_is_recorded_on_the_run_keyed_by_its_first_message() {
    let request = record_of(&completed(), &who());
    assert_eq!(request.stream(), OwnStream::Run);
    assert_eq!(request.fact_id, format!("turn:{RUN}:m-1:concluded"));
    assert_eq!(
        request.fact.map(|f| f.type_url),
        Some(runs_application::message_url::<runs::RecordTurnConcluded>())
    );
}

/// An engine's bind names the session's conversation, so it goes up on the session's stream, keyed by the session and the native id.
#[test]
fn an_engine_bind_is_recorded_on_the_session_keyed_by_its_native_id() {
    let request = record_of(&bound(), &who());
    assert_eq!(request.stream(), OwnStream::Session);
    assert_eq!(request.fact_id, format!("bind:{SESSION}:S1"));
}

/// What the runner fed goes up on the run under the fed key of the turn's page and its messages, so a refeed after a runner restart is a duplicate.
#[test]
fn a_fed_record_is_keyed_by_the_queueing_page_and_its_messages() {
    let request = record_of(&fed(), &who());
    assert_eq!(request.stream(), OwnStream::Run);
    assert_eq!(
        request.fact_id,
        runs::turn_fed_key(RUN, 9, &["m-1".to_string()])
    );
}

/// A clear the engine made is an observation of the run: it goes up on the run's stream.
#[test]
fn a_clear_observed_is_recorded_on_the_run() {
    let request = record_of(&cleared(), &who());
    assert_eq!(request.stream(), OwnStream::Run);
    assert!(!request.fact_id.is_empty(), "a keyed clear");
}

/// Every record a runner sends up is the fact and key the daemon's own recorder writes for it, so moving a child under a runner records nothing twice and nothing new.
#[test]
fn every_record_goes_up_as_the_daemons_recorder_writes_it() {
    for written in [completed(), bound(), fed(), held_lost(), cleared()] {
        let request = record_of(&written, &who());
        assert_eq!(
            sent(&request),
            Some(fact_of(&daemon_book(&written))),
            "{written:?}"
        );
    }
}

// ------------------------------------------------- the run client's wire

use run_control::frontend::{Fed, Taken};

use super::{fed_of, hello_of, took_of};

/// A feed down the wire becomes the sequence, id and text the client posts.
#[test]
fn a_wire_feed_is_read_as_its_sequence_id_and_text() {
    let feed = daemon_proto::runner::Feed {
        message_id: "m-1".to_string(),
        text: "hello".to_string(),
        sequence: 7,
        ..Default::default()
    };
    assert_eq!(
        fed_of(&feed),
        Fed {
            sequence: 7,
            message_id: "m-1".to_string(),
            text: "hello".to_string(),
            delivery: sessions::Delivery::Wake,
        }
    );
}

/// The delivery a feed carries reaches the client's poster: a steer, an urgent
/// and an interrupt stay what the daemon recorded, a feed naming none is a wake.
#[test]
fn a_wire_feed_keeps_the_delivery_the_daemon_recorded() {
    use daemon_proto::ctxloom::r#type::v1::Delivery as Wire;
    for (wire, expected) in [
        (Wire::Unspecified, sessions::Delivery::Wake),
        (Wire::Wake, sessions::Delivery::Wake),
        (Wire::Steer, sessions::Delivery::Steer),
        (Wire::Urgent, sessions::Delivery::Urgent),
        (Wire::Interrupt, sessions::Delivery::Interrupt),
    ] {
        let feed = daemon_proto::runner::Feed {
            delivery: wire as i32,
            ..Default::default()
        };
        assert_eq!(fed_of(&feed).delivery, expected, "{wire:?}");
    }
}

/// The attach names the session and carries where the client resumes, so the daemon feeds only what came after.
#[test]
fn the_hello_carries_the_session_and_resume_after() {
    let hello = hello_of("amber-quiet-heron", 12);
    assert_eq!(hello.session, "amber-quiet-heron");
    assert_eq!(hello.resume_after, 12);
}

/// Each answer is keyed by the message id: posted and already-handled feeds are Took, a refused post is Refused with its reason.
#[test]
fn an_answer_is_took_for_posted_and_already_and_refused_otherwise() {
    use daemon_proto::runner::{turn_request::Kind, Queued};
    let kind = |taken| took_of("m-1", &taken).kind.expect("a kind");
    assert!(matches!(
        kind(Taken::Posted),
        Kind::Took(t) if t.message_id == "m-1" && t.queued() == Queued::Written
    ));
    assert!(matches!(
        kind(Taken::Already),
        Kind::Took(t) if t.queued() == Queued::Already
    ));
    assert!(matches!(
        kind(Taken::Refused { why: "gone".to_string() }),
        Kind::Refused(r) if r.message_id == "m-1" && r.why == "gone"
    ));
}

/// The record an engine exit holding messages goes up under is keyed by the exit's ordinal, counted
/// down from the top of the attempt range, as these literals say (not through the constant): the
/// first exit's key ends in 4294967295, the second's in 4294967294, so a second exit holding the same
/// message is not answered DUPLICATE and the message is not silently lost.
#[test]
fn an_engine_exit_holding_messages_goes_up_under_a_key_of_its_ordinal() {
    let run = uuid::Uuid::from_bytes(*who().run.value.first_chunk::<16>().unwrap())
        .hyphenated()
        .to_string();
    let key = |ordinal| record_of(&held_lost_by(ordinal), &who()).fact_id;
    assert_eq!(key(0), format!("refused:{run}:9:m-1:1:4294967295"));
    assert_eq!(key(1), format!("refused:{run}:9:m-1:1:4294967294"));
}
