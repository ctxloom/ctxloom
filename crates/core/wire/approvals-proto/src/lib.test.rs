//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::v1;
use prost::Name;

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

// The asking session's agent (field 16) was only for a rule written into its
// config, which no longer exists: an event stored with it still decodes, the
// rest intact, and the field is no longer carried.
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
