//! The runner protocol's messages are named in the runner's package, and
//! a kind this build does not know reads as no kind.

use crate::ctxloom::r#type::v1::TurnFailureClass;
use crate::google::protobuf::Duration;
use crate::runner as v1;
use prost::{Message, Name};

fn round_trips<M: Message + Default + PartialEq + std::fmt::Debug>(sent: M) {
    let read = M::decode(sent.encode_to_vec().as_slice()).expect("decodes");
    assert_eq!(read, sent);
}

fn cause() -> v1::Cause {
    v1::Cause {
        stream: "session/0b9f".to_string(),
        sequence: 41,
    }
}

fn seconds(seconds: i64) -> Option<Duration> {
    Some(Duration { seconds, nanos: 0 })
}

fn launch_context() -> v1::LaunchContext {
    v1::LaunchContext {
        cause: Some(cause()),
        incarnation: "3".to_string(),
        run_root: "run-9".to_string(),
        face: v1::Face::Driven.into(),
        one_turn: true,
        grant: Some(grant()),
        restart: Some(v1::RestartPolicy {
            mode: v1::RestartMode::OnCrash.into(),
            max: 3,
            window: seconds(600),
            backoff_first: seconds(1),
            backoff_max: seconds(30),
            healthy_after: seconds(120),
            not_after: vec![
                TurnFailureClass::CredentialRefused.into(),
                TurnFailureClass::RateLimited.into(),
            ],
        }),
        outage: Some(outage_settings()),
        resume_note_path: "/home/u/.ctxloom/s/resume.md".to_string(),
        hold_path: "/home/u/.ctxloom/s/outbox".to_string(),
        launch: Some(launch()),
        child: Some(child_spec()),
    }
}

/// The engine's child spec, every field set.
fn child_spec() -> v1::ChildSpec {
    v1::ChildSpec {
        home: "/work/.ctxloom/sessions/amber-swift-owl/home".to_string(),
        context_path: "/work/.ctxloom/sessions/amber-swift-owl/context.md".to_string(),
        env: [
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("LANG".to_string(), "C.UTF-8".to_string()),
        ]
        .into_iter()
        .collect(),
        user_home: Some("/home/u".to_string()),
        cwd: Some("/work".to_string()),
        model: "opus".to_string(),
        effort: "high".to_string(),
        settings: Some(v1::EngineSettings {
            command: "/usr/bin/claude".to_string(),
            session_home: v1::SessionHome::Host.into(),
            auth: Some(v1::EngineAuth {
                source: Some(v1::engine_auth::Source::Named(v1::AuthNamed {
                    env: vec!["ANTHROPIC_API_KEY".to_string()],
                    file: Some("/home/u/.claude/.credentials.json".to_string()),
                })),
            }),
            env: vec!["TOKEN=${env:GH_TOKEN}".to_string()],
            approval_timeout: seconds(300),
            host_ports: vec![5432, 6379],
        }),
        resume: Some("a1b2".to_string()),
        session_id: Some("c3d4".to_string()),
        permissions: v1::ChildPermissions::Allow.into(),
    }
}

/// The daemon API's own launch, `ctxloom.v2.Launch`.
fn launch() -> crate::v2::Launch {
    crate::v2::Launch {
        engine: "claude-code".to_string(),
        program: "/usr/bin/claude".to_string(),
        args: vec!["--settings".to_string(), "/h/hooks.json".to_string()],
        cwd: "/work".to_string(),
        session_home: "/work/.ctxloom/sessions/amber-swift-owl/home".to_string(),
        ..Default::default()
    }
}

fn grant() -> v1::PermissionGrant {
    v1::PermissionGrant {
        delegation_limit: 16,
        control: vec![
            v1::ControlCapability::Launch.into(),
            v1::ControlCapability::ReadTranscripts.into(),
        ],
        native_denied: vec![v1::NativeTool::Subagents.into()],
    }
}

fn outage_settings() -> v1::OutageSettings {
    v1::OutageSettings {
        notice_after: seconds(30),
        grace: seconds(300),
    }
}

/// A kind field a newer daemon might send, unknown to this build, is skipped and reads as no kind rather than an error.
#[test]
fn a_kind_this_build_does_not_know_reads_as_no_kind_not_an_error() {
    // Field 15 of a control message down: a kind a newer daemon might send.
    let newer = [0x08, 0x01, 0x7a, 0x00];
    let read = v1::AttachResponse::decode(newer.as_slice()).expect("an unknown field is skipped");
    assert_eq!(read.number, 1);
    assert_eq!(read.kind, None);
}

/// Every runner protocol message is named in the `ctxloom.runner.v1` package.
#[test]
fn every_message_is_in_the_runner_package() {
    for url in [
        v1::AttachRequest::type_url(),
        v1::AttachResponse::type_url(),
        v1::TurnRequest::type_url(),
        v1::TurnResponse::type_url(),
        v1::LaunchContext::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.runner.v1."), "{url}");
    }
}

/// The launch context embeds the daemon API's own `ctxloom.v2.Launch`, not a copy of it.
#[test]
fn the_launch_context_holds_the_daemon_apis_own_launch_not_a_copy_of_it() {
    let context = launch_context();

    let launch: &crate::v2::Launch = context.launch.as_ref().expect("a launch");

    assert_eq!(launch.program, "/usr/bin/claude");
    assert_eq!(crate::v2::Launch::type_url(), "/ctxloom.v2.Launch");
    round_trips(context);
}

/// The engine's child spec rides in the launch context so a runner starts, restarts and resumes its engine as the daemon planned it, and every credential source survives the wire.
#[test]
fn the_launch_context_carries_the_engines_child_spec() {
    use v1::engine_auth::Source;
    let context = launch_context();

    let child = context.child.as_ref().expect("a child spec");

    assert_eq!(child.permissions(), v1::ChildPermissions::Allow);
    round_trips(context);
    for source in [
        Source::Builtin(v1::AuthBuiltin {}),
        Source::None(v1::AuthNone {}),
        Source::Login(v1::AuthLogin {}),
        Source::Named(v1::AuthNamed {
            env: vec!["OPENAI_API_KEY".to_string()],
            file: None,
        }),
    ] {
        round_trips(v1::EngineAuth {
            source: Some(source),
        });
    }
}

/// A launch context from a daemon before the child spec existed reads as one with none.
#[test]
fn a_launch_context_without_a_child_spec_reads_with_none() {
    let mut old = launch_context();
    old.child = None;

    let read = v1::LaunchContext::decode(old.encode_to_vec().as_slice()).expect("decodes");

    assert_eq!(read.child, None);
}

/// A restart policy listing turn failures no restart can come from (the owner's cut, a lost host) reads back whole, with the runner reading them as classes that never match.
#[test]
fn a_restart_policy_naming_an_interrupted_or_a_lost_turn_reads_back_unchanged() {
    let policy = v1::RestartPolicy {
        not_after: vec![
            TurnFailureClass::Interrupted.into(),
            TurnFailureClass::RunnerLost.into(),
        ],
        ..Default::default()
    };

    round_trips(policy.clone());

    let read = v1::RestartPolicy::decode(policy.encode_to_vec().as_slice()).expect("decodes");
    assert_eq!(
        read.not_after().collect::<Vec<_>>(),
        vec![TurnFailureClass::Interrupted, TurnFailureClass::RunnerLost]
    );
}

/// A runner that reattaches says the last run-stream sequence it handled, and
/// the daemon reads the same number back.
#[test]
fn a_hello_carries_the_sequence_the_runner_resumes_after() {
    let hello = v1::Hello {
        runner_id: "runner-1".to_string(),
        session: "amber-swift-owl".to_string(),
        resume_after: 17,
        ..Default::default()
    };
    round_trips(hello.clone());
    assert_eq!(
        v1::Hello::decode(hello.encode_to_vec().as_slice())
            .unwrap()
            .resume_after,
        17
    );
}

/// A fed message carries the run-stream sequence of the queued turn it
/// belongs to, so what the runner answers is keyed by the event it answers.
#[test]
fn a_feed_carries_the_sequence_of_the_turn_it_answers() {
    let feed = v1::Feed {
        message_id: "m-1".to_string(),
        text: "hello".to_string(),
        sequence: 23,
        ..Default::default()
    };
    round_trips(feed.clone());
    assert_eq!(
        v1::Feed::decode(feed.encode_to_vec().as_slice())
            .unwrap()
            .sequence,
        23
    );
}
