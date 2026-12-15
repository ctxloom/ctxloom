//! A session stream recorded before the upgrade holds `MessageSent` events
//! whose delivery is the retired inform. Every reader of it is handed a
//! marked wake, and without the rule the same stream is refused.

use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
use angzarr_embedded::v1::{event_page, Cover, EventPage, Uuid};
use angzarr_embedded::{Any, Registry, Stream};

use prost::Message;

use super::{session_upcaster, INFORM_RECAST_NOTE, RECAST_TITLE_ATTEMPT};
use crate::{
    failures_for, Delivery, Face, MessageSent, SendMessage, SessionAggregate, SessionEvent,
    TitleFailed, TitleFailureKind, SESSION_DOMAIN,
};

/// The session aggregate as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::Session<SessionAggregate>;

fn cover() -> Cover {
    Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([7; 16])),
        edition: None,
    }
}

/// The registry of the domain as the daemon registers it.
fn registry() -> Registry {
    let mut registry = Registry::new();
    crate::register_session(&mut registry, SessionAggregate::default).unwrap();
    registry
        .upcast_with(SESSION_DOMAIN, session_upcaster())
        .unwrap();
    registry
}

/// The registry before the rule: the aggregate with no upcaster.
fn registry_without_the_rule() -> Registry {
    let mut registry = Registry::new();
    crate::register_session(&mut registry, SessionAggregate::default).unwrap();
    registry
}

fn page(sequence: u64, event: &impl prost::Name) -> EventPage {
    let mut page = super::recorded_inform(sequence, "", "");
    page.body = Some(event_page::Body::Event(Any {
        type_url: event.type_url_of(),
        value: prost::Message::encode_to_vec(event).into(),
    }));
    page
}

trait TypeUrlOf {
    fn type_url_of(&self) -> String;
}

impl<N: prost::Name> TypeUrlOf for N {
    fn type_url_of(&self) -> String {
        N::type_url()
    }
}

fn sent_in(stream: &Stream<Adapter>) -> Vec<MessageSent> {
    stream
        .events()
        .iter()
        .filter_map(|envelope| match envelope.event() {
            SessionEvent::MessageSent(sent) => Some(sent.clone()),
            _ => None,
        })
        .collect()
}

/// A stream recorded before the upgrade replays with the inform read as a
/// wake whose text opens with the note: the aggregate's own load.
#[test]
fn an_old_inform_replays_as_a_wake_marked_as_one_once_an_inform() {
    let pages = [super::recorded_inform(0, "m1", "the tests pass")];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert_eq!(
        sent_in(&stream),
        [MessageSent {
            message_id: "m1".to_string(),
            delivery: Delivery::Wake,
            text: format!("{INFORM_RECAST_NOTE}\nthe tests pass"),
            sender: None,
            in_reply_to: None,
            run: 0,
            face: Face::Driven,
            engine: String::new(),
            sender_turn: None,
            settled: true,
            requested: None,
        }]
    );
}

/// The rule is what makes the stream readable: the same pages, no rule, are
/// refused (the domain has no such delivery).
#[test]
fn without_the_rule_the_same_stream_is_refused() {
    let pages = [super::recorded_inform(0, "m1", "the tests pass")];
    let refused = block_on_ready(Stream::<Adapter>::replay(
        cover(),
        &pages,
        &registry_without_the_rule(),
    ));
    assert!(refused.is_err(), "an inform is no delivery of this domain");
}

/// A command's load of the stream goes through the rule too: the kernel
/// replays the stored inform to decide the next message.
#[test]
fn a_command_loads_a_stream_holding_an_old_inform() {
    let mut harness: Harness<Adapter> =
        Harness::new(registry(), cover()).with_samples(Samples::starting_at(100));
    harness
        .when(crate::aggregate::tests::mint(crate::aggregate::tests::HARP))
        .result()
        .unwrap();
    let head = harness.pages().len() as u64;
    plant(
        &harness,
        head,
        super::recorded_inform(head, "old", "from before"),
    );
    let sent = harness.when(SendMessage {
        message_id: "new".to_string(),
        delivery: Delivery::Wake,
        text: "after".to_string(),
        requester: None,
        in_reply_to: None,
        record_unwakeable: true,
        sender_turn: None,
        notice_of: None,
    });
    assert!(sent.result().is_ok(), "the stream with an old inform loads");
}

/// Everything but an inform is read as stored: a wake keeps its text, and an
/// event of another type is the same bytes.
#[test]
fn a_wake_and_other_events_are_read_as_stored() {
    let wake = MessageSent {
        message_id: "m2".to_string(),
        delivery: Delivery::Wake,
        text: "now".to_string(),
        sender: None,
        in_reply_to: None,
        run: 0,
        face: Face::Driven,
        engine: String::new(),
        sender_turn: None,
        settled: false,
        requested: None,
    };
    let pages = [page(
        0,
        &sessions_proto::v1::MessageSent::from(wake.clone()),
    )];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert_eq!(sent_in(&stream), [wake]);
}

/// A message recorded in the current shape keeps its run, face and engine
/// when read: no payload carries a version stamp, so every `MessageSent` is
/// read through the step of version 0, which must carry what version 0 never
/// had.
#[test]
fn a_message_in_the_current_shape_keeps_its_run_face_and_engine() {
    let current = MessageSent {
        message_id: "m3".to_string(),
        delivery: Delivery::Steer,
        text: "now".to_string(),
        sender: None,
        in_reply_to: None,
        run: 2,
        face: Face::Terminal,
        engine: "claude-code".to_string(),
        sender_turn: None,
        settled: false,
        requested: None,
    };
    let pages = [page(
        0,
        &sessions_proto::v1::MessageSent::from(current.clone()),
    )];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert_eq!(sent_in(&stream), [current]);
}

/// A message recorded lowered (what was asked beside what was delivered) keeps both when read:
/// every `MessageSent` is read through version 0, which must carry the field.
#[test]
fn a_message_keeps_the_delivery_that_was_asked_when_it_was_lowered() {
    let lowered = MessageSent {
        message_id: "m5".to_string(),
        delivery: Delivery::Steer,
        text: "now".to_string(),
        sender: None,
        in_reply_to: None,
        run: 1,
        face: Face::Driven,
        engine: "opencode".to_string(),
        sender_turn: None,
        settled: false,
        requested: Some(Delivery::Urgent.into()),
    };
    let pages = [page(
        0,
        &sessions_proto::v1::MessageSent::from(lowered.clone()),
    )];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert_eq!(sent_in(&stream), [lowered]);
}

/// A message recorded before the turn stamp existed (its bytes hold no turn)
/// is read with none, so it names no turn; one recorded with the stamp keeps
/// it, though every `MessageSent` is read through version 0.
#[test]
fn a_message_keeps_the_turn_stamp_it_was_recorded_with_and_one_before_it_has_none() {
    let stamped = MessageSent {
        message_id: "m4".to_string(),
        delivery: Delivery::Wake,
        text: "done".to_string(),
        sender: None,
        in_reply_to: None,
        run: 1,
        face: Face::Driven,
        engine: "claude-code".to_string(),
        sender_turn: Some(crate::SenderTurn {
            incarnation: 2,
            turn: 9,
        }),
        settled: false,
        requested: None,
    };
    let unstamped = MessageSent {
        message_id: "m5".to_string(),
        sender_turn: None,
        ..stamped.clone()
    };
    let pages = [
        page(0, &sessions_proto::v1::MessageSent::from(stamped.clone())),
        page(1, &sessions_proto::v1::MessageSent::from(unstamped.clone())),
    ];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert_eq!(sent_in(&stream), [stamped, unstamped]);
}

const RETITLE: &str = "r1";
const REASON: &str = "titler ended without an answer";

/// The page 5c38e635a recorded: a `TitleFailed` of the two fields it had, so
/// the wire kind and attempt are the zero of a field never written.
fn recorded_old_title_failed(sequence: u64) -> EventPage {
    page(
        sequence,
        &sessions_proto::v0::TitleFailed {
            retitle: RETITLE.to_string(),
            reason: REASON.to_string(),
            attempt: 0,
            kind: 0,
            inputs: String::new(),
        },
    )
}

fn title_failures_in(stream: &Stream<Adapter>) -> Vec<TitleFailed> {
    stream
        .events()
        .iter()
        .filter_map(|envelope| match envelope.event() {
            SessionEvent::TitleFailed(failed) => Some(failed.clone()),
            _ => None,
        })
        .collect()
}

/// The stream the user holds: refused without the rule (the reported
/// `UnknownEnum` on kind), read with it as a terminal failure of attempt one.
#[test]
fn an_old_title_failed_is_refused_without_the_rule() {
    let pages = [recorded_old_title_failed(0)];
    let refused = block_on_ready(Stream::<Adapter>::replay(
        cover(),
        &pages,
        &registry_without_the_rule(),
    ));
    assert!(refused.is_err(), "kind 0 is no kind of this domain");
}

/// An old title-failed event replays as a first attempt that needs a change.
#[test]
fn an_old_title_failed_replays_as_a_first_attempt_needing_a_change() {
    let pages = [recorded_old_title_failed(0)];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert_eq!(
        title_failures_in(&stream),
        [TitleFailed {
            retitle: RETITLE.to_string(),
            reason: REASON.to_string(),
            attempt: RECAST_TITLE_ATTEMPT,
            kind: TitleFailureKind::NeedsChange,
            inputs: String::new(),
        }]
    );
}

/// The fold agrees: one failure held, terminal, so the next attempt for the
/// same retitle is the second.
#[test]
fn an_old_title_failed_folds_as_one_failure_needing_a_change() {
    let pages = [recorded_old_title_failed(0)];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    let state = stream.state().state();
    assert_eq!(failures_for(state, RETITLE), RECAST_TITLE_ATTEMPT);
    assert_eq!(
        state.title_failure_kind,
        i32::from(sessions_proto::v1::TitleFailureKind::NeedsChange)
    );
}

/// A failure recorded with a kind is current: read as stored.
#[test]
fn a_current_title_failed_is_read_as_stored() {
    let current = TitleFailed {
        retitle: RETITLE.to_string(),
        reason: REASON.to_string(),
        attempt: 2,
        kind: TitleFailureKind::Retryable,
        inputs: "names".to_string(),
    };
    let pages = [page(
        0,
        &sessions_proto::v1::TitleFailed::from(current.clone()),
    )];
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert_eq!(title_failures_in(&stream), [current]);
}

fn plant(harness: &Harness<Adapter>, head: u64, page: EventPage) {
    use angzarr_embedded::{EventStore, StreamRef, Write};
    let stream = StreamRef::try_from(harness.cover()).unwrap();
    angzarr_embedded::testing::block_on_ready(harness.store().inner().write(Write::append(
        stream.aggregate,
        stream,
        head,
        &[page],
    )))
    .unwrap();
}

fn any_of<N: prost::Name + prost::Message>(event: &N) -> Any {
    Any {
        type_url: N::type_url(),
        value: event.encode_to_vec().into(),
    }
}

/// What is current is not re-encoded: the bytes come back as stored, here with
/// an unknown field a decode and encode would drop.
#[test]
fn current_versions_come_back_byte_identical() {
    let mut failed = any_of(&sessions_proto::v1::TitleFailed {
        retitle: RETITLE.to_string(),
        reason: REASON.to_string(),
        attempt: 3,
        kind: sessions_proto::v1::TitleFailureKind::Retryable.into(),
        inputs: String::new(),
    });
    {
        let mut bytes = failed.value.to_vec();
        bytes.extend_from_slice(&[0x78, 0x01]);
        failed.value = bytes.into();
    }
    assert_eq!(super::title_failed().recast(&failed).unwrap(), failed);

    let mut sent = any_of(&sessions_proto::v1::MessageSent {
        message_id: "m".to_string(),
        delivery: sessions_proto::v1::Delivery::Wake.into(),
        text: "now".to_string(),
        sender: None,
        in_reply_to: None,
        run: 0,
        face: sessions_proto::v1::Face::Driven.into(),
        engine: String::new(),
        sender_turn: None,
        settled: false,
        requested: None,
    });
    {
        let mut bytes = sent.value.to_vec();
        bytes.extend_from_slice(&[0x78, 0x01]);
        sent.value = bytes.into();
    }
    assert_eq!(super::message_sent().recast(&sent).unwrap(), sent);

    // SessionMinted is read through version 0 on every read (its stored
    // payloads carry no stamp), so a field its version 0 does not carry would
    // be silently dropped. The literal names EVERY field with no `..Default`:
    // a field added to the event stops this compiling, and the round trip
    // then proves version 0 carries it.
    let mut minted = any_of(&sessions_proto::v1::SessionMinted {
        harp: "s".to_string(),
        project_id: "p".to_string(),
        project_dir: "/proj".to_string(),
        output_dir: "/out".to_string(),
        engine: "claude".to_string(),
        origin: 2,
        started_at: Some(angzarr_embedded::Timestamp {
            seconds: 100,
            nanos: 7,
        }),
        depth: 3,
        owner: Some(sessions_proto::v1::SessionRef::default()),
        workspace: "worktree".to_string(),
        title: Some("a title".to_string()),
        runtime: "host".to_string(),
    });
    {
        let mut bytes = minted.value.to_vec();
        bytes.extend_from_slice(&[0x78, 0x01]);
        minted.value = bytes.into();
    }
    assert_eq!(super::session_minted().recast(&minted).unwrap(), minted);
}

/// A stamp-less payload of the typed shape keeps what it holds: read as version
/// 0, a retryable second attempt is still a retryable second attempt.
#[test]
fn a_typed_title_failed_read_as_version_zero_keeps_its_kind_and_attempt() {
    let typed = any_of(&sessions_proto::v1::TitleFailed {
        retitle: RETITLE.to_string(),
        reason: REASON.to_string(),
        attempt: 2,
        kind: sessions_proto::v1::TitleFailureKind::Retryable.into(),
        inputs: "names".to_string(),
    });
    let read = super::title_failed().recast(&typed).unwrap();
    let read = sessions_proto::v1::TitleFailed::decode(&read.value[..]).unwrap();
    assert_eq!(read.attempt, 2);
    assert_eq!(
        read.kind,
        i32::from(sessions_proto::v1::TitleFailureKind::Retryable)
    );
    assert_eq!(read.inputs, "names");
}

// ------------------------------------------------ SessionMinted.workspace
//
// A session minted before the workspace axis was recorded holds no workspace
// field; its axis was `none`. The probe reads only the wire field the axis
// lives on (tag 10), so these tests say what is STORED, whatever the current
// Rust type of the field is.

#[derive(Clone, PartialEq, prost::Message)]
struct MintedWorkspaceProbe {
    #[prost(string, tag = "1")]
    harp: String,
    #[prost(string, optional, tag = "10")]
    workspace: Option<String>,
}

fn minted_any(workspace: Option<&str>) -> Any {
    Any {
        type_url: <sessions_proto::v0::SessionMinted as prost::Name>::type_url(),
        value: MintedWorkspaceProbe {
            harp: "s".to_string(),
            workspace: workspace.map(str::to_string),
        }
        .encode_to_vec()
        .into(),
    }
}

fn workspace_after_upcast(workspace: Option<&str>) -> Option<String> {
    let read = session_upcaster()
        .upcast_event(&minted_any(workspace))
        .unwrap();
    MintedWorkspaceProbe::decode(&read.value[..])
        .unwrap()
        .workspace
}

/// Pins: a SessionMinted with no workspace is read with the axis `none`.
#[test]
fn a_minted_without_a_workspace_is_read_as_none() {
    assert_eq!(workspace_after_upcast(None), Some("none".to_string()));
}

/// Pins: a recorded axis is read as recorded.
#[test]
fn a_minted_with_a_workspace_keeps_it() {
    assert_eq!(
        workspace_after_upcast(Some("worktree")),
        Some("worktree".to_string())
    );
}

/// The field numbers a protobuf message type has, found by probing: a payload holding field `n`
/// (as a varint and as a length-delimited string) is either refused (the field's wire type is
/// another) or read and kept when `n` is a field, and skipped (unknown) when it is not.
fn field_numbers<M: Message + Default>() -> std::collections::BTreeSet<u32> {
    (1u32..=96)
        .filter(|tag| {
            let mut bytes = Vec::new();
            prost::encoding::encode_varint(u64::from(tag << 3 | 2), &mut bytes);
            bytes.extend([1, b'a']);
            let mut tag_varint = Vec::new();
            prost::encoding::encode_varint(u64::from(tag << 3), &mut tag_varint);
            tag_varint.push(1);
            [tag_varint, bytes]
                .iter()
                .any(|payload| match M::decode(&payload[..]) {
                    Err(_) => true,
                    Ok(read) => !read.encode_to_vec().is_empty(),
                })
        })
        .collect()
}

/// Every payload is read through version 0 (none is stamped), so the frozen type of version 0 must
/// know every field the current message has, or a field added later is silently dropped on read:
/// one guard per registry.
#[test]
fn test_each_registrys_version_0_covers_the_current_messages_fields() {
    let covers = |current: std::collections::BTreeSet<u32>, v0: std::collections::BTreeSet<u32>| {
        current.difference(&v0).copied().collect::<Vec<u32>>()
    };
    assert_eq!(
        covers(
            field_numbers::<sessions_proto::v1::MessageSent>(),
            field_numbers::<super::MessageSentV0>()
        ),
        Vec::<u32>::new(),
        "MessageSent fields version 0 does not carry"
    );
    assert_eq!(
        covers(
            field_numbers::<sessions_proto::v1::TitleFailed>(),
            field_numbers::<super::TitleFailedV0>()
        ),
        Vec::<u32>::new(),
        "TitleFailed fields version 0 does not carry"
    );
    assert_eq!(
        covers(
            field_numbers::<sessions_proto::v1::SessionMinted>(),
            field_numbers::<super::SessionMintedV0>()
        ),
        Vec::<u32>::new(),
        "SessionMinted fields version 0 does not carry"
    );
}

/// The probe itself finds a field: a type with fewer fields than another is shown not to cover it.
#[test]
fn test_the_field_probe_tells_a_missing_field() {
    let current = field_numbers::<sessions_proto::v1::MessageSent>();
    assert!(current.contains(&9), "sender_turn is field 9: {current:?}");
    let v0 = field_numbers::<super::MessageSentV0>();
    assert!(v0.contains(&9));
    assert!(!v0.contains(&12), "no field 12: {v0:?}");
    let first = field_numbers::<sessions_proto::v1::SenderTurn>();
    assert!(!first.contains(&3), "a type with two fields has no field 3");
}

// ------------------------------------------------ MessageSent.settled

/// A message as main wrote it: fields 1-5 only, a wake, no face.
fn main_message(sequence: u64, id: &str) -> EventPage {
    let stored = super::MessageSentV0 {
        message_id: id.to_string(),
        delivery: sessions_proto::v1::Delivery::Wake.into(),
        text: "hello".to_string(),
        sender: None,
        in_reply_to: None,
        run: 0,
        face: 0,
        engine: String::new(),
        sender_turn: None,
        settled: false,
        requested: None,
    };
    let mut page = super::recorded_inform(sequence, id, "");
    page.body = Some(event_page::Body::Event(Any {
        type_url: <sessions_proto::v0::MessageSent as prost::Name>::type_url(),
        value: stored.encode_to_vec().into(),
    }));
    page
}

fn minted(owner: Option<&str>) -> EventPage {
    page(
        0,
        &sessions_proto::v1::SessionMinted {
            harp: "calm-otter".to_string(),
            engine: "claude-code".to_string(),
            owner: owner.map(|session| sessions_proto::v1::SessionRef {
                session: session.to_string(),
                ..Default::default()
            }),
            origin: sessions_proto::v1::Origin::Session.into(),
            workspace: "none".to_string(),
            ..Default::default()
        },
    )
}

fn unhanded_after(pages: &[EventPage]) -> Vec<String> {
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), pages, &registry())).unwrap();
    stream
        .state()
        .state()
        .unhanded
        .iter()
        .map(|held| held.message_id.clone())
        .collect()
}

/// Rule 6: a child replayed from main's stream holds no record of what its
/// run consumed, so none of the messages main stored is handed to its next
/// run.
#[test]
fn a_main_child_stream_leaves_nothing_unhanded() {
    let pages = [
        minted(Some("owner-1")),
        main_message(1, "m1"),
        main_message(2, "m2"),
    ];
    assert!(unhanded_after(&pages).is_empty());
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert!(sent_in(&stream).iter().all(|sent| sent.settled));
}

/// A primary's messages were consumed by its hook's `MessagesDelivered`, in
/// the same stream: the undelivered ones stay unhanded for its next run.
#[test]
fn a_main_primary_stream_keeps_its_undelivered_messages_unhanded() {
    let delivered = page(
        3,
        &sessions_proto::v1::MessagesDelivered {
            message_ids: vec!["m1".to_string()],
        },
    );
    let pages = [
        minted(None),
        main_message(1, "m1"),
        main_message(2, "m2"),
        delivered,
    ];
    assert_eq!(unhanded_after(&pages), ["m2"]);
}

/// A message this build recorded (a face on it) is not settled, so a child's
/// message sent with no run open still waits for its run.
#[test]
fn a_current_message_is_not_settled_and_a_child_still_waits_for_its_run() {
    let current = sessions_proto::v1::MessageSent {
        message_id: "m1".to_string(),
        delivery: Delivery::Wake.into(),
        text: "now".to_string(),
        face: Face::Driven.into(),
        ..Default::default()
    };
    let pages = [minted(Some("owner-1")), page(1, &current)];
    assert_eq!(unhanded_after(&pages), ["m1"]);
    let stream = block_on_ready(Stream::<Adapter>::replay(cover(), &pages, &registry())).unwrap();
    assert!(!sent_in(&stream)[0].settled);
}

// ------------------------------------------------ the registry check

/// The domain's registry as the daemon builds it passes angzarr's check: no rule takes a type
/// the aggregate holds as current, no two rules take one type, and every chain ends in
/// current types.
#[test]
fn the_upcaster_passes_the_registry_check() {
    let checked = registry().check();
    assert!(checked.is_ok(), "{:?}", checked.err());
}

/// Registering a rule that takes a current type, the old same-type recast, is refused, naming the
/// component and the type (decision 14.155: angzarr refuses an upcaster's problems when it is
/// registered, where `Registry::check` found them before).
#[test]
fn registering_a_rule_taking_a_current_type_is_refused_naming_it() {
    use angzarr_embedded::Misconfigured;
    let mut registry = Registry::new();
    crate::register_session(&mut registry, SessionAggregate::default).unwrap();
    let same_type = "ctxloom.sessions.v1.MessageSent";
    let refused = registry
        .upcast_with(
            SESSION_DOMAIN,
            angzarr_embedded::Upcaster::new("sessions-upcaster", SESSION_DOMAIN).on_event(
                same_type,
                &[same_type],
                |stored| Ok(stored.clone()),
            ),
        )
        .map(drop)
        .expect_err("a current type is taken");
    assert_eq!(
        refused,
        Misconfigured::UpcastFromCurrentType {
            component: "session".to_string(),
            from_type: same_type.to_string(),
        }
    );
}
