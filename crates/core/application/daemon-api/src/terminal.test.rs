//! `CreateRun{mode: TERMINAL}` (U5) over the daemon's terminals, their host
//! scripted inside its own call: what the daemon is asked to prepare, the
//! launch it answers, and the stop and end a watch streams.

use std::sync::{Arc, Mutex};

use daemon_application::{
    HostRequest, RunRecord, TerminalHost, TerminalPlaced, TerminalTold, Terminals,
};
use daemon_proto::v1;
use run_ports::{Launch, LaunchKind, Stdio, TurnCommand};

use crate::server::tests::named_apart;

const ROOT: &str = "0195f0a4-7b1e-7000-8000-000000000001";
const SESSION: &str = "projects/calm-quiet-heron/sessions/amber-quiet-heron";

/// A host that prepares each session at once (or ends it before its
/// launch), keeping what it was asked and the `Told` of each.
struct Scripted {
    refuse: bool,
    asked: Arc<Mutex<Vec<HostRequest>>>,
}

fn launch() -> Launch {
    let mut command = TurnCommand::new("/bin/claude");
    command
        .env
        .insert("ANTHROPIC_API_KEY".to_string(), "k".to_string()); // gitleaks:allow
    command.cwd = Some("/work".to_string());
    let mut launch = Launch::new(LaunchKind::Terminal, "claude-code", Stdio::Inherit, command);
    launch.at.run = ROOT.to_string();
    launch.at.harp = "amber-quiet-heron".to_string();
    launch.session_lock = "/work/.ctxloom/sessions/amber-quiet-heron.lock".to_string();
    launch
}

/// What the hosting threads record: nothing a test reads here.
struct Silent;

impl RunRecord for Silent {
    fn noticed(&self, _: &str, _: &[&library_application::Notice]) {}

    fn stop(&self, _: &str, _: &str) {}
}

/// A session that never started: the refusal that ended it first.
fn refused_before_launch() -> run_application::Done<()> {
    run_application::Done {
        result: Err(run_application::RunError::Refused(
            runs::RunRejection::NoPrompt,
        )),
        notices: vec![library_application::Notice::AgentNotDefinedYet {
            agent: "before".to_string(),
        }],
    }
}

impl TerminalHost for Scripted {
    fn host(
        &self,
        request: HostRequest,
        told: TerminalTold,
    ) -> Option<std::thread::JoinHandle<()>> {
        self.asked.lock().unwrap().push(request);
        if self.refuse {
            told.done(&refused_before_launch());
        } else {
            told.prepared(TerminalPlaced {
                run: ROOT.to_string(),
                name: SESSION.to_string(),
                engine: "claude-code".to_string(),
                notices: vec![v1::Notice {
                    code: "said-before-the-terminal".to_string(),
                    ..Default::default()
                }],
            });
        }
        let _ = told;
        None
    }

    fn launch_of(&self, _: &str) -> Option<run_ports::Launch> {
        Some(launch())
    }
}

struct Rig {
    terminals: Arc<Terminals>,
    asked: Arc<Mutex<Vec<HostRequest>>>,
}

fn terminals(refuse: bool) -> Rig {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let terminals = Arc::new(Terminals::new(
        Box::new(Scripted {
            refuse,
            asked: Arc::clone(&asked),
        }),
        Arc::new(Silent),
    ));
    Rig { terminals, asked }
}

fn terminal(parent: &str) -> v1::CreateRunRequest {
    v1::CreateRunRequest {
        parent: parent.to_string(),
        mode: v1::run::Mode::Terminal as i32,
        agent: "dev".to_string(),
        caller: Some(v1::Caller {
            cwd: "/work/sub".to_string(),
            env: Some(v1::EnvVars {
                vars: vec![v1::EnvVar {
                    name: "TERM".to_string(),
                    value: "xterm".to_string(),
                }],
            }),
            ..v1::Caller::default()
        }),
        ..v1::CreateRunRequest::default()
    }
}

async fn resolved() -> crate::server::tests::Fixture {
    let f = named_apart("calm", "calm-quiet-heron").await;
    f.api
        .resolve_project(v1::ResolveProjectRequest {
            caller: Some(v1::Caller {
                cwd: "/work".to_string(),
                ..v1::Caller::default()
            }),
            project_id: "calm".to_string(),
            root: "/work".to_string(),
            ..v1::ResolveProjectRequest::default()
        })
        .await
        .unwrap();
    f.catch_up().await;
    f
}

/// A terminal-mode CreateRun is prepared in its project with the caller's directory and environment, and answers the run with its launch and the notices said before the terminal started.
#[tokio::test]
async fn a_terminal_run_is_prepared_in_its_project_and_answered_with_its_launch() {
    let f = resolved().await;
    let rig = terminals(false);
    let api = f
        .restarted()
        .await
        .preparing_terminals(Arc::clone(&rig.terminals));
    let run = api
        .create_run(terminal("projects/calm-quiet-heron"))
        .await
        .unwrap();
    let name = format!("projects/calm-quiet-heron/runs/{ROOT}");
    assert_eq!(run.name, name);
    assert_eq!(run.session, SESSION);
    assert_eq!(run.mode, v1::run::Mode::Terminal as i32);
    assert_eq!(run.engine, "projects/calm-quiet-heron/engines/claude-code");
    assert_eq!(run.agent, "dev");
    assert!(run.end.is_none());
    // What it said before its terminal started is told with its launch: its
    // frontend says it once the terminal is over.
    assert_eq!(
        run.notices
            .iter()
            .map(|n| n.code.as_str())
            .collect::<Vec<_>>(),
        ["said-before-the-terminal"]
    );
    let wired = run.launch.expect("its launch");
    assert_eq!(
        daemon_api_contract::launch::from_wire(&wired),
        Some(launch())
    );
    let request = rig.asked.lock().unwrap()[0].clone();
    let project = request.project.expect("its project");
    assert_eq!(
        (project.id.as_str(), project.harp.as_str()),
        ("calm", "calm-quiet-heron")
    );
    assert_eq!(request.cwd, "/work/sub");
    assert_eq!(request.env.get("TERM").map(String::as_str), Some("xterm"));
    assert_eq!(request.request.run.agent, "dev");
}

/// A terminal run refused before its launch answers its end code with no launch.
#[tokio::test]
async fn a_terminal_run_that_ended_before_its_launch_answers_its_end() {
    let f = resolved().await;
    let rig = terminals(true);
    let api = f
        .restarted()
        .await
        .preparing_terminals(Arc::clone(&rig.terminals));
    let run = api
        .create_run(terminal("projects/calm-quiet-heron"))
        .await
        .unwrap();
    assert_eq!(run.name, "projects/calm-quiet-heron/runs/-");
    assert!(run.launch.is_none());
    assert_eq!(run.notices.len(), 1);
    assert_eq!(run.end.map(|e| e.code), Some("runs-no-prompt".to_string()));
}

/// A daemon wired with no terminal host fails a terminal-mode CreateRun instead of answering for nothing.
#[tokio::test]
async fn a_daemon_that_prepares_no_session_fails_a_terminal_run() {
    let f = resolved().await;
    let api = f.restarted().await;
    let failed = api
        .create_run(terminal("projects/calm-quiet-heron"))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(failed, crate::ApiError::Failed { .. }),
        "{failed:?}"
    );
}

/// A terminal run's answer carries the bearer its frontend attaches to the runner service with, as the terminals minted it.
#[tokio::test]
async fn a_terminal_run_answers_its_attach_credential() {
    struct Mints;
    impl daemon_application::RunCredentials for Mints {
        fn bootstrap(&self, _: &str) -> Result<run_ports::Token, String> {
            Ok(run_ports::Token::from_bytes([5; 32]))
        }
    }
    let f = resolved().await;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let terminals = Arc::new(
        Terminals::new(
            Box::new(Scripted {
                refuse: false,
                asked,
            }),
            Arc::new(Silent),
        )
        .with_credentials(Arc::new(Mints)),
    );
    let api = f.restarted().await.preparing_terminals(terminals);
    let run = api
        .create_run(terminal("projects/calm-quiet-heron"))
        .await
        .unwrap();
    let bearer = run_ports::Bearer::compose(ROOT, &run_ports::Token::from_bytes([5; 32]));
    assert_eq!(run.attach_credential, bearer.expose());
}
