//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::v1;
use prost::Name;

/// Every approvals message's type URL is in the `ctxloom.approvals.v1` package, since a stored event's type URL must never change.
#[test]
fn every_message_is_in_the_approvals_package() {
    for url in [
        v1::RecordApprovalAsked::type_url(),
        v1::RecordApprovalWithdrawn::type_url(),
        v1::AnswerApproval::type_url(),
        v1::ApprovalAsked::type_url(),
        v1::ApprovalAnswered::type_url(),
        v1::ApprovalExpired::type_url(),
        v1::ApprovalWithdrawn::type_url(),
        v1::ApprovalUnknown::type_url(),
        v1::ApprovalIsSettled::type_url(),
        v1::OptionNotOffered::type_url(),
        v1::MessageNotRelayed::type_url(),
        v1::ApprovalState::type_url(),
        v1::ClaimApprovalName::type_url(),
        v1::ApprovalNameClaimed::type_url(),
        v1::ApprovalNameTaken::type_url(),
        v1::ApprovalNameState::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.approvals.v1."), "{url}");
    }
}

/// A string field `number` as an old writer put it on the wire.
fn legacy_string_field(number: u32, text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    prost::encoding::string::encode(number, &text.to_string(), &mut bytes);
    bytes
}

/// An ask event stored with the dropped agent field (16) still decodes with the rest intact and the field is no longer carried.
#[test]
fn an_ask_event_stored_with_the_dropped_agent_field_still_decodes_without_it() {
    use prost::Message;
    let current = v1::ApprovalAsked {
        name: "projects/p/approvals/a".to_string(),
        timeout_seconds: 30,
        ..v1::ApprovalAsked::default()
    };
    let mut old = current.encode_to_vec();
    old.extend(legacy_string_field(16, "reviewer"));
    let read = v1::ApprovalAsked::decode(old.as_slice()).expect("an old event decodes");
    assert_eq!(read, current);
    assert_eq!(read.encode_to_vec(), current.encode_to_vec());
}

/// A record-ask fact stored with the dropped agent field (16) still decodes without it and the rest intact.
#[test]
fn a_record_command_stored_with_the_dropped_agent_field_still_decodes_without_it() {
    use prost::Message;
    let current = v1::RecordApprovalAsked {
        name: "projects/p/approvals/a".to_string(),
        timeout_seconds: 30,
        ..v1::RecordApprovalAsked::default()
    };
    let mut old = current.encode_to_vec();
    old.extend(legacy_string_field(16, "reviewer"));
    let read = v1::RecordApprovalAsked::decode(old.as_slice()).expect("an old fact decodes");
    assert_eq!(read, current);
    assert_eq!(read.encode_to_vec(), current.encode_to_vec());
}

/// The generated session reference matches the shared `type` proto's definition.
#[test]
fn the_generated_session_ref_is_type_protos() {
    use prost::Message;
    let session = v1::SessionRef {
        project_id: "p".to_string(),
        session: "s".to_string(),
    };

    crate::type_pin_support::assert_string_message_matches_proto(
        "SessionRef",
        &session.encode_to_vec(),
    );
}

/// A stored ask recorded when the session reference lived in the approvals package (the same two string fields) still decodes to the shared reference.
#[test]
fn a_record_approval_asked_written_with_the_old_session_ref_decodes_to_the_shared_one() {
    use prost::Message;
    // ask_id = "a", child (field 2) = { project_id = "p", session = "s" }.
    let old = [
        0x0a, 0x01, b'a', 0x12, 0x06, 0x0a, 0x01, b'p', 0x12, 0x01, b's',
    ];

    let fact = v1::RecordApprovalAsked::decode(old.as_slice()).expect("decodes");

    let child = fact.child.expect("a child");
    assert_eq!(
        (child.project_id.as_str(), child.session.as_str()),
        ("p", "s")
    );
}

/// The generated delivery and turn-failure-class enums match the shared `type` proto's definitions.
#[test]
fn the_generated_delivery_and_failure_class_are_type_protos() {
    use crate::ctxloom::r#type::v1::{Delivery, TurnFailureClass};
    crate::type_pin_support::assert_matches_proto("Delivery", |number| {
        Delivery::try_from(number).ok().map(|d| d.as_str_name())
    });
    crate::type_pin_support::assert_matches_proto("TurnFailureClass", |number| {
        TurnFailureClass::try_from(number)
            .ok()
            .map(|d| d.as_str_name())
    });
}
