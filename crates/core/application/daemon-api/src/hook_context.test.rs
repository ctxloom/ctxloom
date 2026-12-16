//! The lean hook RPC (10c, owner budget 2026-11-18): one call, answered from
//! the projections. It carries the outbox's clear line and what the session
//! is owed, and no message: a message reaches its session through its run's
//! feed.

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
        .record(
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
        aggregate: sessions::SESSION_DOMAIN.to_string(),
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
        sender_turn: None,
        notice_of: None,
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

/// A primary's prompt hook carries no message: a pending message reaches its terminal through its run's feed, so the hook offers none, records nothing delivered, and the message stays pending.
#[tokio::test]
async fn test_a_prompts_hook_carries_no_message_and_leaves_it_pending() {
    let f = holding_one().await;
    let answered = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(
        !answered.context.contains("the first words"),
        "{answered:?}"
    );
    assert!(answered.delivered.is_empty(), "{answered:?}");
    assert!(answered.offered.is_empty(), "{answered:?}");
    f.catch_up().await;
    f.catch_up_pending().await;
    let uid = sessions::SessionName::parse(&name()).unwrap().uid();
    let ids: Vec<String> = f
        .pending
        .pending()
        .pending(&uid)
        .into_iter()
        .map(|message| message.message_id)
        .collect();
    assert_eq!(ids, ["m1"]);
}

/// A session the index does not yet hold is refused at once, never waited for.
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

// ------------------------------------------------ the outbox's clear line

/// The session's outbox flushed to `remaining`, as a flusher's fact says it,
/// every projection caught up.
async fn flushed(f: &Fixture, remaining: u32) {
    let root = sessions::SessionName::parse(&name()).unwrap().root();
    let cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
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
        .record(sessions::fact_book(cover, &fact, "outbox-flushed:r:k9"))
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

/// Q-N6: the agent learns its outbox is clear ONCE, at its next prompt,
/// through the hook context. A hook that carries no message (a tool call's)
/// does not say it, and a prompt after it still does.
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

/// Only CLEAR is said to the agent: records still held are the user's and the
/// CLI's to know, not a line for the agent.
#[tokio::test]
async fn test_a_queued_outbox_says_nothing_to_the_agent() {
    let f = fixture(vec![]);
    f.mint(HARP).await;
    flushed(&f, 3).await;
    let said = f.api.deliver_hook_context(at_a_prompt("")).await.unwrap();
    assert!(said.context.is_empty(), "{said:?}");
}

/// Rule 6: a restart of the daemon (its index rebuilt from the store, a
/// catch-up that replays every event) never says the clear again: the record
/// of it having been said is on the session's stream.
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

/// Rule 6, the gate itself: a second hook that asks while the projection has
/// not folded the first one's record (no catch-up between) is answered
/// DUPLICATE by the stream and hands nothing, so the line is handed once.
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

/// The line rides with the messages and what the session is owed, and only
/// when the budget holds it: a budget it does not fit leaves it unsaid and
/// unrecorded, to be said at the next prompt.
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
