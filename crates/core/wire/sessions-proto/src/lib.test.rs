//! The wire types carry the names the kernel routes by, and round-trip.

use super::v1;
use prost::{Message, Name};

#[test]
fn test_type_url_names_each_message_by_full_name() {
    assert_eq!(
        v1::SessionMinted::type_url(),
        "/ctxloom.sessions.v1.SessionMinted"
    );
    assert_eq!(
        v1::BindEngineSession::type_url(),
        "/ctxloom.sessions.v1.BindEngineSession"
    );
    assert_eq!(v1::Claimed::type_url(), "/ctxloom.sessions.v1.Claimed");
}

#[test]
fn test_event_round_trips_through_its_encoding() {
    let event = v1::EngineSessionBound {
        native_id: "second".to_string(),
        transcript_path: "/t2".to_string(),
        engine_version: String::new(),
        displaced: Some(v1::Rotation {
            native_id: "first".to_string(),
            transcript_path: "/t1".to_string(),
            rotated_at: None,
        }),
    };
    let decoded = v1::EngineSessionBound::decode(event.encode_to_vec().as_slice()).expect("decode");
    assert_eq!(decoded, event);
}

#[test]
fn the_generated_shared_types_are_type_protos() {
    use crate::type_pin_support::{assert_matches_proto, assert_string_message_matches_proto};
    assert_matches_proto("Delivery", |number| {
        v1::Delivery::try_from(number).ok().map(|d| d.as_str_name())
    });
    assert_matches_proto("TurnFailureClass", |number| {
        crate::ctxloom::r#type::v1::TurnFailureClass::try_from(number)
            .ok()
            .map(|d| d.as_str_name())
    });
    let session = v1::SessionRef {
        project_id: "p".to_string(),
        session: "s".to_string(),
    };
    assert_string_message_matches_proto("SessionRef", &session.encode_to_vec());
}

// Stored events are prost bytes: a `MessageSent` written when `Delivery` and
// `SessionRef` were this package's own (the same numbers and fields) decodes
// to the shared types.
#[test]
fn a_message_sent_written_with_the_old_delivery_and_session_ref_decodes_to_the_shared_ones() {
    // message_id = "m", delivery = 3, text = "t", sender = { "p", "s" }.
    let old = [
        0x0a, 0x01, b'm', 0x10, 0x03, 0x1a, 0x01, b't', 0x22, 0x06, 0x0a, 0x01, b'p', 0x12, 0x01,
        b's',
    ];

    let event = v1::MessageSent::decode(old.as_slice()).expect("decodes");

    assert_eq!(event.delivery(), v1::Delivery::Steer);
    let sender = event.sender.expect("a sender");
    assert_eq!(
        (sender.project_id.as_str(), sender.session.as_str()),
        ("p", "s")
    );
}
