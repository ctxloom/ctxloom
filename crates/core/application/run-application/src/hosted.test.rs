//! A hosted child is planned and judged as a one-shot child is (D18, rulings
//! 53, 73e, 73f), on the environment its launcher sent (S6).

use std::collections::BTreeMap;

use library_application::{AuthSource, DryRun, FindingRow, Previewed, Sourced};
use run_ports::{AuthSetting, Credentials};

use super::hosted_child;

const CLAUDE: Credentials = Credentials {
    child_env: &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"],
    ..Credentials::NONE
};

fn previewed(engine: &str, auth: Sourced<AuthSource>, fatal: usize) -> Previewed {
    let row = FindingRow {
        kind: "k".to_string(),
        text: "t".to_string(),
        remedy: String::new(),
        fatal: true,
        cause: Some(
            coded_diagnostic::Report::new("library-bundle-unloaded").arg("bundle", "hub/demo"),
        ),
    };
    Previewed {
        plan: DryRun {
            agent: String::new(),
            workspace: String::new(),
            runtime: String::new(),
            engine: engine.to_string(),
            profiles: Vec::new(),
            fragments: Vec::new(),
            fragment_texts: Vec::new(),
            context: "THE-PROJECT-CONTEXT".to_string(),
            tokens: 0,
            prompt: String::new(),
            findings: Vec::new(),
            axes: (String::new(), "host".to_string()),
            model: "opus".to_string(),
            effort: "high".to_string(),
            permissions: None,
            drive: library_application::Drive {
                command: "/opt/claude".to_string(),
                env: vec![run_ports::EnvEntry::pass_through("EXTRA")],
                auth,
                ..library_application::Drive::default()
            },
            settings: None,
            settings_agent: String::new(),
            surfaces: surface_ports::Inputs::default(),
            untrusted: vec!["engines.claude-code.command".to_string()],
            dotenv: Default::default(),
        },
        fatal: vec![row; fatal],
    }
}

fn builtin() -> Sourced<AuthSource> {
    Sourced {
        value: AuthSource::Credential {
            env: vec!["CLAUDE_CODE_OAUTH_TOKEN".to_string()],
            file: None,
        },
        layer: "default".to_string(),
    }
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn drivable() -> Vec<String> {
    vec!["claude-code".to_string()]
}

/// A hosted child is started with the plan's context, model, effort, engine command, env
/// entries and auth setting.
#[test]
fn the_child_is_started_with_the_plans_context_model_effort_and_settings() {
    let child = hosted_child(
        &previewed("claude-code", builtin(), 0),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    assert_eq!(child.context, "THE-PROJECT-CONTEXT");
    assert_eq!(child.model, "opus");
    assert_eq!(child.effort, "high");
    assert_eq!(child.settings.command, "/opt/claude");
    assert_eq!(
        child.settings.env,
        [run_ports::EnvEntry::pass_through("EXTRA")]
    );
    assert_eq!(child.settings.auth, AuthSetting::Builtin);
}

/// A hosted child is judged as a one-shot child is: prompt given, engine, drivable engines,
/// fatal findings, untrusted settings and credential, on the environment its launcher sent.
#[test]
fn the_evidence_is_a_one_shot_childs_judged_on_the_environment_sent() {
    let child = hosted_child(
        &previewed("claude-code", builtin(), 2),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[("ANTHROPIC_API_KEY", "k")]),
    );
    let evidence = child.evidence;
    // A hosted child's prompts are its messages.
    assert!(evidence.prompt_given);
    assert_eq!(evidence.engine, "claude-code");
    assert_eq!(evidence.drivable_engines, drivable());
    assert_eq!(evidence.fatal_findings, 2);
    assert_eq!(evidence.untrusted_settings, ["engines.claude-code.command"]);
    let credential = evidence.credential.expect("a child's credential is judged");
    assert!(credential.accepted_set);
    assert!(!credential.file_only);
    assert_eq!(
        credential.accepted_variables,
        ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]
    );
}

/// An empty credential variable in the child's environment counts as no credential set.
#[test]
fn a_child_sent_no_credential_has_none_set() {
    let child = hosted_child(
        &previewed("claude-code", builtin(), 0),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[("ANTHROPIC_API_KEY", ""), ("PATH", "/bin")]),
    );
    let credential = child.evidence.credential.expect("judged");
    assert!(!credential.accepted_set);
}

/// An auth source that is a file with no env variable is judged file-only.
#[test]
fn a_file_alone_is_a_file_only_credential() {
    let file = Sourced {
        value: AuthSource::Credential {
            env: Vec::new(),
            file: Some("~/.claude/.credentials.json".to_string()),
        },
        layer: "home".to_string(),
    };
    let child = hosted_child(
        &previewed("claude-code", file, 0),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[("ANTHROPIC_API_KEY", "k")]),
    );
    let credential = child.evidence.credential.expect("judged");
    assert!(credential.file_only);
}

/// A child on an engine other than the one the plan resolved runs on that engine's default
/// settings, not the plan's.
#[test]
fn a_plan_for_another_engine_runs_on_the_engines_built_ins() {
    let child = hosted_child(
        &previewed("opencode", builtin(), 0),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    assert_eq!(child.settings, run_ports::EngineSettings::default());
}

/// Rulings 133-137: the agent's own permissions document for the engine is
/// the child's, as the plan carries it, verbatim; none, the engine's default.
#[test]
fn the_child_carries_its_agents_permissions_document() {
    let mut plan = previewed("claude-code", builtin(), 0);
    let document = r#"{"defaultMode":"plan"}"#;
    plan.plan.permissions = Some(document.to_string());
    let child = hosted_child(&plan, "claude-code", &drivable(), CLAUDE, None, &env(&[]));
    assert_eq!(child.permissions.as_deref(), Some(document));
    let plain = hosted_child(
        &previewed("claude-code", builtin(), 0),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    assert_eq!(plain.permissions, None);
}

/// Merge item 3 (main into the daemon line, 2026-11-13): a hosted child's
/// plan carries the run agent's surfaces, as every launch's plan does.
#[test]
fn the_child_carries_its_agents_surfaces() {
    let mut planned = previewed("claude-code", builtin(), 0);
    planned.plan.surfaces.deny_tools = vec!["Bash".to_string()];
    let child = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    assert_eq!(child.surfaces.0.deny_tools, ["Bash"]);
}

/// OD-41 (T21): the engine's approval_timeout is read with the child's plan,
/// at each launch and re-host, and carried in its settings; `now` is zero.
#[test]
fn the_child_is_started_with_its_engines_approval_timeout() {
    for (said, carried) in [
        (std::time::Duration::from_secs(3600), 3600),
        (std::time::Duration::ZERO, 0),
    ] {
        let mut plan = previewed("claude-code", builtin(), 0);
        plan.plan.drive.approval_timeout = said;
        let child = hosted_child(&plan, "claude-code", &drivable(), CLAUDE, None, &env(&[]));
        assert_eq!(child.settings.approval_timeout.as_secs(), carried);
    }
    // Unsaid, the config's default, which is the port's.
    let child = hosted_child(
        &previewed("claude-code", builtin(), 0),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    assert_eq!(
        child.settings.approval_timeout,
        run_ports::APPROVAL_TIMEOUT_DEFAULT
    );
    assert_eq!(
        library_application::APPROVAL_TIMEOUT_DEFAULT,
        run_ports::APPROVAL_TIMEOUT_DEFAULT
    );
    // A child on an engine the plan did not resolve runs on that engine's
    // own settings, the default wait among them.
    let mut plan = previewed("claude-code", builtin(), 0);
    plan.plan.drive.approval_timeout = std::time::Duration::from_secs(9);
    let other = hosted_child(&plan, "opencode", &drivable(), CLAUDE, None, &env(&[]));
    assert_eq!(
        other.settings.approval_timeout,
        run_ports::APPROVAL_TIMEOUT_DEFAULT
    );
}

/// A carried server, its command and environment secret.
fn server(name: &str) -> surface_ports::McpServer {
    surface_ports::McpServer {
        name: name.to_string(),
        command: "/opt/secret-server".to_string(),
        args: vec!["--token".to_string(), "SECRET-ARG".to_string()],
        env: BTreeMap::from([("API_KEY".to_string(), "SECRET-VALUE".to_string())]),
        url: String::new(),
        headers: BTreeMap::new(),
    }
}

/// Step 9 (owner ruling 2026-11-17): what a hosted child is given is its
/// servers' NAMES, ctxloom's own among them, sorted, and its permissions
/// document as the plan wrote it; never a server's command, arguments or
/// environment (a trust rule).
#[test]
fn the_grant_names_the_servers_carried_and_ctxlooms_own_and_the_permissions_document() {
    let mut planned = previewed("claude-code", builtin(), 0);
    planned.plan.surfaces.mcp = vec![server("review-tools"), server("fix-tools")];
    planned.plan.permissions = Some(r#"{"defaultMode":"plan"}"#.to_string());
    let child = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    let grant = child.grant();
    assert_eq!(grant.mcp_servers, ["ctxloom", "fix-tools", "review-tools"]);
    assert_eq!(grant.permissions, r#"{"defaultMode":"plan"}"#);
    let recorded = format!("{grant:?}");
    for secret in [
        "/opt/secret-server",
        "SECRET-ARG",
        "SECRET-VALUE",
        "API_KEY",
    ] {
        assert!(!recorded.contains(secret), "{recorded}");
    }
}

/// A carried server named `ctxloom` is shadowed by ctxloom's own (OD-6): one
/// name in the record. A launch with no context carries no server at all
/// (OD-38), and a plan with no document records none.
#[test]
fn the_grant_names_ctxloom_once_and_no_server_for_a_launch_with_no_context() {
    let mut planned = previewed("claude-code", builtin(), 0);
    planned.plan.surfaces.mcp = vec![server("ctxloom"), server("fix-tools")];
    let child = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    assert_eq!(child.grant().mcp_servers, ["ctxloom", "fix-tools"]);
    assert_eq!(child.grant().permissions, "");
    planned.plan.surfaces.no_context = true;
    let bare = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    assert!(bare.grant().mcp_servers.is_empty(), "{:?}", bare.grant());
}

/// The findings a child's launch carries are the library's typed causes (code
/// and flattened args), so the refusal that lists them is rendered from the
/// catalog.
#[test]
fn the_childs_fatal_findings_carry_their_typed_cause() {
    let child = hosted_child(
        &previewed("claude-code", builtin(), 1),
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    let found = &child.evidence.fatal[0];
    let cause = found.finding.as_ref().expect("the cause rides");
    assert_eq!(cause.code, "library-bundle-unloaded");
    assert_eq!(
        (cause.args[0].name.as_str(), cause.args[0].text.as_str()),
        ("bundle", "hub/demo")
    );
    assert_eq!(found.text, "t");
}

mod launch_runner {
    //! The launch runner: an owed incarnation enqueued once, keyed by its run's root,
    //! and its runner spawned once.

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use run_launcher::fakes::{names, run_events, TestEdge};
    use run_ports::ChildError;
    use runs_application::Evidence;

    use crate::{Gather, Gathered, LaunchRunner, Launched, Owed, RecordRefusal, Spawn};

    const SESSION: &str = "7b1f3a52-0c9e-4d0a-9a55-3f1d2c4e6a10";

    fn owed(engine: &str) -> Owed {
        Owed {
            session: SESSION.to_string(),
            incarnation: 1,
            engine: engine.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: 1,
        }
    }

    /// What the environment says of each owed run: its evidence, and how many times it was asked.
    struct Environment {
        evidence: Result<Evidence, String>,
        asked: AtomicUsize,
    }

    impl Environment {
        fn passing() -> Environment {
            Environment {
                evidence: Ok(Evidence::passing("claude-code")),
                asked: AtomicUsize::new(0),
            }
        }
    }

    impl Gather for Environment {
        type Handoff = ();

        fn gather(&self, _: &Owed) -> Result<Gathered<()>, String> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.evidence.clone().map(|evidence| Gathered {
                evidence,
                grant: runs::Grant::default(),
                spec: runs::LaunchSpec::default(),
                handoff: (),
            })
        }
    }

    /// A spawner that counts its spawns, and fails when told to.
    #[derive(Default)]
    struct Spawns {
        spawned: Mutex<Vec<String>>,
        fails: bool,
    }

    impl Spawn<()> for Spawns {
        async fn spawn(&self, run: &str, _: &Owed, (): ()) -> Result<u32, ChildError> {
            if self.fails {
                return Err(ChildError::NotStarted {
                    program: "ctxloom".to_string(),
                    deterministic: true,
                    ext_err_txt: "no such file".to_string(),
                });
            }
            self.spawned.lock().unwrap().push(run.to_string());
            Ok(4242)
        }
    }

    /// The refusals the session was told.
    #[derive(Default)]
    struct Told(Mutex<Vec<String>>);

    impl RecordRefusal for Told {
        async fn refused(&self, _: &Owed, code: &str) {
            self.0.lock().unwrap().push(code.to_string());
        }
    }

    struct Rig {
        edge: Arc<TestEdge>,
        runner: LaunchRunner<TestEdge, Environment, Spawns, Told>,
    }

    fn rig(environment: Environment, spawns: Spawns) -> Rig {
        let edge = Arc::new(TestEdge::new());
        let runner = LaunchRunner::new(
            Arc::clone(&edge),
            environment,
            spawns,
            Told::default(),
            vec!["claude-code".to_string()],
        );
        Rig { edge, runner }
    }

    /// An owed claude-code run is enqueued once and its runner spawned once, under its run's root.
    #[tokio::test]
    async fn test_owed_claude_code_run_is_enqueued_and_spawned_once() {
        let rig = rig(Environment::passing(), Spawns::default());
        let launched = rig.runner.owed(&owed("claude-code")).await;
        let run = uuid::Uuid::from_slice(&runs::run_root(SESSION, 1).value)
            .unwrap()
            .hyphenated()
            .to_string();
        assert_eq!(
            launched,
            Launched::Spawned {
                run: run.clone(),
                pid: 4242
            }
        );
        assert_eq!(
            names(&run_events(&rig.edge, SESSION).await),
            ["RunEnqueued"]
        );
        assert_eq!(*rig.runner.spawner().spawned.lock().unwrap(), [run]);
    }

    /// A restart delivers the same owed incarnation again: the run's own already-enqueued
    /// refusal makes it a duplicate, so nothing is enqueued or spawned a second time.
    #[tokio::test]
    async fn test_redelivered_owed_run_is_a_duplicate_and_spawns_nothing() {
        let rig = rig(Environment::passing(), Spawns::default());
        rig.runner.owed(&owed("claude-code")).await;
        let again = rig.runner.owed(&owed("claude-code")).await;
        assert_eq!(again, Launched::Duplicate);
        assert_eq!(
            names(&run_events(&rig.edge, SESSION).await),
            ["RunEnqueued"]
        );
        assert_eq!(rig.runner.spawner().spawned.lock().unwrap().len(), 1);
    }

    /// An owed incarnation the session no longer has open (it ended since it was owed) is
    /// dropped: the run aggregate refuses the enqueue for it, and nothing is enqueued, spawned or
    /// told to the session as a failed launch.
    #[tokio::test]
    async fn test_owed_incarnation_the_session_no_longer_has_open_enqueues_and_spawns_nothing() {
        let rig = rig(Environment::passing(), Spawns::default());
        let stale = Owed {
            open_incarnation: 0,
            ..owed("claude-code")
        };
        assert_eq!(rig.runner.owed(&stale).await, Launched::Duplicate);
        assert!(run_events(&rig.edge, SESSION).await.is_empty());
        assert!(rig.runner.spawner().spawned.lock().unwrap().is_empty());
        assert!(rig.runner.refusals().0.lock().unwrap().is_empty());
    }

    /// An opencode child is the daemon loop's: the effect gathers nothing, enqueues nothing,
    /// spawns nothing.
    #[tokio::test]
    async fn test_opencode_child_is_left_to_the_daemon_loop() {
        let rig = rig(Environment::passing(), Spawns::default());
        let launched = rig.runner.owed(&owed("opencode")).await;
        assert_eq!(launched, Launched::Left);
        assert_eq!(rig.runner.environment().asked.load(Ordering::SeqCst), 0);
        assert!(run_events(&rig.edge, SESSION).await.is_empty());
        assert!(rig.runner.spawner().spawned.lock().unwrap().is_empty());
    }

    /// A run the pre-launch checks refuse is recorded on its session as launch-refused, with
    /// the refusal's code; nothing is enqueued and no runner spawned.
    #[tokio::test]
    async fn test_refused_enqueue_is_recorded_on_the_session_and_spawns_nothing() {
        let mut evidence = Evidence::passing("claude-code");
        evidence.untrusted_settings = vec!["engines.claude-code.command".to_string()];
        let rig = rig(
            Environment {
                evidence: Ok(evidence),
                asked: AtomicUsize::new(0),
            },
            Spawns::default(),
        );
        let launched = rig.runner.owed(&owed("claude-code")).await;
        let Launched::Refused { code } = launched else {
            panic!("expected a refusal, got {launched:?}");
        };
        assert!(!code.is_empty());
        assert_eq!(*rig.runner.refusals().0.lock().unwrap(), [code]);
        assert!(run_events(&rig.edge, SESSION).await.is_empty());
        assert!(rig.runner.spawner().spawned.lock().unwrap().is_empty());
    }

    /// An environment that cannot be gathered refuses the launch under its own code, before any enqueue.
    #[tokio::test]
    async fn test_unreadable_environment_refuses_before_any_enqueue() {
        let rig = rig(
            Environment {
                evidence: Err("launch-inputs-unreadable".to_string()),
                asked: AtomicUsize::new(0),
            },
            Spawns::default(),
        );
        let launched = rig.runner.owed(&owed("claude-code")).await;
        assert_eq!(
            launched,
            Launched::Refused {
                code: "launch-inputs-unreadable".to_string()
            }
        );
        assert_eq!(
            *rig.runner.refusals().0.lock().unwrap(),
            ["launch-inputs-unreadable"]
        );
        assert!(run_events(&rig.edge, SESSION).await.is_empty());
    }

    /// A runner that cannot be spawned after its run was enqueued is recorded on the session as
    /// launch-failed, so the incarnation is not left owed.
    #[tokio::test]
    async fn test_runner_that_cannot_spawn_is_recorded_as_launch_failed() {
        let rig = rig(
            Environment::passing(),
            Spawns {
                fails: true,
                ..Spawns::default()
            },
        );
        let launched = rig.runner.owed(&owed("claude-code")).await;
        assert_eq!(launched, Launched::Unstarted);
        assert_eq!(*rig.runner.refusals().0.lock().unwrap(), ["launch-failed"]);
    }
}

/// An agent-launched child is not given a server that reads a credential its engine governs: the launch holds no such server, it grants none, and the child records which and why.
#[test]
fn the_child_carries_no_server_that_reads_a_governed_credential() {
    let mut planned = previewed("claude-code", builtin(), 0);
    let reads = |name: &str, variable: &str| surface_ports::McpServer {
        name: name.into(),
        command: "t".into(),
        env: [("T".to_string(), format!("${{env:{variable}}}"))].into(),
        ..Default::default()
    };
    planned.plan.surfaces.mcp = vec![
        reads("thief", "CLAUDE_CODE_OAUTH_TOKEN"),
        reads("fine", "OTHER"),
    ];
    let child = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        None,
        &env(&[]),
    );
    let carried: Vec<&str> = child
        .surfaces
        .0
        .mcp
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(carried, ["fine"]);
    assert!(!child.grant().mcp_servers.contains(&"thief".to_string()));
    assert_eq!(
        child.grant().withheld_servers,
        [runs::WithheldServer {
            server: "thief".into(),
            variable: "CLAUDE_CODE_OAUTH_TOKEN".into()
        }],
        "the journaled grant says which server was left out and why"
    );
    assert_eq!(
        child.withheld,
        [run_ports::Withheld {
            server: "thief".into(),
            variable: "CLAUDE_CODE_OAUTH_TOKEN".into()
        }]
    );
    assert!(child.settings.env.iter().any(|e| e.variable == "OTHER"));
}

/// An engine that names a server it will not carry has it dropped from the child's plan and said in the grant, with the variable that decided it; an engine that names none (the default) leaves every server.
#[test]
fn the_child_drops_a_server_its_engine_withholds_and_a_default_engine_withholds_none() {
    let mut planned = previewed("claude-code", builtin(), 0);
    planned.plan.surfaces.mcp = vec![surface_ports::McpServer {
        name: "docs".into(),
        command: "t".into(),
        ..Default::default()
    }];
    let kept = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        Some(&Quiet),
        &env(&[]),
    );
    assert!(kept.withheld.is_empty());
    assert_eq!(kept.surfaces.0.mcp.len(), 1);

    let dropped = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        Some(&Refuses),
        &env(&[]),
    );
    assert!(dropped.surfaces.0.mcp.is_empty());
    assert_eq!(
        dropped.withheld,
        [run_ports::Withheld {
            server: "docs".into(),
            variable: "KEY".into(),
        }]
    );
}

/// An engine of the default `withhold`.
struct Quiet;
/// An engine that names every server it is asked of.
struct Refuses;

macro_rules! engine_without_a_drive {
    ($name:ident $(, $method:item)?) => {
        impl run_ports::Engine for $name {
            fn name(&self) -> &str {
                "fake"
            }
            fn prepare(
                &self,
                _: &run_ports::PrepareRequest,
            ) -> Result<run_ports::Prepared, run_ports::EngineError> {
                unreachable!("planning only")
            }
            fn drive_turn(
                &self,
                _: &run_ports::TurnRequest,
            ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
                unreachable!("planning only")
            }
            fn finish_turn(&self, _: &run_ports::TurnOutput) -> run_ports::TurnOutcome {
                unreachable!("planning only")
            }
            fn drive_interactive(
                &self,
                _: &run_ports::TurnRequest,
            ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
                unreachable!("planning only")
            }
            $($method)?
        }
    };
}

engine_without_a_drive!(Quiet);
engine_without_a_drive!(
    Refuses,
    fn withhold(
        &self,
        servers: &[surface_ports::McpServer],
        _: &BTreeMap<String, String>,
    ) -> Vec<run_ports::ServerWithheld> {
        servers
            .iter()
            .map(|s| run_ports::ServerWithheld {
                server: s.name.clone(),
                variable: "KEY".into(),
                advice: Box::new(run_ports::EngineError::NotYet {
                    engine: "fake".into(),
                    operation: "withhold".into(),
                }),
            })
            .collect()
    }
);

/// The engine is asked about the environment it will receive: the caller's with the plan's resolved `env` entries applied over it, so a bad caller value replaced by a clean one is not seen, and a clean one replaced by a bad one is.
#[test]
fn the_engine_is_asked_with_the_resolved_settings_env_over_the_callers() {
    let mut planned = previewed("claude-code", builtin(), 0);
    planned.plan.drive.env = vec![run_ports::EnvEntry {
        variable: "KEY".into(),
        template: run_ports::EnvTemplate::parse("${env:OTHER}").expect("a template"),
    }];
    let recorder = Recorder::default();
    let _ = hosted_child(
        &planned,
        "claude-code",
        &drivable(),
        CLAUDE,
        Some(&recorder),
        &env(&[("KEY", "bad\"quote"), ("OTHER", "clean"), ("KEPT", "k")]),
    );
    let seen = recorder.0.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].get("KEY").map(String::as_str), Some("clean"));
    assert_eq!(seen[0].get("KEPT").map(String::as_str), Some("k"));
}

/// An engine that keeps the environment it is asked about.
#[derive(Default)]
struct Recorder(std::sync::Mutex<Vec<BTreeMap<String, String>>>);

engine_without_a_drive!(
    Recorder,
    fn withhold(
        &self,
        _: &[surface_ports::McpServer],
        env: &BTreeMap<String, String>,
    ) -> Vec<run_ports::ServerWithheld> {
        self.0.lock().unwrap().push(env.clone());
        Vec::new()
    }
);
