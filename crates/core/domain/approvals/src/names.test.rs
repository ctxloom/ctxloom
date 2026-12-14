use angzarr_embedded::markup::TypedRefusal;
use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{Cover, EventPage, Uuid};
use angzarr_embedded::{Answer, Handled, Payload, Registry};

use crate::{
    ApprovalNameAggregate, ApprovalNameClaimed, ApprovalNameCommand, ApprovalNameEvent,
    ApprovalsRejection, ClaimApprovalName, APPROVAL_NAMES_DOMAIN,
};

/// The name claim as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::ApprovalName<ApprovalNameAggregate>;

fn claim() -> Harness<Adapter> {
    let mut registry = Registry::new();
    crate::register_approval_name(&mut registry, ApprovalNameAggregate::default).unwrap();
    let cover = Cover {
        aggregate: APPROVAL_NAMES_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([3; 16])),
        edition: None,
    };
    Harness::new(registry, cover).with_samples(Samples::starting_at(100))
}

fn claiming(approval: &str) -> ApprovalNameCommand {
    ClaimApprovalName {
        project_id: "p-1".to_string(),
        ask_id: "ask-tidy-wren".to_string(),
        approval: approval.to_string(),
    }
    .into()
}

fn run(
    harness: &mut Harness<Adapter>,
    command: ApprovalNameCommand,
) -> Result<Vec<ApprovalNameEvent>, ApprovalsRejection> {
    let before = harness.pages().len();
    match harness.when(command).handled() {
        Ok(Answer::Accepted(Handled::Applied(_))) => Ok(harness.pages()[before..]
            .iter()
            .map(|page| ApprovalNameEvent::from_any(event_any(page)).expect("an event of ours"))
            .collect()),
        Ok(Answer::Refused(rejected)) => {
            let typed = rejected
                .rejection::<TypedRefusal>()
                .expect("a typed refusal");
            Err(ApprovalsRejection::try_from(typed).expect("an approvals refusal"))
        }
        other => panic!("not a rejection: {other:?}"),
    }
}

/// The domain event a page carries.
fn event_any(page: &EventPage) -> &angzarr_embedded::Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}

/// A free approval name is claimed once, the same ask claiming it again records
/// nothing, and a different approval claiming it is refused as taken.
#[test]
fn a_free_name_is_claimed_its_holder_again_records_nothing_and_another_is_refused() {
    let mut harness = claim();
    assert_eq!(
        run(&mut harness, claiming("a-1")),
        Ok(vec![ApprovalNameEvent::ApprovalNameClaimed(
            ApprovalNameClaimed {
                project_id: "p-1".to_string(),
                ask_id: "ask-tidy-wren".to_string(),
                approval: "a-1".to_string(),
            }
        )])
    );
    assert_eq!(run(&mut harness, claiming("a-1")), Ok(vec![]));
    assert_eq!(
        run(&mut harness, claiming("a-2")),
        Err(ApprovalsRejection::NameTaken {
            ask_id: "ask-tidy-wren".to_string()
        })
    );
    assert_eq!(harness.state().state().approval, "a-1");
}

/// Restoring a name claim from its snapshot yields the claim the fold produced.
#[test]
fn a_claim_restored_from_its_snapshot_is_the_claim_the_fold_made() {
    let mut harness = claim();
    run(&mut harness, claiming("a-1")).unwrap();
    let folded = harness.state();
    assert_eq!(folded.state().approval, "a-1");
    let anchor =
        crate::domain::ApprovalName::snapshot(&folded.0).expect("a held name offers a snapshot");
    let mut restored = ApprovalNameAggregate::default();
    crate::domain::ApprovalName::restore(&mut restored, anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}
