//! The wire types carry the names the kernel routes by, and the proto holds
//! the plan's one hard lint: nothing on any message is a cross-stream
//! position (S5, plan 6: "no watch carries or needs a position across
//! streams").

use super::v1;
use prost::{Message, Name};

/// Run messages carry their full package names as type URLs, which the fact allowlist matches on.
#[test]
fn the_wire_messages_are_named_by_their_full_names() {
    assert_eq!(v1::RunEnqueued::type_url(), "/ctxloom.runs.v1.RunEnqueued");
    assert_eq!(
        v1::RecordTurnStarted::type_url(),
        "/ctxloom.runs.v1.RecordTurnStarted"
    );
}

/// No field of any message in the runs proto is named like a store-wide or cross-stream position, since no watch carries or needs a position across streams.
#[test]
fn no_message_carries_a_cross_stream_position() {
    const SOURCES: [&str; 1] = [include_str!(
        "../../../../../proto/ctxloom/runs/v1/runs.proto"
    )];
    // `concat!` keeps the workspace scan's own banned names out of this file.
    const BANNED: [&str; 4] = [
        "global_sequence",
        concat!("store", "_position"),
        "offset",
        "cursor",
    ];
    for source in SOURCES {
        for line in source.lines() {
            let code = line.split("//").next().unwrap_or_default();
            for banned in BANNED {
                assert!(!code.contains(banned), "`{banned}` in `{}`", line.trim());
            }
        }
    }
}

/// The generated shared delivery, failure-class and session-reference types match the shared `type` proto's definitions.
#[test]
fn the_generated_shared_types_are_type_protos() {
    use crate::type_pin_support::{assert_matches_proto, assert_string_message_matches_proto};
    assert_matches_proto("Delivery", |number| {
        v1::TurnDelivery::try_from(number)
            .ok()
            .map(|d| d.as_str_name())
    });
    assert_matches_proto("TurnFailureClass", |number| {
        v1::TurnFailureClass::try_from(number)
            .ok()
            .map(|d| d.as_str_name())
    });
    let session = v1::Requester {
        project_id: "p".to_string(),
        session: "s".to_string(),
    };
    assert_string_message_matches_proto("SessionRef", &session.encode_to_vec());
}

/// A turn-queued event written when the runs package had its own delivery enum still decodes to the shared delivery.
#[test]
fn a_turn_queued_written_with_the_old_turn_delivery_decodes_to_the_shared_delivery() {
    // prompt_ref = "p", message_ids = ["m"], delivery = 4.
    let old = [0x0a, 0x01, b'p', 0x1a, 0x01, b'm', 0x20, 0x04];

    let event = v1::TurnQueued::decode(old.as_slice()).expect("decodes");

    assert_eq!(event.delivery(), v1::TurnDelivery::Interrupt);
}

/// A turn-failed event written with the runs package's own failure class still decodes to the shared class.
#[test]
fn a_turn_failed_written_with_the_old_failure_class_decodes_to_the_shared_class() {
    // turn = 1, class = 5 (the host was lost).
    let old = [0x08, 0x01, 0x10, 0x05];

    let event = v1::TurnFailedRecorded::decode(old.as_slice()).expect("decodes");

    assert_eq!(event.class(), v1::TurnFailureClass::RunnerLost);
}

/// A turn-interrupted event written with the runs package's own requester still decodes to the shared session reference.
#[test]
fn a_turn_interrupted_written_with_the_old_requester_decodes_to_the_shared_session_ref() {
    // turn = 1, requester (field 3) = { "p", "s" }.
    let old = [0x08, 0x01, 0x1a, 0x06, 0x0a, 0x01, b'p', 0x12, 0x01, b's'];

    let event = v1::TurnInterrupted::decode(old.as_slice()).expect("decodes");

    let requester = event.requester.expect("a requester");
    assert_eq!(
        (requester.project_id.as_str(), requester.session.as_str()),
        ("p", "s")
    );
}
