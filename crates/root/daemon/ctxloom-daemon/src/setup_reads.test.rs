//! The setup reads, answered where the caller stands (step 10c U5, U6).

use daemon_api::{SetupAnswer, SetupRead, SetupReads};
use daemon_proto::v1;

use super::SetupReaders;
use ctxloom_compose::fixtures::World;

fn readers(world: &World) -> SetupReaders {
    let temp = world.dir().join("tmp");
    crate::fixtures::mkdirs(&temp);
    SetupReaders {
        home: world.home(),
        temp,
        stamp: "v9.9.9-abc".to_string(),
        dead_letters: None,
    }
}

/// A world whose working directory is a project.
fn project() -> World {
    let world = World::new("setup-reads");
    crate::fixtures::mkdirs(world.work().join(".ctxloom"));
    crate::fixtures::put_mode(
        world.work().join(".ctxloom/config.yaml"),
        "schema_version: 9\n",
        0o644,
    );
    world
}

/// The caller's directory: the world's project.
fn cwd(world: &World) -> String {
    world.work().display().to_string()
}

/// The caller's environment, as its request carries it.
fn pairs(world: &World) -> Vec<(String, String)> {
    world
        .env()
        .vars()
        .filter_map(|(name, value)| Some((name.to_str()?.to_string(), value.to_str()?.to_string())))
        .collect()
}

/// Doctor is diagnosed at the caller's directory with the daemon's build stamp in its version row,
/// and `--deps` narrows it to this machine's checks alone (step 10c U5, U6).
#[test]
fn doctor_is_diagnosed_at_the_callers_directory() {
    let world = project();
    let answer = readers(&world)
        .read(
            &cwd(&world),
            &pairs(&world),
            &client_args::Flags::default(),
            SetupRead::Doctor { deps: false },
        )
        .unwrap();
    let SetupAnswer::Doctor(doctor) = answer else {
        panic!("{answer:?}")
    };
    let version = doctor.checks.iter().find(|c| c.check == "version").unwrap();
    assert!(version.detail.contains("v9.9.9-abc"), "{version:?}");
    // `--deps`: this machine's checks alone.
    let only = readers(&world)
        .read(
            &cwd(&world),
            &pairs(&world),
            &client_args::Flags::default(),
            SetupRead::Doctor { deps: true },
        )
        .unwrap();
    let SetupAnswer::Doctor(only) = only else {
        panic!("{only:?}")
    };
    assert_eq!(only.checks.len(), 1, "{:?}", only.checks);
}

/// `init prompt` answers the setup interview of the caller's catalog, ending in a newline as it has
/// always been printed.
#[test]
fn init_prompt_is_the_callers_interview() {
    let world = project();
    let answer = readers(&world)
        .read(
            &cwd(&world),
            &pairs(&world),
            &client_args::Flags::default(),
            SetupRead::InitPrompt,
        )
        .unwrap();
    let SetupAnswer::InitPrompt(prompt) = answer else {
        panic!("{answer:?}")
    };
    assert!(
        prompt.text.ends_with('\n') && prompt.text.len() > 100,
        "{prompt:?}"
    );
}

/// The doctor credentials row is read from the caller's environment: a warning without the token
/// (the primary signs in) and ok with it (doctor.feature; owner ruling 2026-11-19).
#[test]
fn doctors_credentials_row_reads_the_callers_environment() {
    let world = project();
    let row = |env: &[(String, String)]| match readers(&world)
        .read(
            &cwd(&world),
            env,
            &client_args::Flags::default(),
            SetupRead::Doctor { deps: false },
        )
        .unwrap()
    {
        SetupAnswer::Doctor(doctor) => doctor
            .checks
            .into_iter()
            .find(|c| c.check == "credentials")
            .unwrap(),
        other => panic!("{other:?}"),
    };
    // The built-in source: the primary signs in, only a child is refused
    // (owner ruling 2026-11-19).
    assert_eq!(row(&pairs(&world)).status, "warn");
    let mut env = pairs(&world);
    env.push(("CLAUDE_CODE_OAUTH_TOKEN".to_string(), "x".to_string()));
    assert_eq!(row(&env).status, "ok");
}

/// `doctor --check engine-wiring` reads the caller's project: its work directory is the caller's
/// and its backends are listed.
#[test]
fn manage_check_reads_the_callers_project() {
    let world = project();
    let answer = readers(&world)
        .read(
            &cwd(&world),
            &pairs(&world),
            &client_args::Flags::default(),
            SetupRead::CheckManage,
        )
        .unwrap();
    let SetupAnswer::CheckManage(check) = answer else {
        panic!("{answer:?}")
    };
    assert!(check.work_dir.ends_with("work"), "{check:?}");
    assert!(!check.backends.is_empty());
}

/// The world's project with `config` as its config file.
fn project_with(config: &str) -> World {
    let world = World::new("setup-reads-auth");
    crate::fixtures::mkdirs(world.work().join(".ctxloom"));
    crate::fixtures::put_mode(world.work().join(".ctxloom/config.yaml"), config, 0o644);
    world
}

fn auth_status(world: &World, env: &[(String, String)]) -> v1::GetAuthStatusResponse {
    match readers(world)
        .read(
            &cwd(world),
            env,
            &client_args::Flags::default(),
            SetupRead::AuthStatus,
        )
        .unwrap()
    {
        SetupAnswer::AuthStatus(status) => status,
        other => panic!("{other:?}"),
    }
}

/// The `init` token guide reads the caller's environment, never the daemon's, and says only whether
/// the credential is exported, never its value.
#[test]
fn the_auth_status_reads_the_callers_environment() {
    let world = project_with(
        "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      env: [CLAUDE_CODE_OAUTH_TOKEN]\n",
    );
    assert!(
        !auth_status(&world, &pairs(&world)).agent_token_exported,
        "no token is exported where the caller stands"
    );
    let mut env = pairs(&world);
    env.push(("CLAUDE_CODE_OAUTH_TOKEN".to_string(), "x".to_string()));
    let status = auth_status(&world, &env);
    assert!(status.agent_token_exported, "{status:?}");
    assert!(
        !format!("{status:?}").contains("\"x\""),
        "never the value: {status:?}"
    );
}

/// An engine whose credential source is a file alone authenticates no child, so the auth status
/// names it as that refusal by code and args (owner ruling 64).
#[test]
fn a_file_only_source_is_said_as_the_refusal_a_childs_run_meets() {
    let world = project_with(
        "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      file: /h/.claude/.credentials.json\n",
    );
    let status = auth_status(&world, &pairs(&world));
    let said = status.file_only.first().expect("a file-only notice");
    assert_eq!(said.code, "runs-file-only-credential", "{status:?}");
    assert!(
        said.args
            .iter()
            .any(|arg| arg.name == "engine" && arg.value == "claude-code"),
        "{said:?}"
    );
}

/// Doctor says the dead letters the daemon's store keeps in its `dead-letters` row, and a daemon
/// with no such source says no row.
#[test]
fn doctor_says_the_dead_letters_the_store_keeps() {
    let world = project();
    let rows = |readers: SetupReaders| match readers
        .read(
            &cwd(&world),
            &pairs(&world),
            &client_args::Flags::default(),
            SetupRead::Doctor { deps: false },
        )
        .unwrap()
    {
        SetupAnswer::Doctor(doctor) => doctor.checks,
        other => panic!("{other:?}"),
    };
    assert!(!rows(readers(&world))
        .iter()
        .any(|c| c.check == "dead-letters"));
    let mut with = readers(&world);
    with.dead_letters = Some(std::sync::Arc::new(|| {
        Ok(vec![doctor_checks::DeadLetterFinding {
            component: "session-index".to_string(),
            stream: "sessions/0192".to_string(),
            session: None,
            why: "ANGZARR_REASON_X".to_string(),
        }])
    }));
    let checks = rows(with);
    let row = checks.iter().find(|c| c.check == "dead-letters").unwrap();
    assert_eq!(row.status, "warn");
    assert!(row.detail.contains("session-index"), "{row:?}");
}
