//! The daemon's policies as pure functions (D28). NEW-DESIGN. The races (two
//! policies on one stream, a redelivery) are forced by sending what the
//! policies answer through the session aggregate in the race's order.

use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::{Handled, Payload, Registry};
use daemon_board::Admission;
use pending_messages::PendingMessage;
use runs::{QueueTurn, TurnDelivery};
use sessions::{
    AgentLaunch, Child, CloseSession, Delivery, IncarnationEnded, MintSession, Origin,
    SessionAggregate, SessionClosed, SessionCommand, SessionEvent, SessionRef,
};

use crate::{
    cascade, child_ended, deliver, destroy, drain_guidance, is_daemon_message, launch,
    launch_failed, notice, run_cover, session_cover, RunGate, DRAIN_GUIDANCE,
};

const OWNER: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
const CHILD: &str = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";
const OTHER: &str = "0d0d0d0d-0d0d-0d0d-0d0d-0d0d0d0d0d0d";

fn at(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

fn message(id: &str, delivery: Delivery) -> PendingMessage {
    PendingMessage {
        message_id: id.to_string(),
        delivery,
        text: String::new(),
        sender: None,
        in_reply_to: None,
    }
}

fn gate(live: bool, in_flight: bool) -> RunGate {
    RunGate {
        session: at(CHILD),
        incarnation: 2,
        live,
        in_flight,
    }
}

fn carried(turn: &QueueTurn) -> Vec<&str> {
    turn.message_ids.iter().map(String::as_str).collect()
}

fn children(of: &[&str]) -> Vec<Child> {
    of.iter()
        .map(|session| Child {
            session: Some(at(session)),
            root: format!("/w/{session}"),
            internal: false,
        })
        .collect()
}

// -------------------------------------------------------------- delivery

/// An idle live run is given every pending message in one wake turn keyed by the message that
/// starts it, addressed to the run's own cover.
#[test]
fn an_idle_run_is_given_every_pending_message_keyed_by_the_first() {
    let pending = [
        message("w1", Delivery::Wake),
        message("s1", Delivery::Steer),
        message("w2", Delivery::Wake),
    ];
    let turn = deliver(&gate(true, false), &pending).unwrap();
    assert_eq!(turn.key, "send:w1");
    assert_eq!(turn.cover, run_cover(CHILD, 2));
    assert_eq!(turn.project_id, "calm-otter");
    assert_eq!(carried(&turn.command), ["w1", "s1", "w2"]);
    assert_eq!(turn.command.delivery, TurnDelivery::Wake);
    assert_eq!(turn.command_id(), sessions::command_id("send:w1"));
}

/// With no pending messages nothing is delivered, whether or not a turn is in flight.
#[test]
fn nothing_pending_delivers_nothing() {
    assert_eq!(deliver(&gate(true, false), &[]), None);
    assert_eq!(deliver(&gate(true, true), &[]), None);
}

/// While a turn is in flight only the first steer, urgent or interrupt message is delivered, alone,
/// and a pending wake waits for the turn's end.
#[test]
fn a_turn_in_flight_is_given_the_first_message_that_acts_on_it_alone() {
    let pending = [
        message("w1", Delivery::Wake),
        message("s1", Delivery::Steer),
        message("i1", Delivery::Interrupt),
    ];
    let turn = deliver(&gate(true, true), &pending).unwrap();
    assert_eq!(turn.key, "send:s1");
    assert_eq!(carried(&turn.command), ["s1"]);
    assert_eq!(turn.command.delivery, TurnDelivery::Steer);
    let waiting = [message("w1", Delivery::Wake)];
    assert_eq!(deliver(&gate(true, true), &waiting), None);
}

/// A message that acts on a turn in flight is told to the run under its own delivery kind and with
/// its sender as the requester.
#[test]
fn a_message_that_acts_on_the_turn_in_flight_carries_its_delivery_and_sender() {
    for (delivery, turn_delivery) in [
        (Delivery::Steer, TurnDelivery::Steer),
        (Delivery::Urgent, TurnDelivery::Urgent),
        (Delivery::Interrupt, TurnDelivery::Interrupt),
    ] {
        let sent = PendingMessage {
            sender: Some(at(OWNER)),
            ..message("a1", delivery)
        };
        let turn = deliver(&gate(true, true), &[sent]).unwrap();
        assert_eq!(turn.command.delivery, turn_delivery);
        assert_eq!(
            turn.command.requester,
            Some(runs::Requester {
                project_id: "calm-otter".to_string(),
                session: OWNER.to_string()
            })
        );
    }
}

/// With no live run no turn is queued, since the wake is owed an incarnation whose start runs the
/// policy again.
#[test]
fn no_turn_is_queued_without_a_live_run() {
    let pending = [message("w1", Delivery::Wake)];
    assert_eq!(deliver(&gate(false, false), &pending), None);
}

/// Re-running the delivery policy over the same state answers the same keyed turn, so the run
/// answers it DUPLICATE.
#[test]
fn the_same_state_gives_the_same_keyed_turn() {
    let pending = [
        message("w1", Delivery::Wake),
        message("s1", Delivery::Steer),
    ];
    assert_eq!(
        deliver(&gate(true, false), &pending),
        deliver(&gate(true, false), &pending)
    );
    assert_eq!(
        deliver(&gate(true, false), &pending)
            .unwrap()
            .command
            .delivery,
        TurnDelivery::Wake
    );
}

// --------------------------------------------------------------- cascade

/// An owner's close yields one close per child it holds, each keyed by owner and child and
/// addressed to the child's session.
#[test]
fn an_owners_close_closes_each_child_it_holds() {
    let closes = cascade(&at(OWNER), &children(&[CHILD, OTHER]));
    let keys: Vec<&str> = closes.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            format!("cascade:{OWNER}:{CHILD}"),
            format!("cascade:{OWNER}:{OTHER}")
        ]
    );
    assert_eq!(closes[0].cover, session_cover(CHILD).unwrap());
    assert_eq!(
        closes[0].command,
        CloseSession {
            cause: "owner-closed".to_string(),
            requester: None,
        }
    );
}

/// A child's close is told to its owner as the child ending, keyed by owner and child and carrying
/// the cause.
#[test]
fn a_childs_close_ends_it_on_its_owner() {
    let end = child_ended(
        &at(CHILD),
        &at(OWNER),
        &SessionClosed {
            cause: "owner-closed".to_string(),
            requester: None,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(end.key, format!("child-ended:{OWNER}:{CHILD}"));
    assert_eq!(end.cover, session_cover(OWNER).unwrap());
    assert_eq!(end.command.child, Some(at(CHILD)));
    assert_eq!(end.command.cause, "owner-closed");
}

// ---------------------------------------------------------------- notice

fn ended(notice_parent: bool) -> IncarnationEnded {
    IncarnationEnded {
        incarnation: 3,
        cause: "runner-exit".to_string(),
        notice_parent,
        ..Default::default()
    }
}

/// A child's end that notices its parent mails the owner a wake keyed by child and incarnation, and
/// nothing is sent when the owner takes no wake, the end does not notice the parent, or no
/// deliveries are offered.
#[test]
fn a_childs_end_wakes_its_owner_keyed_by_the_child_and_incarnation() {
    let every = [Delivery::Wake, Delivery::Steer, Delivery::Interrupt];
    let sent = notice(&at(CHILD), "kid", &at(OWNER), &ended(true), &every).unwrap();
    assert_eq!(sent.key, format!("notice:{CHILD}:3"));
    assert_eq!(sent.command.message_id, sent.key);
    assert_eq!(sent.command.delivery, Delivery::Wake);
    assert_eq!(sent.command.requester, None);
    assert_eq!(sent.cover, session_cover(OWNER).unwrap());
    assert!(sent.command.text.contains("kid"));
    assert_eq!(
        notice(
            &at(CHILD),
            "kid",
            &at(OWNER),
            &ended(true),
            &[Delivery::Steer]
        ),
        None,
        "an owner that takes no wake is told nothing"
    );
    assert_eq!(
        notice(&at(CHILD), "kid", &at(OWNER), &ended(true), &[]),
        None
    );
    assert_eq!(
        notice(&at(CHILD), "kid", &at(OWNER), &ended(false), &every),
        None
    );
}

// ------------------------------------------------------------- the drain

/// A draining daemon steers a busy child with the approved guidance as a steer keyed by child and
/// run, and gives none to an engine that takes no steer.
#[test]
fn the_drains_guidance_is_a_steer_to_the_child_keyed_by_its_run() {
    let every = [Delivery::Wake, Delivery::Steer, Delivery::Interrupt];
    let sent = drain_guidance(&at(CHILD), 2, &every).unwrap();
    assert_eq!(sent.key, format!("drain:{CHILD}:2"));
    assert_eq!(sent.command.message_id, sent.key);
    assert_eq!(sent.command.delivery, Delivery::Steer);
    assert_eq!(sent.command.text, DRAIN_GUIDANCE);
    assert_eq!(
        DRAIN_GUIDANCE,
        "ctxloom is being upgraded: finish the step you are on and end your turn; \
         you will be resumed in this conversation."
    );
    assert_eq!(sent.command.requester, None);
    assert_eq!(sent.cover, session_cover(CHILD).unwrap());
    assert_eq!(sent.project_id, "calm-otter");
    assert_eq!(
        drain_guidance(&at(CHILD), 2, &[Delivery::Wake, Delivery::Interrupt]),
        None,
        "an engine that takes no steer is given none"
    );
}

// ---------------------------------------------------------------- launch

fn admitted() -> Admission {
    Admission {
        child: SessionRef {
            project_id: "far-heron".to_string(),
            session: CHILD.to_string(),
        },
        child_root: "/work/far".to_string(),
        output_dir: "/work/out/kid".to_string(),
        depth: 1,
    }
}

fn launched() -> AgentLaunch {
    AgentLaunch {
        owner: Some(at(OWNER)),
        harp: "kid".to_string(),
        engine: "opencode".to_string(),
        ..AgentLaunch::default()
    }
}

/// A launch claims the child's name and mints the child in the target project's store for its
/// owner, with both rooted on the same stream and keyed by owner and child.
#[test]
fn a_launch_mints_the_child_in_the_target_store_for_its_owner() {
    let mint = launch(&at(OWNER), &admitted(), &launched()).unwrap();
    assert_eq!(mint.claim.project_id, "far-heron");
    assert_eq!(mint.claim.key, format!("claim:{OWNER}:{CHILD}"));
    // Slice 2 B3: the name's claim is rooted where its session is, on the
    // UUIDv5 of the name.
    assert_eq!(mint.claim.cover.root, mint.mint.cover.root);
    assert_eq!(mint.claim.cover.domain, sessions::NAMES_DOMAIN);
    assert_eq!(mint.claim.command.session, CHILD);
    assert_eq!(mint.mint.key, format!("mint:{OWNER}:{CHILD}"));
    assert_eq!(mint.mint.cover, session_cover(CHILD).unwrap());
    assert_eq!(
        mint.mint.command,
        MintSession {
            harp: "kid".to_string(),
            project_id: "far-heron".to_string(),
            project_dir: "/work/far".to_string(),
            // The folder its admission was stamped with, which the mint keeps.
            output_dir: "/work/out/kid".to_string(),
            engine: "opencode".to_string(),
            origin: Origin::Agent,
            started_at: None,
            depth: 1,
            owner: Some(at(OWNER)),
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        }
    );
}

/// A launched title rides to the child's mint, and a launch with none mints a child with none.
#[test]
fn the_launch_policy_mints_the_child_with_its_launched_title() {
    let titled = AgentLaunch {
        title: Some("port the parser".to_string()),
        ..launched()
    };
    let mint = launch(&at(OWNER), &admitted(), &titled).unwrap();
    assert_eq!(mint.mint.command.title.as_deref(), Some("port the parser"));
    let plain = launch(&at(OWNER), &admitted(), &launched()).unwrap();
    assert_eq!(plain.mint.command.title, None);
}

/// The runtime and workspace a launch named ride to the child's mint as given, and a launch naming
/// none mints a child naming none.
#[test]
fn the_launch_policy_mints_the_child_with_the_axes_its_launch_named() {
    let named = AgentLaunch {
        runtime: "container-rootless".to_string(),
        workspace: "worktree".to_string(),
        ..launched()
    };
    let mint = launch(&at(OWNER), &admitted(), &named).unwrap();
    assert_eq!(mint.mint.command.runtime, "container-rootless");
    assert_eq!(mint.mint.command.workspace, "worktree");
    let plain = launch(&at(OWNER), &admitted(), &launched()).unwrap();
    assert_eq!(
        (
            plain.mint.command.runtime.as_str(),
            plain.mint.command.workspace.as_str()
        ),
        ("", "")
    );
}

/// A refused launch is recorded on the owner's stream keyed by owner and child, carrying the child
/// and the refusal reason.
#[test]
fn a_refused_launch_is_recorded_on_the_owner_keyed_by_both() {
    let failed = launch_failed(&at(OWNER), &at(CHILD), "sessions-names-taken").unwrap();
    assert_eq!(failed.external_id, format!("launch-failed:{OWNER}:{CHILD}"));
    assert_eq!(failed.cover, session_cover(OWNER).unwrap());
    assert_eq!(failed.fact.child, Some(at(CHILD)));
    assert_eq!(failed.fact.reason, "sessions-names-taken");
}

// --------------------------------------------------------------- destroy

/// A destroy closes each child under an owner-destroyed cause and tells the owner to forget the
/// destroyed session, and an unowned session has nothing to forget.
#[test]
fn a_destroy_closes_the_children_and_tells_the_owner_to_forget() {
    let plan = destroy(&at(CHILD), Some(&at(OWNER)), &children(&[OTHER]));
    assert_eq!(plan.close.len(), 1);
    assert_eq!(
        plan.close[0].key,
        format!("owner-destroyed:{CHILD}:{OTHER}")
    );
    assert_eq!(plan.close[0].command.cause, "owner-destroyed");
    let forget = plan.forget.unwrap();
    assert_eq!(forget.key, format!("destroy:{CHILD}"));
    assert_eq!(forget.cover, session_cover(OWNER).unwrap());
    assert_eq!(forget.command.child, Some(at(CHILD)));
    assert_eq!(destroy(&at(OWNER), None, &[]).forget, None);
}

// ------------------------------------------------------------- the races

/// A child session's stream, minted for `OWNER`.
fn child_stream() -> Harness<SessionAggregate> {
    let mut registry = Registry::new();
    registry
        .aggregate::<SessionAggregate>(SessionAggregate::default)
        .unwrap();
    let mut harness = Harness::new(registry, session_cover(CHILD).unwrap())
        .with_samples(Samples::starting_at(100));
    let mint: SessionCommand = MintSession {
        harp: "kid".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/w".to_string(),
        output_dir: String::new(),
        engine: "claude-code".to_string(),
        origin: Origin::Agent,
        started_at: None,
        depth: 1,
        owner: Some(at(OWNER)),
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    }
    .into();
    harness.when(mint).result().unwrap();
    harness
}

/// What `book` recorded on the stream: its events, or `None` for a
/// DUPLICATE.
fn sent(
    harness: &mut Harness<SessionAggregate>,
    book: angzarr_embedded::v1::CommandBook,
) -> Option<Vec<SessionEvent>> {
    match harness.when_book(book).handled().expect("not refused") {
        Handled::Applied(recorded) => Some(
            recorded
                .books()
                .iter()
                .flat_map(|book| &book.pages)
                .filter_map(|page| match &page.body {
                    Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                        Some(SessionEvent::from_any(any).unwrap())
                    }
                    _ => None,
                })
                .collect(),
        ),
        Handled::Duplicate(..) => None,
    }
}

/// When the owner's cascade and its destroy race to close one child, the child closes once, the
/// second records nothing, and the cascade's redelivery is a DUPLICATE.
#[test]
fn a_cascade_racing_a_destroy_and_its_redelivery_close_the_child_once() {
    let mut child = child_stream();
    let held = children(&[CHILD]);
    let by_cascade = cascade(&at(OWNER), &held).remove(0);
    let by_destroy = destroy(&at(OWNER), None, &held).close.remove(0);
    let first = sent(&mut child, by_cascade.book()).unwrap();
    assert!(
        matches!(first.as_slice(), [SessionEvent::SessionClosed(c)] if c.cause == "owner-closed")
    );
    assert_eq!(sent(&mut child, by_destroy.book()), Some(Vec::new()));
    assert_eq!(sent(&mut child, by_cascade.book()), None, "a duplicate");
}

/// A notice redelivered after the daemon re-ran the policy from the start is one message, the
/// second send a DUPLICATE.
#[test]
fn a_notice_redelivered_is_one_message() {
    let mut owner = child_stream();
    let every = [Delivery::Wake, Delivery::Steer, Delivery::Interrupt];
    // The notice goes to the harness's stream (the child's own here: the
    // stream does not matter to the key; its sender is the user).
    let mut sent_notice = notice(&at(OTHER), "kid", &at(OWNER), &ended(true), &every).unwrap();
    sent_notice.cover = session_cover(CHILD).unwrap();
    let first = sent(&mut owner, sent_notice.book()).unwrap();
    assert!(
        matches!(first.as_slice(), [SessionEvent::MessageSent(m)] if m.message_id == sent_notice.key)
    );
    assert_eq!(sent(&mut owner, sent_notice.book()), None);
}

/// The notice to an owner is recorded even when the owner has no watch open, while the drain's
/// guidance to a child is not.
#[test]
fn only_the_owners_notice_is_recorded_for_an_owner_nobody_watches() {
    let every = [Delivery::Wake, Delivery::Steer, Delivery::Interrupt];
    let told = notice(&at(OTHER), "kid", &at(OWNER), &ended(true), &every).unwrap();
    assert!(told.command.record_unwakeable);
    let guided = drain_guidance(&at(CHILD), 2, &every).unwrap();
    assert!(!guided.command.record_unwakeable);
}

// ------------------------------------------------- who a message is from

/// A message the daemon minted (a notice or the drain's guidance) is recognised by its id prefix,
/// and ids a user could send are not.
#[test]
fn a_message_the_daemon_minted_is_told_by_its_id() {
    let every = [Delivery::Wake, Delivery::Steer, Delivery::Interrupt];
    let ended_run = ended(true);
    let notice_id = notice(&at(CHILD), "kid", &at(OWNER), &ended_run, &every)
        .unwrap()
        .command
        .message_id;
    let drain_id = drain_guidance(&at(CHILD), 2, &every)
        .unwrap()
        .command
        .message_id;
    assert!(is_daemon_message(&notice_id), "{notice_id}");
    assert!(is_daemon_message(&drain_id), "{drain_id}");
    assert!(is_daemon_message("notice:a:1:rehost-budget"));
    for user in [
        "",
        "m1",
        "notices",
        "xnotice:a",
        "NOTICE:a",
        "drains:a",
        " drain:a",
    ] {
        assert!(!is_daemon_message(user), "{user:?}");
    }
}
