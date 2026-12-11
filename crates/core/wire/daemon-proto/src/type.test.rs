//! The generated shared value types are `proto/ctxloom/type/v1/type.proto`'s.

/// The generated delivery and turn-failure-class enums match the shared `type` proto's definitions, so the daemon API and the domains agree on their numbers.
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

/// The generated session reference matches the shared `type` proto's definition.
#[test]
fn the_generated_session_ref_is_type_protos() {
    use prost::Message;
    let session = crate::ctxloom::r#type::v1::SessionRef {
        project_id: "p".to_string(),
        session: "s".to_string(),
    };

    crate::type_pin_support::assert_string_message_matches_proto(
        "SessionRef",
        &session.encode_to_vec(),
    );
}
