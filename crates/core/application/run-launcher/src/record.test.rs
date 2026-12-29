//! An order written as a spec and read back: the record holds everything a
//! launch is made from, and nothing in the clear that is a secret.

use std::collections::BTreeMap;

use daemon_board::PendingLaunch;
use run_ports::{
    AuthSetting, EngineSettings, GitUser, LaunchSurfaces, Sealing, SessionHome, TestSealing,
};
use surface_ports::{Command, Hook, Inputs, McpServer, Skill, SkillFile};

use super::{order_of, spec_of, RecordError, Recording};
use crate::order::Order;
use crate::workspace::{Axis, Workspace};

fn hook(command: &str, tool: &str) -> Hook {
    Hook {
        kind: "command".to_string(),
        command: command.to_string(),
        args: vec!["hook".to_string(), "x".to_string()],
        prompt: String::new(),
        timeout: 30,
        is_async: true,
        tool: tool.to_string(),
        matcher: "Bash".to_string(),
        on_failure: (command == "ltk").then_some(hook_entries::OnFailure::Deny),
    }
}

/// An order with every part the record holds set to something.
fn entry(variable: &str, template: &str) -> env_template::Entry {
    env_template::Entry {
        variable: variable.to_string(),
        template: env_template::Template::parse(template).expect("a template"),
    }
}

fn order() -> Order {
    let env: BTreeMap<String, String> = [
        ("HOME", "/home/alice"),
        ("PATH", "/opt/ctxloom:/bin"),
        ("ANTHROPIC_API_KEY", "fixture-the-secret"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    Order {
        harp: "amber-swift-owl".to_string(),
        engine: "claude-code".to_string(),
        context: "THE-CONTEXT".to_string(),
        prompt: "THE-PROMPT".to_string(),
        env,
        user_home: Some("/home/alice".to_string()),
        cwd: Some("/work/proj".to_string()),
        workspace: Workspace {
            axis: Axis::Worktree,
            work_dir: "/home/alice/.ctxloom/worktrees/p/amber-swift-owl".to_string(),
            agent: "reviewer".to_string(),
        },
        interactive: true,
        model: "opus".to_string(),
        effort: "high".to_string(),
        permissions: Some(r#"{"defaultMode":"plan"}"#.to_string()),
        settings: EngineSettings {
            command: "/opt/claude".to_string(),
            session_home: SessionHome::Host,
            auth: AuthSetting::Source {
                env: vec!["ANTHROPIC_API_KEY".to_string()],
                file: Some("/home/alice/token".to_string()),
            },
            env: vec![
                env_template::Entry::pass_through("LANG"),
                entry("RENAMED", "${env:MY_KEY}"),
            ],
            approval_timeout: std::time::Duration::from_secs(120),
            host_ports: vec![11434, 8080],
        },
        dotenv: run_ports::ProjectDotenv::Read(
            [("MY_KEY".to_string(), "dotenv-value-not-real".to_string())].into(),
        ),
        owned: vec!["HOME".to_string(), "PATH".to_string()],
        git_user: Some(GitUser {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        }),
        resume: Some("native-7".to_string()),
        surfaces: LaunchSurfaces(Inputs {
            context: String::new(),
            context_file: None,
            mcp: vec![McpServer {
                name: "docs".to_string(),
                command: "docs-mcp".to_string(),
                args: vec!["--stdio".to_string()],
                env: BTreeMap::from([("DOCS_TOKEN".to_string(), "docs-secret".to_string())]),
                url: "https://docs.example/mcp".to_string(),
                headers: BTreeMap::from([(
                    "Authorization".to_string(),
                    "Bearer header-secret".to_string(),
                )]),
            }],
            hooks: BTreeMap::from([(
                "pre_tool".to_string(),
                vec![hook("ltk", "shell"), hook("ctxloom", "")],
            )]),
            deny_tools: vec!["Bash(rm:*)".to_string()],
            statusline: true,
            commands: vec![Command {
                name: "demo/go".to_string(),
                description: "go".to_string(),
                body: "Go!".to_string(),
            }],
            skills: vec![Skill {
                name: "pdf".to_string(),
                description: "reads pdfs".to_string(),
                files: vec![
                    SkillFile {
                        path: "SKILL.md".to_string(),
                        bytes: b"# pdf".to_vec(),
                        executable: false,
                    },
                    SkillFile {
                        path: "run.sh".to_string(),
                        bytes: b"#!/bin/sh".to_vec(),
                        executable: true,
                    },
                ],
            }],
            no_context: false,
        }),
    }
}

fn recording() -> Recording<'static> {
    Recording {
        program_dir: "/opt/ctxloom",
        workspace_dir: "/home/alice/.ctxloom/worktrees/p/amber-swift-owl",
        runtime: "host",
        distill: None,
        project: "demo",
        title: None,
    }
}

/// The launch the stream's events describe for `spec`.
fn launch(order: &Order, spec: Option<runs::LaunchSpec>) -> PendingLaunch {
    PendingLaunch {
        run: angzarr_embedded::v1::Uuid::from_bytes([1; 16]),
        session: "5f0c7a52-1111-5111-8111-000000000001".to_string(),
        incarnation: 2,
        mode: runs::RunMode::Interactive,
        project_dir: order.cwd.clone().unwrap(),
        project_id: "demo".to_string(),
        harp: order.harp.clone(),
        spec,
        grant: Some(runs::Grant {
            mcp_servers: vec!["ctxloom".to_string()],
            permissions: order.permissions.clone().unwrap(),
            footprint: None,
            ..Default::default()
        }),
        engine: order.engine.clone(),
        workspace: Some("worktree".to_string()),
        agent: order.workspace.agent.clone(),
        resume: order.resume.clone(),
    }
}

/// An order written into a launch spec and read back from the stream's launch is the same
/// order, every part intact.
#[test]
fn an_order_written_as_a_spec_reads_back_whole() {
    let order = order();
    let spec = spec_of(&order, recording(), &TestSealing).unwrap();
    assert_eq!(
        order_of(&launch(&order, Some(spec)), &TestSealing),
        Ok(order)
    );
}

/// A hook recorded before its failure's meaning had a key reads back with none set (allow): the stored form only grew a key.
#[test]
fn a_hook_recorded_without_its_failure_reads_back_as_none_set() {
    let old = r#"{"pre_tool":[{"kind":"command","command":"x","args":[],"prompt":"","timeout":1,"is_async":false,"tool":"","matcher":""}]}"#;
    let hooks = super::hooks_of(old).unwrap();
    assert_eq!(hooks["pre_tool"][0].on_failure, None);
    let word = old.replace(r#""matcher":"""#, r#""matcher":"","on_failure":"sideways""#);
    assert!(
        super::hooks_of(&word).is_err(),
        "an unknown word is no hook"
    );
}

/// The spec records the host ports to forward in the order the order listed them.
#[test]
fn a_spec_records_the_host_ports_in_order() {
    let spec = spec_of(&order(), recording(), &TestSealing).unwrap();
    assert_eq!(spec.host_ports, [11434, 8080]);
}

/// A spec recorded before the field existed has none: proto3 reads an absent
/// repeated field as empty, which is the default of no forward, so the old
/// shape needs no upcaster.
#[test]
fn a_spec_recorded_without_host_ports_reads_back_as_no_forwards() {
    let order = order();
    let mut spec = spec_of(&order, recording(), &TestSealing).unwrap();
    spec.host_ports.clear();
    let read = order_of(&launch(&order, Some(spec)), &TestSealing).unwrap();
    assert!(read.settings.host_ports.is_empty());
}

/// A recorded host port outside the valid port range is dropped on read rather than truncated
/// into some other port.
#[test]
fn a_host_port_that_is_no_port_in_a_recorded_spec_is_dropped_never_forwarded_as_another() {
    let order = order();
    let mut spec = spec_of(&order, recording(), &TestSealing).unwrap();
    spec.host_ports = vec![70000, 11434];
    let read = order_of(&launch(&order, Some(spec)), &TestSealing).unwrap();
    assert_eq!(read.settings.host_ports, [11434]);
}

/// No secret value from the env, MCP env or headers appears in the spec in the clear or as hex,
/// while the variable names stay readable.
#[test]
fn no_secret_of_the_order_is_in_the_spec_in_the_clear() {
    let spec = spec_of(&order(), recording(), &TestSealing).unwrap();
    let wire = format!("{spec:?}");
    for secret in ["fixture-the-secret", "docs-secret", "header-secret"] {
        assert!(!wire.contains(secret), "{secret} is in the spec");
        let hex: String = secret.bytes().map(|b| format!("{b:02x}")).collect();
        assert!(!wire.contains(&hex));
    }
    // The names are the record's: a reader sees which variables a launch had.
    let names: Vec<&str> = spec.env.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["ANTHROPIC_API_KEY", "HOME", "PATH"]);
    assert_eq!(
        spec.surfaces.mcp_servers[0].headers[0].name,
        "Authorization"
    );
}

/// `${file:}`: the file's text is sealed in the record as a `.env` value is,
/// and is there again, in the held-back shape too
#[test]
fn a_secret_files_text_is_sealed_in_the_spec_and_read_back_whole() {
    let key = env_template::file_key("/run/secrets/tok");
    let fake = "fake-file-secret-for-test"; // gitleaks:allow
    for dotenv in [
        run_ports::ProjectDotenv::Read([(key.clone(), format!("{fake}\n"))].into()),
        run_ports::ProjectDotenv::HeldBack([(key.clone(), format!("{fake}\n"))].into()),
    ] {
        let mut order = order();
        order.dotenv = dotenv;
        let spec = spec_of(&order, recording(), &TestSealing).unwrap();
        let wire = format!("{spec:?}");
        assert!(!wire.contains(fake), "the text is in the spec in the clear");
        let hex: String = fake.bytes().map(|b| format!("{b:02x}")).collect();
        assert!(!wire.contains(&hex));
        let names: Vec<&str> = spec.dotenv.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, [key.as_str()]);
        assert_eq!(
            order_of(&launch(&order, Some(spec)), &TestSealing),
            Ok(order)
        );
    }
}

/// The spec carries the plan's decisions beside the order: runtime, workspace directory, client
/// program, approval timeout, auth kind and engine env templates.
#[test]
fn a_spec_records_what_the_plan_decided_beside_the_order() {
    let spec = spec_of(&order(), recording(), &TestSealing).unwrap();
    assert_eq!(
        (spec.runtime.as_str(), spec.workspace_dir.as_str()),
        ("host", "/home/alice/.ctxloom/worktrees/p/amber-swift-owl")
    );
    assert_eq!(spec.client_program.directory, "/opt/ctxloom");
    assert_eq!(spec.approval_timeout_seconds, Some(120));
    assert_eq!(spec.auth, "source");
    assert_eq!(
        spec.engine_env,
        ["LANG=${env:LANG}", "RENAMED=${env:MY_KEY}"]
    );
    assert!(spec.distill.is_none());
}

/// A distill run's purpose is recorded in the spec unchanged.
#[test]
fn a_distills_purpose_rides_the_spec() {
    let purpose = runs::DistillPurpose {
        reference: "demo#fragments/x".to_string(),
        kind: "fragment".to_string(),
        digest: "d1".to_string(),
        etag: "7".to_string(),
        ..Default::default()
    };
    let spec = spec_of(
        &order(),
        Recording {
            distill: Some(purpose.clone()),
            ..recording()
        },
        &TestSealing,
    )
    .unwrap();
    assert_eq!(spec.distill, Some(purpose));
}

/// A launch with no recorded spec cannot be turned into an order and says so.
#[test]
fn a_run_enqueued_with_no_spec_is_not_made_into_an_order() {
    assert_eq!(
        order_of(&launch(&order(), None), &TestSealing),
        Err(RecordError::NoSpec)
    );
}

/// A sealed value that fails to open is a sealing error, never silently read as an empty value.
#[test]
fn a_sealed_value_that_does_not_open_is_an_error_not_an_empty_value() {
    let mut spec = spec_of(&order(), recording(), &TestSealing).unwrap();
    spec.env[0].value.sealed = TestSealing.seal("demo", "OTHER", b"v").unwrap();
    assert!(matches!(
        order_of(&launch(&order(), Some(spec)), &TestSealing),
        Err(RecordError::Sealing(_))
    ));
}

/// A recorded hooks document that is not a JSON object fails the read with a hooks error.
#[test]
fn hooks_that_are_not_a_document_are_an_error() {
    let mut spec = spec_of(&order(), recording(), &TestSealing).unwrap();
    spec.surfaces.hooks_json = "[1]".to_string();
    assert!(matches!(
        order_of(&launch(&order(), Some(spec)), &TestSealing),
        Err(RecordError::Hooks(_))
    ));
}

/// A launch recorded with no workspace reads back as the live-project axis.
#[test]
fn a_spec_with_no_workspace_axis_launches_in_the_project() {
    let mut order = order();
    order.workspace = Workspace::default();
    order.resume = None;
    let spec = spec_of(&order, recording(), &TestSealing).unwrap();
    let mut launch = launch(&order, Some(spec));
    launch.workspace = None;
    let read = order_of(&launch, &TestSealing).unwrap();
    assert_eq!(read.workspace.axis, Axis::None);
}

/// A git identity with only its name, or only its email, is still an identity;
/// one with neither is none.
#[test]
fn a_git_user_with_either_half_reads_back_and_one_with_neither_is_none() {
    for (name, email) in [("Alice", ""), ("", "alice@example.com"), ("", "")] {
        let mut order = order();
        order.git_user = (!name.is_empty() || !email.is_empty()).then(|| GitUser {
            name: name.to_string(),
            email: email.to_string(),
        });
        let spec = spec_of(&order, recording(), &TestSealing).unwrap();
        assert_eq!(
            order_of(&launch(&order, Some(spec)), &TestSealing),
            Ok(order),
            "{name:?} {email:?}"
        );
    }
}
