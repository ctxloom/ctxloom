//! Every message of the runner protocol survives its wire form unchanged,
//! and is named in the runner's package: a runner and a daemon of the same
//! revision read each other's messages back as they were sent.

use crate::ctxloom::r#type::v1::{Delivery, TurnFailureClass};
use crate::google::protobuf::{Duration, Timestamp};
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

fn up(kind: v1::attach_request::Kind) -> v1::AttachRequest {
    v1::AttachRequest { kind: Some(kind) }
}

fn down(number: u64, kind: v1::attach_response::Kind) -> v1::AttachResponse {
    v1::AttachResponse {
        number,
        kind: Some(kind),
    }
}

fn hello(engine: v1::runner_state::Engine, outage: v1::runner_state::Outage) -> v1::Hello {
    v1::Hello {
        runner_id: "runner-7".to_string(),
        pid: 4242,
        session: "rapid-sly-otter".to_string(),
        version: "0.42.0+abc".to_string(),
        mcp_url: "http://127.0.0.1:40111/mcp".to_string(),
        state: Some(v1::RunnerState {
            incarnation: "3".to_string(),
            engine: Some(engine),
            turn: Some(v1::TurnRef {
                run: "run-9".to_string(),
                turn: "turn-2".to_string(),
            }),
            outbox_records: 5,
            last_applied: 17,
            outage: Some(outage),
        }),
    }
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

#[test]
fn every_control_message_up_round_trips() {
    use v1::attach_request::Kind;
    use v1::runner_state::{Engine, Outage};
    let since = Timestamp {
        seconds: 1_765_000_000,
        nanos: 5,
    };
    for sent in [
        up(Kind::Hello(hello(
            Engine::NotStarted(v1::EngineNotStarted {}),
            Outage::Attached(v1::OutageAttached {}),
        ))),
        up(Kind::Hello(hello(
            Engine::Running(v1::EngineRunning {
                pid: 99,
                native_id: "a1b2".to_string(),
            }),
            Outage::Detached(v1::OutageDetached {}),
        ))),
        up(Kind::Hello(hello(
            Engine::Ended(v1::EngineEnded { exit_code: -9 }),
            Outage::Grace(v1::OutageGrace { since: Some(since) }),
        ))),
        up(Kind::Alive(v1::Alive {})),
        up(Kind::Applied(v1::Applied {
            number: 17,
            outcome: v1::AppliedOutcome::Refused.into(),
            why: "no engine to stop".to_string(),
        })),
        up(Kind::Flushed(v1::Flushed {})),
    ] {
        round_trips(sent);
    }
}

#[test]
fn every_control_message_down_round_trips() {
    use v1::attach_response::Kind;
    for sent in [
        down(
            1,
            Kind::Welcome(v1::Welcome {
                resume_after: 0,
                attach_key: String::new(),
            }),
        ),
        down(
            1,
            Kind::Welcome(v1::Welcome {
                resume_after: 3,
                attach_key: "run.key".to_string(),
            }),
        ),
        down(
            2,
            Kind::Dismiss(v1::Dismiss {
                why: v1::DismissReason::Unliftable.into(),
            }),
        ),
        down(3, Kind::LaunchContext(launch_context())),
        down(
            4,
            Kind::Start(v1::Start {
                cause: Some(cause()),
            }),
        ),
        down(
            5,
            Kind::Close(v1::Close {
                cause: Some(cause()),
                grace: seconds(10),
            }),
        ),
        down(
            6,
            Kind::Stop(v1::Stop {
                cause: Some(cause()),
                mode: v1::StopMode::Kill.into(),
            }),
        ),
        down(
            7,
            Kind::Restart(v1::Restart {
                cause: Some(cause()),
            }),
        ),
        down(
            8,
            Kind::Clear(v1::Clear {
                clear_id: "clear-1".to_string(),
                cause: Some(cause()),
            }),
        ),
        down(
            9,
            Kind::TurnReady(v1::TurnReady {
                turn: Some(v1::TurnRef {
                    run: "run-9".to_string(),
                    turn: "turn-3".to_string(),
                }),
            }),
        ),
        down(
            10,
            Kind::Leaving(v1::Leaving {
                back_within: seconds(20),
            }),
        ),
        down(
            11,
            Kind::Policy(v1::Policy {
                cause: Some(cause()),
                grant: Some(grant()),
                restart: None,
                outage: Some(outage_settings()),
            }),
        ),
    ] {
        round_trips(sent);
    }
}

#[test]
fn every_turn_message_round_trips() {
    use v1::turn_request::Kind as Up;
    use v1::turn_response::Kind as Down;
    for sent in [
        Up::Open(v1::Open {
            turn: Some(v1::TurnRef {
                run: "run-9".to_string(),
                turn: "turn-3".to_string(),
            }),
        }),
        Up::Took(v1::Took {
            message_id: "m-1".to_string(),
            queued: v1::Queued::Already.into(),
        }),
        Up::Refused(v1::Refused {
            message_id: "m-2".to_string(),
            why: "the engine cannot steer".to_string(),
        }),
        Up::Output(v1::Output {
            bytes: vec![0, 159, 146, 150, b'\n'],
        }),
        Up::Closing(v1::Closing {
            summary: "completed".to_string(),
        }),
    ] {
        round_trips(v1::TurnRequest { kind: Some(sent) });
    }
    for sent in [
        Down::Feed(v1::Feed {
            message_id: "m-1".to_string(),
            text: "carry on".to_string(),
            delivery: Delivery::Steer.into(),
            cause: Some(cause()),
        }),
        Down::Interrupt(v1::Interrupt {}),
    ] {
        round_trips(v1::TurnResponse { kind: Some(sent) });
    }
}

#[test]
fn a_kind_this_build_does_not_know_reads_as_no_kind_not_an_error() {
    // Field 15 of a control message down: a kind a newer daemon might send.
    let newer = [0x08, 0x01, 0x7a, 0x00];
    let read = v1::AttachResponse::decode(newer.as_slice()).expect("an unknown field is skipped");
    assert_eq!(read.number, 1);
    assert_eq!(read.kind, None);
}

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

#[test]
fn the_launch_context_holds_the_daemon_apis_own_launch_not_a_copy_of_it() {
    let context = launch_context();

    let launch: &crate::v2::Launch = context.launch.as_ref().expect("a launch");

    assert_eq!(launch.program, "/usr/bin/claude");
    assert_eq!(crate::v2::Launch::type_url(), "/ctxloom.v2.Launch");
    round_trips(context);
}

// The engine's child spec rides in the launch context (additive), so a runner
// starts, restarts and resumes its engine as the daemon planned it; every
// credential source survives the wire.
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

// A launch context from a daemon before the child spec reads as one with none.
#[test]
fn a_launch_context_without_a_child_spec_reads_with_none() {
    let mut old = launch_context();
    old.child = None;

    let read = v1::LaunchContext::decode(old.encode_to_vec().as_slice()).expect("decodes");

    assert_eq!(read.child, None);
}

// A turn failure no restart can come from (the owner's cut, a lost host) is
// in the shared vocabulary: a restart policy that lists them reads back whole
// and the runner reads them as classes that never match.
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
