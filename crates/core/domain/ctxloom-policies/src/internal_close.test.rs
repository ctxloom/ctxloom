//! What a written distillation owes its distill session.

use angzarr_embedded::markup::{pack_message, Commands, Policy, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Uuid};
use angzarr_embedded::{Payload as _, Timestamp};
use runs::{DistillWritten, RUN_DOMAIN};
use sessions::{SessionAggregate, SessionCommand};

use super::{close_for, InternalClose, DISTILLED};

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
                domain: RUN_DOMAIN.to_string(),
                root: Some(Uuid::from_bytes([3; 16])),
                edition: None,
            }),
            sequence: 0,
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

/// The policy sends the close for `DistillWritten` and nothing for another event of the run.
#[test]
fn the_policy_answers_distill_written_and_no_other_event() {
    let session = Uuid::from_bytes(SESSION).to_string();
    let sent: Option<Commands<SessionAggregate>> = InternalClose
        .on_event(&pack_message(&written(&session)), &ctx())
        .unwrap();
    let commands = sent.expect("a close");
    let (root, any) = &commands.orders()[0];
    assert_eq!(root, &Uuid::from_bytes(SESSION));
    assert!(matches!(
        SessionCommand::from_any(any).unwrap(),
        SessionCommand::CloseSession(_)
    ));
    let other = pack_message(&runs::TitleWritten::default());
    let none: Option<Commands<SessionAggregate>> = InternalClose.on_event(&other, &ctx()).unwrap();
    assert!(none.is_none());
}
