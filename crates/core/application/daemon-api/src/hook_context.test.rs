//! The lean hook RPC (10c, owner budget 2026-11-18): one call, answered from
//! the projections. Message delivery (owner 2026-12-10, "record it delivered
//! and then feed it to the agent"): the call RECORDS the messages it offers
//! delivered, keyed by the session's context epoch, before it returns them,
//! and hands only the ids whose record was not a DUPLICATE.

use std::sync::Arc;

use angzarr_embedded::v1::Cover;
use daemon_proto::v1;
use run_ports::Edge;

use crate::server::tests::{fixture as bare_fixture, Fixture};

const HARP: &str = "amber-quiet-heron";

/// An engine that carries a context at the hooks claude carries one at
/// (`UserPromptSubmit`, `PostToolUse`), as claude's additionalContext does;
/// it drives nothing.
struct Printing;

impl run_ports::Engine for Printing {
    fn name(&self) -> &str {
        "claude-code"
    }
    fn prepare(
        &self,
        _: &run_ports::PrepareRequest,
    ) -> Result<run_ports::Prepared, run_ports::EngineError> {
        unreachable!("a delivery prepares nothing")
    }
    fn drive_turn(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
    fn finish_turn(&self, _: &run_ports::TurnOutput) -> run_ports::TurnOutcome {
        unreachable!("a delivery drives nothing")
    }
    fn drive_interactive(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
    fn feed(&self) -> &dyn agent_feed_port::AgentFeed {
        self
    }
}

impl agent_feed_port::AgentFeed for Printing {
    fn carries_context(&self, hook: &str) -> bool {
        matches!(hook, "UserPromptSubmit" | "PostToolUse")
    }

    fn hand_context(
        &self,
        _: agent_feed_port::Recorded,
        hook: &str,
        context: &str,
    ) -> Option<String> {
        self.carries_context(hook).then(|| context.to_string())
    }
}

/// An engine that carries no context at any hook (the feed's default).
struct Mute;

impl run_ports::Engine for Mute {
    fn name(&self) -> &str {
        "claude-code"
    }
    fn prepare(
        &self,
        _: &run_ports::PrepareRequest,
    ) -> Result<run_ports::Prepared, run_ports::EngineError> {
        unreachable!("a delivery prepares nothing")
    }
    fn drive_turn(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
    fn finish_turn(&self, _: &run_ports::TurnOutput) -> run_ports::TurnOutcome {
        unreachable!("a delivery drives nothing")
    }
    fn drive_interactive(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
}

/// The daemon's engines in these tests: the one engine, whichever name.
struct Engines<E>(Arc<E>);

impl<E: run_ports::Engine + 'static> crate::reactions::Deliveries for Engines<E> {
    fn engine(&self, _: &str) -> Option<Arc<dyn run_ports::Engine>> {
        Some(Arc::clone(&self.0) as Arc<dyn run_ports::Engine>)
    }
}

/// The fixture with a daemon whose engine carries a context at a prompt.
fn fixture(harps: Vec<&'static str>) -> Fixture {
    let mut f = bare_fixture(harps);
    f.api = f.api.delivering(Arc::new(Engines(Arc::new(Printing))));
    f
}

fn name() -> String {
    format!("projects/calm-quiet-heron/sessions/{HARP}")
}

/// A watch of the session opened: it can be woken.
async fn watch(f: &Fixture) {
    f.world
        .handle(
            sessions::watch_opened_book(
                &sessions::SessionName::parse(&name()).unwrap().uid(),
                "mcp:1",
            )
            .unwrap(),
        )
        .await
        .unwrap();
}

/// `text` sent to the session as the wake `id`.
async fn send(f: &Fixture, id: &str, text: &str) {
    let root = sessions::SessionName::parse(&name()).unwrap().root();
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    let send = sessions::SendMessage {
        message_id: id.to_string(),
        delivery: sessions::Delivery::Wake,
        text: text.to_string(),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
    };
    let book = sessions::keyed_book(cover, &send, &format!("send:{id}"));
    f.world.handle(book).await.unwrap();
}

/// A primary `HARP` holding the wake `m1`, every projection caught up.
async fn holding_one() -> Fixture {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    send(&f, "m1", "the first words").await;
    f.catch_up().await;
    f.catch_up_pending().await;
    f
}

/// A prompt's hook: its informs and wakes, the prompt the wake `nonce`
/// (empty: a human's).
fn at_a_prompt(nonce: &str) -> v1::DeliverHookContextRequest {
    v1::DeliverHookContextRequest {
        name: name(),
        carried_by: "UserPromptSubmit".to_string(),
        deliveries: vec!["wake".to_string()],
        wake_nonce: nonce.to_string(),
        ..v1::DeliverHookContextRequest::default()
    }
}

/// The ack of `ids` (and the wake `nonce`).
fn ack(ids: &[&str], nonce: &str) -> v1::AcknowledgeHookDeliveryRequest {
    v1::AcknowledgeHookDeliveryRequest {
        name: name(),
        message_ids: ids.iter().map(ToString::to_string).collect(),
        wake_nonce: nonce.to_string(),
        ..v1::AcknowledgeHookDeliveryRequest::default()
    }
}

/// The index's record of the primary `HARP`, as the projection holds it.
fn held(f: &Fixture) -> session_index::SessionRecord {
    let uid = sessions::SessionName::parse(&name()).unwrap().uid();
    f.index.index().find_by_id(&uid).expect("the session")
}

/// `fact` recorded on the primary's stream, keyed `key`.
async fn fact_on_primary<F: angzarr_embedded::markup::DomainMessage>(
    f: &Fixture,
    fact: &F,
    key: &str,
) {
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(sessions::SessionName::parse(&name()).unwrap().root()),
        edition: None,
    };
    f.world
        .handle(sessions::fact_book(cover, fact, key))
        .await
        .unwrap();
}

/// Tests that a message a hook-context call offers is recorded delivered
/// before the call returns: with no ack of any kind the call itself reports
/// it delivered, and a second call in the same context offers nothing, once
/// the projections have caught up and while they have not.
#[tokio::test]
async fn test_a_message_offered_is_recorded_delivered_before_the_call_returns() {
    let f = holding_one().await;
    let first = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(first.offered, ["m1"]);
    assert_eq!(
        first.delivered,
        ["m1"],
        "the record was made before the call returned: {first:?}"
    );
    assert!(first.context.contains("the first words"), "{first:?}");
    // The hook has not acknowledged anything, and the projections have not
    // folded the record: the stream's own answer gates the second call.
    let stale = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(
        stale.offered.is_empty() && stale.context.is_empty(),
        "{stale:?}"
    );
    f.catch_up().await;
    f.catch_up_pending().await;
    let after = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(
        after.offered.is_empty() && after.context.is_empty(),
        "{after:?}"
    );
}

/// Tests that a hook whose print timed out or failed cannot make the same
/// context offer its message again: the call handed it once and recorded it,
/// and nothing the hook does or fails to do afterwards (no ack, a retried
/// call, a restarted daemon that replays the stream) offers it a second time.
#[tokio::test]
async fn test_a_hook_whose_print_failed_cannot_make_the_same_context_offer_again() {
    let f = holding_one().await;
    let first = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(first.offered, ["m1"]);
    // The print timed out or failed: the hook dies here, and sends nothing.
    let retried = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(retried.offered.is_empty(), "{retried:?}");
    let restarted = f
        .restarted()
        .await
        .delivering(Arc::new(Engines(Arc::new(Printing))));
    let replayed = restarted
        .deliver_hook_context(at_a_prompt(""))
        .await
        .unwrap();
    assert!(
        replayed.offered.is_empty() && replayed.context.is_empty(),
        "a replay feeds the LLM nothing: {replayed:?}"
    );
}

/// Tests that two hooks of one session within one round (no catch-up between,
/// run at once) hand a message once between them: one is given it, the other
/// is answered DUPLICATE and carries nothing.
#[tokio::test]
async fn test_two_hooks_within_one_round_hand_a_message_once_between_them() {
    let f = holding_one().await;
    let (first, second) = tokio::join!(
        f.api.deliver_hook_context(at_a_prompt("")),
        f.api.deliver_hook_context(at_a_prompt("")),
    );
    let (first, second) = (first.unwrap(), second.unwrap());
    let mut handed = first.offered.clone();
    handed.extend(second.offered.clone());
    assert_eq!(handed, ["m1"], "once between them: {first:?} {second:?}");
    let carrying = [&first, &second]
        .iter()
        .filter(|read| read.context.contains("the first words"))
        .count();
    assert_eq!(carrying, 1, "{first:?} {second:?}");
}

/// Tests that when another delivery already recorded one of the messages a
/// call read as pending (its projection not yet caught up), the call hands
/// only the message it recorded, never the one the other delivery took.
#[tokio::test]
async fn test_a_call_hands_only_the_messages_its_own_record_delivered() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    send(&f, "m1", "the first words").await;
    send(&f, "m2", "the second words").await;
    f.catch_up().await;
    f.catch_up_pending().await;
    // Another delivery took m1; the pending projection has not folded it.
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(sessions::SessionName::parse(&name()).unwrap().root()),
        edition: None,
    };
    let other = sessions::DeliverMessages {
        message_ids: vec!["m1".to_string()],
        wake_nonce: String::new(),
    };
    f.world
        .handle(sessions::keyed_book(cover, &other, "deliver:other:m1"))
        .await
        .unwrap();
    let read = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(read.offered, ["m2"], "{read:?}");
    assert!(read.context.contains("the second words"), "{read:?}");
    assert!(!read.context.contains("the first words"), "{read:?}");
}

/// Tests the context epoch: a clear and a finished compaction each make a new
/// context, the index's record of the session says so, and a message that
/// waits in the new context is handed once there, recorded under the new
/// epoch.
#[tokio::test]
async fn test_a_new_context_epoch_hands_what_waits_in_it_once() {
    let f = holding_one().await;
    let first = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(first.delivered, ["m1"]);
    assert_eq!(held(&f).context_epoch, 0);
    fact_on_primary(
        &f,
        &sessions::RecordConversationCleared {
            native_session: "n2".to_string(),
            trigger: "clear".to_string(),
            ..Default::default()
        },
        "hook:clear:s:n2",
    )
    .await;
    f.catch_up().await;
    assert_eq!(held(&f).context_epoch, 1, "a clear is a new context");
    send(&f, "m2", "after the clear").await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let second = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(second.delivered, ["m2"], "{second:?}");
    assert!(second.context.contains("after the clear"), "{second:?}");
    fact_on_primary(
        &f,
        &sessions::RecordCompaction {
            prompt_id: "p1".to_string(),
            phase: sessions::CompactionPhase::After,
            trigger: "auto".to_string(),
            summary_bytes: 0,
            summary_sha256: String::new(),
            extra: Default::default(),
        },
        "hook:compact:s:p1:auto:after",
    )
    .await;
    f.catch_up().await;
    assert_eq!(held(&f).context_epoch, 2, "a finished compaction");
    let third = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(third.offered.is_empty(), "{third:?}");
}

/// Tests that an engine that cannot carry a context at this hook is handed
/// nothing and nothing is recorded: the message stays pending, and a hook of
/// an engine that can carry it is handed it.
#[tokio::test]
async fn test_an_engine_that_cannot_carry_the_message_leaves_it_pending_and_unrecorded() {
    let mut f = holding_one().await;
    f.api = f.api.delivering(Arc::new(Engines(Arc::new(Mute))));
    let mute = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(
        mute.offered.is_empty() && mute.delivered.is_empty() && mute.context.is_empty(),
        "{mute:?}"
    );
    f.api = f.api.delivering(Arc::new(Engines(Arc::new(Printing))));
    let carried = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(carried.delivered, ["m1"], "nothing was recorded before");
}

/// Tests that a message the budget leaves out is not recorded: only the
/// message the context carries is delivered, and the next prompt is handed
/// the one that was cut.
#[tokio::test]
async fn test_a_message_cut_by_the_budget_stays_pending_and_is_offered_next() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    send(&f, "m1", &"a".repeat(3000)).await;
    send(&f, "m2", &"b".repeat(3000)).await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let tight = v1::DeliverHookContextRequest {
        budget: 4000,
        ..at_a_prompt("")
    };
    let first = f.api.deliver_hook_context(tight.clone()).await.unwrap();
    assert_eq!(first.offered, ["m1"]);
    assert_eq!(first.delivered, ["m1"], "only what the context carries");
    assert!(
        first.context.contains("1 more waiting"),
        "{}",
        first.context
    );
    f.catch_up().await;
    f.catch_up_pending().await;
    let next = f.api.deliver_hook_context(tight).await.unwrap();
    assert_eq!(next.offered, ["m2"], "the cut message was never recorded");
}

// (d) The ack of ids already acked is a harmless no-op: a repeat of the
// whole ack, a superset (only the new id records), an unknown id.
#[tokio::test]
async fn test_the_ack_of_ids_already_acked_is_a_harmless_no_op() {
    let f = holding_one().await;
    send(&f, "m2", "second").await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let first = f.api.acknowledge_hook_delivery(ack(&["m1"], "")).await;
    assert_eq!(first.unwrap().delivered, ["m1"]);
    let repeat = f.api.acknowledge_hook_delivery(ack(&["m1"], "")).await;
    assert!(repeat.unwrap().delivered.is_empty());
    let superset = f
        .api
        .acknowledge_hook_delivery(ack(&["m1", "m2"], ""))
        .await;
    assert_eq!(superset.unwrap().delivered, ["m2"], "only the new id");
    let unknown = f
        .api
        .acknowledge_hook_delivery(ack(&["nobody", "m2"], ""))
        .await;
    assert!(unknown.unwrap().delivered.is_empty());
}

// An ack for a session nobody knows is refused, as the read is.
#[tokio::test]
async fn test_an_ack_for_a_session_the_index_does_not_hold_is_refused() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    let refused = f.api.acknowledge_hook_delivery(ack(&["m1"], "")).await;
    assert!(
        matches!(refused, Err(crate::ApiError::Refused(_))),
        "{refused:?}"
    );
    let bad = v1::AcknowledgeHookDeliveryRequest {
        name: "nonsense".to_string(),
        ..ack(&[], "")
    };
    assert!(f.api.acknowledge_hook_delivery(bad).await.is_err());
}

// A tool call's hook delivers no message (a primary is offered no steer),
// and leaves it for the next prompt's.
#[tokio::test]
async fn test_a_tool_calls_hook_offers_no_message_and_leaves_it_pending() {
    let f = holding_one().await;
    let tool = f
        .api
        .deliver_hook_context(v1::DeliverHookContextRequest {
            name: name(),
            carried_by: "PostToolUse".to_string(),
            ..v1::DeliverHookContextRequest::default()
        })
        .await
        .unwrap();
    assert!(
        tool.context.is_empty() && tool.offered.is_empty(),
        "{tool:?}"
    );
    let prompt = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(prompt.offered, ["m1"]);
}

/// A wake `nonce` issued on the primary's session, as its terminal's poster
/// issues one, keyed `key`.
async fn issue_wake(f: &Fixture, nonce: &str, key: &str) -> Result<(), String> {
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(sessions::SessionName::parse(&name()).unwrap().root()),
        edition: None,
    };
    let issue = sessions::IssueWake {
        nonce: nonce.to_string(),
        woken: Vec::new(),
    };
    f.world
        .handle(sessions::keyed_book(cover, &issue, key))
        .await
        .map(|_| ())
        .map_err(|refused| format!("{refused:?}"))
}

/// Tests the wake: a prompt that IS a wake line is offered what waits, and
/// the call itself redeems the nonce, with no ack, so a second wake may be
/// issued afterwards.
#[tokio::test]
async fn test_a_wake_prompts_call_redeems_its_wake() {
    let f = holding_one().await;
    let nonce = "0123456789abcdef";
    issue_wake(&f, nonce, "wake:test").await.unwrap();
    let read = f
        .api
        .deliver_hook_context(at_a_prompt(nonce))
        .await
        .unwrap();
    assert_eq!(read.offered, ["m1"]);
    assert_eq!(read.delivered, ["m1"]);
    issue_wake(&f, "fedcba9876543210", "wake:again")
        .await
        .expect("the first wake was redeemed by the call");
}

/// Tests that a stale wake (the prompt is a wake line and nothing waits) is
/// still redeemed by the call that found it so, and offers nothing.
#[tokio::test]
async fn test_a_stale_wake_prompts_call_redeems_its_wake_and_offers_nothing() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let nonce = "0123456789abcdef";
    issue_wake(&f, nonce, "wake:test").await.unwrap();
    let read = f
        .api
        .deliver_hook_context(at_a_prompt(nonce))
        .await
        .unwrap();
    assert!(
        read.offered.is_empty() && read.context.is_empty(),
        "{read:?}"
    );
    issue_wake(&f, "fedcba9876543210", "wake:again")
        .await
        .expect("the stale wake was redeemed by the call");
}

// No round is awaited: the index as it stands answers, so a session the
// projection does not hold yet is refused, never waited for.
#[tokio::test]
async fn test_a_session_the_index_does_not_hold_is_refused_without_a_round() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    let refused = f.api.deliver_hook_context(at_a_prompt("")).await;
    assert!(
        matches!(refused, Err(crate::ApiError::Refused(_))),
        "{refused:?}"
    );
}

// Who a message is from (coordinator ruling 2026-11-19): a notice the
// daemon minted reads `from="ctxloom"`, never the user; the user's own send
// reads `the user`, and nothing else is ever labelled the user.
#[tokio::test]
async fn test_a_daemon_notice_is_offered_from_ctxloom_and_only_a_users_send_from_the_user() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    send(&f, "notice:kid:1", "child kid ended its run 1: done").await;
    send(&f, "drain:kid:1", "ctxloom is being upgraded").await;
    send(&f, "m1", "from the user").await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let read = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    let c = &read.context;
    assert!(
        c.contains(r#"<message id="notice:kid:1" from="ctxloom" delivery="wake">"#),
        "{c}"
    );
    assert!(
        c.contains(r#"<message id="drain:kid:1" from="ctxloom" delivery="wake">"#),
        "{c}"
    );
    assert!(
        c.contains(r#"<message id="m1" from="the user" delivery="wake">"#),
        "{c}"
    );
    assert_eq!(c.matches(r#"from="the user""#).count(), 1, "{c}");
}

// A message with a real requester keeps it, whatever its id says.
#[test]
fn a_real_requester_is_kept_and_only_no_requester_is_the_user_or_the_daemon() {
    use super::hook_sender;
    let named = Some("projects/p/sessions/kid".to_string());
    assert_eq!(hook_sender(named.clone(), "m1"), "projects/p/sessions/kid");
    assert_eq!(
        hook_sender(named, "notice:x:1"),
        "projects/p/sessions/kid",
        "an id cannot make a session the daemon"
    );
    assert_eq!(
        hook_sender(None, "notice:x:1"),
        setup_application::DAEMON_SENDER
    );
    assert_eq!(
        hook_sender(None, "drain:x:1"),
        setup_application::DAEMON_SENDER
    );
    assert_eq!(hook_sender(None, "m1"), "", "the user");
}

// A child's wake to its owner, a primary, is held while the child's turn is
// in flight: the owner's prompt is offered nothing, though the message is
// recorded pending.
#[tokio::test]
async fn test_a_prompt_is_offered_no_report_of_a_child_still_working() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    f.report_while_working(HARP, "kind-quiet-owl", "r1", "all done")
        .await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let read = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(read.offered.is_empty(), "{read:?}");
    assert!(read.context.is_empty(), "{read:?}");
}

/// `page` appended to the primary's stream, after what it holds.
async fn record(f: &Fixture, page: impl FnOnce(u64) -> angzarr_embedded::v1::EventPage) {
    use angzarr_embedded::{EventStore, StreamRef, Write};
    let root = sessions::SessionName::parse(&name()).unwrap().root();
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    let stream = StreamRef::try_from(&cover).unwrap();
    let head = f
        .world
        .store
        .read(stream, 0, None)
        .await
        .unwrap()
        .next_sequence;
    f.world
        .store
        .write(Write::append(stream.domain, stream, head, &[page(head)]))
        .await
        .unwrap();
}

// A message recorded before the upgrade as an inform, which no longer exists,
// is read by the pending-messages projector as a wake, and the hook that
// offers it opens its text with the note saying so. The stream is read
// through the domain's upcaster, whose rule the registry holds; the page is
// as the old schema wrote it.
#[tokio::test]
async fn test_a_projector_reads_an_old_inform_as_a_marked_wake_the_hook_offers() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    watch(&f).await;
    record(&f, |head| {
        sessions::recorded_inform(head, "old", "the tests pass")
    })
    .await;
    f.catch_up().await;
    f.catch_up_pending().await;
    let read = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(read.offered, ["old"], "{read:?}");
    assert!(
        read.context
            .contains(&format!("{}\nthe tests pass", sessions::INFORM_RECAST_NOTE)),
        "{read:?}"
    );
    assert!(read.context.contains("delivery=\"wake\""), "{read:?}");
}

// ------------------------------------------------ the outbox's clear line

/// The session's outbox flushed to `remaining`, as a flusher's fact says it,
/// every projection caught up.
async fn flushed(f: &Fixture, remaining: u32) {
    let root = sessions::SessionName::parse(&name()).unwrap().root();
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    let fact = sessions::RecordOutboxFlushed {
        delivered: 2,
        duplicate: 1,
        set_aside: 0,
        remaining,
        oldest_remaining: None,
        last_key: "k9".to_string(),
    };
    f.world
        .handle(sessions::fact_book(cover, &fact, "outbox-flushed:r:k9"))
        .await
        .unwrap();
    f.catch_up().await;
    f.catch_up_pending().await;
}

fn clear_line() -> String {
    setup_application::outbox_clear_line(2, 1, 0)
}

/// A tool call's hook: delivers no message.
fn at_a_tool() -> v1::DeliverHookContextRequest {
    v1::DeliverHookContextRequest {
        name: name(),
        carried_by: "PostToolUse".to_string(),
        ..v1::DeliverHookContextRequest::default()
    }
}

// Q-N6: the agent learns its outbox is clear ONCE, at its next prompt,
// through the hook context. A hook that carries no message (a tool call's)
// does not say it, and a prompt after it still does.
#[tokio::test]
async fn test_a_clear_outbox_is_said_to_the_agent_once_at_its_next_prompt() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    flushed(&f, 0).await;
    let tool = f.api.deliver_hook_context(at_a_tool()).await.unwrap();
    assert!(tool.context.is_empty(), "{tool:?}");
    let first = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(first.context, clear_line());
    assert!(first.offered.is_empty(), "no message offered, no wake");
    f.catch_up().await;
    let second = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(second.context.is_empty(), "said once: {second:?}");
}

// Only CLEAR is said to the agent: records still held are the user's and the
// CLI's to know, not a line for the agent.
#[tokio::test]
async fn test_a_queued_outbox_says_nothing_to_the_agent() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    flushed(&f, 3).await;
    let said = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(said.context.is_empty(), "{said:?}");
}

// Rule 6: a restart of the daemon (its index rebuilt from the store, a
// catch-up that replays every event) never says the clear again: the record
// of it having been said is on the session's stream.
#[tokio::test]
async fn test_a_restart_replaying_the_stream_does_not_say_the_clear_again() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    flushed(&f, 0).await;
    let first = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(first.context, clear_line());
    let restarted = f
        .restarted()
        .await
        .delivering(Arc::new(Engines(Arc::new(Printing))));
    let replayed = restarted
        .deliver_hook_context(at_a_prompt(""))
        .await
        .unwrap();
    assert!(
        replayed.context.is_empty(),
        "a replay feeds the LLM nothing: {replayed:?}"
    );
}

// Rule 6, the gate itself: a second hook that asks while the projection has
// not folded the first one's record (no catch-up between) is answered
// DUPLICATE by the stream and hands nothing, so the line is handed once.
#[tokio::test]
async fn test_a_stale_projection_cannot_hand_the_clear_line_twice() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    flushed(&f, 0).await;
    let first = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(first.context, clear_line());
    let stale = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(stale.context.is_empty(), "{stale:?}");
}

// The line rides with the messages and what the session is owed, and only
// when the budget holds it: a budget it does not fit leaves it unsaid and
// unrecorded, to be said at the next prompt.
#[tokio::test]
async fn test_a_budget_with_no_room_leaves_the_clear_line_unsaid_and_unrecorded() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    flushed(&f, 0).await;
    let squeezed = v1::DeliverHookContextRequest {
        budget: 5,
        ..at_a_prompt("")
    };
    let none = f.api.deliver_hook_context(squeezed).await.unwrap();
    assert!(none.context.is_empty(), "{none:?}");
    let later = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert_eq!(later.context, clear_line(), "still to be said");
}
