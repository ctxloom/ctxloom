//! What a written distillation owes its distill session.

use angzarr_embedded::markup::PolicyContext;
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use runs::{DistillWritten, RUN_DOMAIN};
use sessions::SessionCommand;

use super::{close_for, InternalClose, DISTILLED};
use crate::domain::InternalClosePolicy as _;
use crate::testing::sent_as;

const SESSION: [u8; 16] = [5; 16];

fn written(session: &str) -> DistillWritten {
    DistillWritten {
        session: session.to_string(),
        ..Default::default()
    }
}

fn ctx() -> PolicyContext {
    PolicyContext::new(
        EventRef {
            stream: Some(Cover {
                aggregate: RUN_DOMAIN.to_string(),
                root: Some(Uuid::from_bytes([3; 16])),
                edition: None,
            }),
            sequence: Some(Sequence::at(0)),
        },
        Uuid::from_bytes([1; 16]),
        Timestamp::default(),
    )
}

/// A written distillation closes the distill session, as the user's own close would not: with
/// the cause `distilled` and no requester.
#[test]
fn a_written_distillation_closes_its_session() {
    let session = Uuid::from_bytes(SESSION).to_string();
    let (to, close) = close_for(&written(&session)).unwrap();
    assert_eq!(to, Uuid::from_bytes(SESSION));
    assert_eq!(close.cause, DISTILLED);
    assert!(close.requester.is_none());
    assert!(close_for(&written("nobody")).is_none());
}

/// The policy sends the close for `DistillWritten`. (That it answers no other event of the run is
/// the generated adapter's: the proto lists the one event.)
#[test]
fn the_policy_answers_distill_written() {
    let session = Uuid::from_bytes(SESSION).to_string();
    let outputs = InternalClose
        .distill_written(&written(&session), &ctx())
        .unwrap();
    let sent = sent_as::<SessionCommand, _>(outputs);
    let (root, command) = &sent[0];
    assert_eq!(root, &Uuid::from_bytes(SESSION));
    assert!(matches!(command, SessionCommand::CloseSession(_)));
}
