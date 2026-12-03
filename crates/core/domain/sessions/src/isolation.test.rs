//! The isolation axes a session carries (the runtime and the workspace): the
//! aggregate RECORDS what it is given and nothing reads it yet. Nothing is
//! required, refused or defaulted here: a launch or a mint that names no axis
//! is accepted as it always was.

use crate::aggregate::tests::{mint, Session, HARP};
use crate::{
    BindEngineSession, ChildProgram, Delivery, IncarnationOwed, LaunchChild, MintSession,
    RecordIncarnationEnded, RehostSession, RequestRetitle, ResumeSession, SendMessage,
    SessionEvent, SessionRef, SetSessionTitle, TargetTrust,
};
use angzarr_embedded::markup::DomainMessage;
use prost::Message;

const ME: &str = "07070707-0707-0707-0707-070707070707";
const OWNER: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
const STRANGER: &str = "0b0b0b0b-0b0b-0b0b-0b0b-0b0b0b0b0b0b";

fn at(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

fn launch(runtime: &str, workspace: &str) -> LaunchChild {
    LaunchChild {
        child_project_id: "calm-otter".to_string(),
        child_session: "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c".to_string(),
        child_root: "/work/proj".to_string(),
        harp: "child-harp".to_string(),
        engine: "claude-code".to_string(),
        trust: TargetTrust {
            same_project: true,
            trusted: false,
        },
        delegation_limit: 4,
        requester: Some(at(ME)),
        prompt: "port the parser".to_string(),
        agent: String::new(),
        client_program: ChildProgram::default(),
        settings_places: Vec::new(),
        env: Vec::new(),
        title: None,
        runtime: runtime.to_string(),
        workspace: workspace.to_string(),
    }
}

fn minted_on(runtime: &str, workspace: &str) -> MintSession {
    MintSession {
        runtime: runtime.to_string(),
        workspace: workspace.to_string(),
        ..mint(HARP)
    }
}

fn owed_of(events: &[SessionEvent]) -> IncarnationOwed {
    events
        .iter()
        .find_map(|event| match event {
            SessionEvent::IncarnationOwed(owed) => Some(owed.clone()),
            _ => None,
        })
        .expect("an incarnation was owed")
}

/// Bound its native session and its first run ended: ready to be resumed,
/// re-hosted or woken.
fn ended_on(runtime: &str) -> Session {
    let mut session = Session::new();
    session.run(minted_on(runtime, "")).unwrap();
    session
        .bound(BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
            engine_version: None,
        })
        .unwrap();
    session.fact(
        RecordIncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
        },
        "end:s:1",
    );
    session
}

#[test]
fn a_launch_carries_both_axes_on_the_wire() {
    let sent = launch("container-rootless", "worktree");
    let bytes = sent.to_wire().encode_to_vec();
    let wire = sessions_proto::v1::LaunchChild::decode(bytes.as_slice()).unwrap();
    assert_eq!(
        (wire.runtime.as_str(), wire.workspace.as_str()),
        ("container-rootless", "worktree")
    );
    let read = LaunchChild::try_from(wire).unwrap();
    assert_eq!(read, sent);

    let mut owner = Session::minted();
    let events = owner.run(read).unwrap();
    let [SessionEvent::ChildLaunched(launched)] = &events[..] else {
        panic!("one ChildLaunched, got {events:?}");
    };
    assert_eq!(launched.runtime, "container-rootless");
    assert_eq!(launched.workspace, "worktree");
    let wire =
        sessions_proto::v1::ChildLaunched::decode(launched.to_wire().encode_to_vec().as_slice())
            .unwrap();
    assert_eq!(
        (wire.runtime.as_str(), wire.workspace.as_str()),
        ("container-rootless", "worktree")
    );
}

#[test]
fn mint_records_both_axes_as_given() {
    let mut session = Session::new();
    let events = session
        .run(minted_on("container-rootful", "worktree"))
        .unwrap();
    let SessionEvent::SessionMinted(minted) = &events[0] else {
        panic!("a SessionMinted first, got {events:?}");
    };
    assert_eq!(minted.runtime, "container-rootful");
    assert_eq!(minted.workspace.as_deref(), Some("worktree"));
    assert_eq!(session.state().runtime, "container-rootful");
    assert_eq!(session.state().workspace.as_deref(), Some("worktree"));
}

#[test]
fn incarnation_owed_records_the_runtime_it_is_given() {
    // The mint's own first incarnation carries the runtime it is minted on.
    let mut session = Session::new();
    let events = session.run(minted_on("container-rootless", "")).unwrap();
    assert_eq!(owed_of(&events).runtime, "container-rootless");

    // Every later one carries the session's held runtime: a resume, a
    // re-host and a wake alike.
    let mut session = ended_on("container-rootless");
    let events = session
        .run(ResumeSession {
            harp: HARP.to_string(),
            engine: String::new(),
            workspace: String::new(),
            runtime: String::new(),
        })
        .unwrap();
    assert_eq!(owed_of(&events).runtime, "container-rootless");

    let mut session = ended_on("container-rootful");
    let events = session
        .run(RehostSession {
            recent_rehosts: 0,
            cause: String::new(),
            runtime: String::new(),
        })
        .unwrap();
    assert_eq!(owed_of(&events).runtime, "container-rootful");

    let mut session = ended_on("host");
    session.fact(
        crate::RecordWatchOpened {
            watcher: "mcp:1".to_string(),
        },
        "watch:s:mcp:1:open",
    );
    let events = session
        .run(SendMessage {
            message_id: "m1".to_string(),
            delivery: Delivery::Wake,
            text: "wake".to_string(),
            requester: None,
            in_reply_to: None,
            record_unwakeable: false,
        })
        .unwrap();
    assert_eq!(owed_of(&events).runtime, "host");
}

// A mint that names no axis is still accepted here and records empty axes.
#[test]
fn the_old_behaviour_is_unchanged() {
    let mut session = Session::new();
    let events = session.run(mint(HARP)).unwrap();
    let SessionEvent::SessionMinted(minted) = &events[0] else {
        panic!("a SessionMinted first, got {events:?}");
    };
    // An unnamed workspace reads as none recorded, as it did when the field
    // was optional.
    assert_eq!(minted.workspace, None);
    assert_eq!(minted.runtime, "");
    assert_eq!(session.state().workspace, None);
    assert_eq!(owed_of(&events).runtime, "");

    let mut session = ended_on("");
    session
        .run(ResumeSession {
            harp: HARP.to_string(),
            engine: String::new(),
            workspace: String::new(),
            runtime: String::new(),
        })
        .expect("a session minted without a runtime still resumes");
}

fn owned_session() -> Session {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(at(OWNER)),
            depth: 1,
            ..mint(HARP)
        })
        .unwrap();
    session
}

#[test]
fn set_title_and_retitle_carry_a_requester_that_none_passes() {
    // Absent passes, as for every guarded command: nothing stamps one yet.
    let mut session = owned_session();
    session
        .run(SetSessionTitle {
            title: "a title".to_string(),
            requester: None,
        })
        .unwrap();
    session
        .run(RequestRetitle {
            id: "r1".to_string(),
            requester: None,
        })
        .unwrap();

    // Present, it must be the owner.
    let (code, _) = session
        .run(SetSessionTitle {
            title: "another".to_string(),
            requester: Some(at(STRANGER)),
        })
        .unwrap_err();
    assert_eq!(code, "sessions-not-owner");
    let (code, _) = session
        .run(RequestRetitle {
            id: "r2".to_string(),
            requester: Some(at(STRANGER)),
        })
        .unwrap_err();
    assert_eq!(code, "sessions-not-owner");
    session
        .run(SetSessionTitle {
            title: "the owner's".to_string(),
            requester: Some(at(OWNER)),
        })
        .unwrap();
    session
        .run(RequestRetitle {
            id: "r3".to_string(),
            requester: Some(at(OWNER)),
        })
        .unwrap();
}

#[test]
fn the_proto_key_comment_matches_launch_owner_uid_child_uid() {
    let proto = include_str!("../../../../../proto/ctxloom/sessions/v1/daemon.proto");
    assert!(proto.contains("`launch:<owner uid>:<child uid>`"));
    assert!(!proto.contains("launch:<owner>:<child_root>"));
}

// Design 5.1: both axes are required on every launch, each a word of the
// axes' vocabulary.
#[test]
fn a_launch_without_runtime_is_refused() {
    let mut owner = Session::minted();
    let (code, args) = owner.run(launch("", "none")).unwrap_err();
    assert_eq!(code, "sessions-isolation-axis-invalid");
    assert_eq!(
        (args["axis"].as_str(), args["value"].as_str()),
        ("runtime", "")
    );
}

#[test]
fn a_launch_without_workspace_is_refused() {
    let mut owner = Session::minted();
    let (code, args) = owner.run(launch("host", "")).unwrap_err();
    assert_eq!(code, "sessions-isolation-axis-invalid");
    assert_eq!(
        (args["axis"].as_str(), args["value"].as_str()),
        ("workspace", "")
    );
}

#[test]
fn an_unknown_runtime_or_workspace_is_refused() {
    let mut owner = Session::minted();
    let (code, args) = owner.run(launch("kubernetes", "none")).unwrap_err();
    assert_eq!(code, "sessions-isolation-axis-invalid");
    assert_eq!(args["value"], "kubernetes");
    let (code, args) = owner.run(launch("host", "tmpdir")).unwrap_err();
    assert_eq!(code, "sessions-isolation-axis-invalid");
    assert_eq!(
        (args["axis"].as_str(), args["value"].as_str()),
        ("workspace", "tmpdir")
    );
}

// Design 5.3 link 1 and rank D5: host < container-rootful < container-rootless.
#[test]
fn a_less_contained_child_is_refused() {
    for (owner_runtime, child, allowed) in [
        ("container-rootless", "host", false),
        ("container-rootless", "container-rootful", false),
        ("container-rootful", "host", false),
        ("container-rootless", "container-rootless", true),
        ("container-rootful", "container-rootless", true),
        ("host", "container-rootful", true),
        ("host", "host", true),
        // An owner with no recorded runtime is host-equivalent.
        ("", "host", true),
    ] {
        let mut owner = Session::new();
        owner.run(minted_on(owner_runtime, "")).unwrap();
        let outcome = owner.run(launch(child, "none"));
        match (outcome, allowed) {
            (Ok(_), true) => {}
            (Err((code, args)), false) => {
                assert_eq!(code, "sessions-less-contained-child");
                assert_eq!(args["owner"], owner_runtime);
                assert_eq!(args["child"], child);
            }
            (other, _) => panic!("{owner_runtime} -> {child}: {other:?}"),
        }
    }
}

// The workspace axis does not rank (N16): a worktree owner may launch none.
#[test]
fn the_workspace_axis_does_not_rank_a_child() {
    let mut owner = Session::new();
    owner.run(minted_on("host", "worktree")).unwrap();
    assert!(owner.run(launch("host", "none")).is_ok());
}
