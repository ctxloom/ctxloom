//! What the policies' tests share: the adapters the kernel runs each aggregate as, the book of
//! a fact, a handling's answer read as accepted, and what a policy's outputs send. Compiled in
//! tests only.

use angzarr_embedded::angzarr_router::cpb::output::Body;
use angzarr_embedded::markup::{DomainMessage, Outputs};
use angzarr_embedded::v1::{event_page, Cover, EventPage, FactOrigin, ReferenceBook, Uuid};
use angzarr_embedded::{Answer, Any, Failure, Handled, ReferenceBookExt as _};

/// The session aggregate as the kernel runs it.
pub(crate) type SessionAdapter = sessions::adapters::Session<sessions::SessionAggregate>;
/// The session-names claim as the kernel runs it.
pub(crate) type NameClaimAdapter = sessions::adapters::NameClaim<sessions::NameClaimAggregate>;
/// The run aggregate as the kernel runs it.
pub(crate) type RunAdapter = runs::adapters::Run<runs::RunAggregate>;
/// The tree-viewers aggregate as the kernel runs it.
pub(crate) type TreeViewersAdapter =
    tree_viewers::adapters::TreeViewers<tree_viewers::TreeViewersAggregate>;
/// The library tree aggregate as the kernel runs it.
pub(crate) type LibraryAdapter = library_tree::adapters::Library<library_tree::LibraryAggregate>;
/// The scheduler aggregate as the kernel runs it.
pub(crate) type SchedulerAdapter = scheduler::adapters::Scheduler<scheduler::SchedulerAggregate>;
/// The test-only dummy as the kernel runs it.
pub(crate) type DummyAdapter =
    scheduler_fixture::adapters::Dummy<scheduler_fixture::DummyAggregate>;

/// A fact as the listener delivers one: the book that records `fact` on the stream `cover`
/// names, keyed by `external_id`, so a repeat is answered DUPLICATE.
pub(crate) fn fact_book(
    cover: Cover,
    fact: impl DomainMessage,
    external_id: &str,
) -> ReferenceBook {
    ReferenceBook::fact(
        cover,
        Any::from_msg(&fact.to_wire()).unwrap(),
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

/// What a handling came to when it was accepted; panics on a refusal or a failure.
#[track_caller]
pub(crate) fn accepted<E: std::fmt::Debug>(answer: Result<Answer, Failure<E>>) -> Handled {
    match answer {
        Ok(Answer::Accepted(handled)) => handled,
        other => panic!("not accepted: {other:?}"),
    }
}

/// The domain event a page carries.
pub(crate) fn event_any(page: &EventPage) -> &Any {
    match &page.body {
        Some(event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}

/// Everything `outputs` sends, in order: the root of its stream and the packed command or
/// fact.
pub(crate) fn sent<M>(outputs: Outputs<M>) -> Vec<(Uuid, Any)> {
    outputs
        .into_outputs()
        .expect("every root derived")
        .into_iter()
        .map(|output| {
            let payload = match output.body.expect("an output has a body") {
                Body::Command(any) | Body::Fact(any) => any,
            };
            (output.root.expect("an output has a root"), payload)
        })
        .collect()
}

/// Everything `outputs` sends, decoded as `P`'s payloads (a command or event enum): the root
/// and the payload.
pub(crate) fn sent_as<P: angzarr_embedded::Payload, M>(outputs: Outputs<M>) -> Vec<(Uuid, P)> {
    sent(outputs)
        .into_iter()
        .map(|(root, any)| (root, P::from_any(&any).expect("a payload of the aggregate")))
        .collect()
}
