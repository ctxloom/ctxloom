//! A role's `env:` entries act: a named variable of the command's environment, and one of the project's `.env`, reach the agent of a
//! one-off request under the names the role gives them, and nothing else of the person's environment does. A name that cannot be filled
//! is said, by name and never by value. The values are made up and begin with `test-`.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of what an agent was started with: it reads the record of the stand-in"
)]

use next_acceptance::world::World;
use serde_json::Value;

const AGENT: &str = "one-off";

/// The environment that the stand-in agent of the last one-off request was started with.
fn started_with(world: &World) -> Value {
    world
        .agent(AGENT)
        .events_of("start")
        .last()
        .map(|start| start["env"].clone())
        .expect("the agent started")
}

fn asked(world: &mut World) -> next_acceptance::driver::Ran {
    world
        .start_cmd(r#"ctxloom run --one-shot "check the tests""#)
        .expect("started");
    world.started[0].wait()
}

#[test]
fn a_variable_of_the_commands_environment_reaches_the_agent_under_the_roles_name_and_the_rest_does_not(
) {
    let mut world = World::new();
    world.role("default").env = vec![
        ("EDITION".into(), "${env:OUTSIDE_EDITION}".into()),
        (
            "NOT_LISTED_ANYWHERE_ELSE".into(),
            "${env:OUTSIDE_OTHER}".into(),
        ),
    ];
    world
        .d
        .extra_env
        .push(("OUTSIDE_EDITION".into(), "blue".into()));
    world
        .d
        .extra_env
        .push(("OUTSIDE_OTHER".into(), "test-other".into()));
    world
        .d
        .extra_env
        .push(("PERSONS_SECRET".into(), "test-persons-secret".into()));
    let ran = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    let env = started_with(&world);
    assert_eq!(env["EDITION"], "blue", "{env}");
    assert_eq!(env["NOT_LISTED_ANYWHERE_ELSE"], "test-other", "{env}");
    assert!(env.get("PERSONS_SECRET").is_none(), "{env}");
    assert!(env.get("OUTSIDE_EDITION").is_none(), "{env}");
}

#[test]
fn a_name_that_cannot_be_filled_is_said_by_name_and_the_request_goes_on_without_it() {
    let mut world = World::new();
    world.role("default").env = vec![("EDITION".into(), "${env:NOBODY_SET_THIS}".into())];
    let ran = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(started_with(&world).get("EDITION").is_none());
    assert!(
        ran.stderr.contains("EDITION") && ran.stderr.contains("NOBODY_SET_THIS"),
        "{}",
        ran.said()
    );
}

#[test]
fn a_name_that_ctxloom_sets_for_the_program_is_not_replaced_by_the_role_and_the_start_says_so() {
    let mut world = World::new();
    world.role("default").env = vec![("CLAUDE_CONFIG_DIR".into(), "${env:OUTSIDE_DOOR}".into())];
    world
        .d
        .extra_env
        .push(("OUTSIDE_DOOR".into(), "test-elsewhere".into()));
    let ran = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    let env = started_with(&world);
    assert_ne!(env["CLAUDE_CONFIG_DIR"], "test-elsewhere", "{env}");
    assert!(
        ran.stderr.contains("CLAUDE_CONFIG_DIR") && ran.stderr.contains("sets itself"),
        "{}",
        ran.said()
    );
}

/// The person says yes to the project, as she does at her terminal.
fn trust(world: &mut World) {
    let mut terminal = world
        .d
        .terminal(&["project".into(), "trust".into()])
        .expect("a terminal");
    terminal
        .wait(next_acceptance::driver::deadline(), |s| s.contains("[y/N]"))
        .expect("the question");
    terminal.type_line("y").expect("an answer");
    terminal
        .wait(next_acceptance::driver::deadline(), |s| {
            s.contains("Trusted:")
        })
        .expect("the yes was kept");
}

#[test]
fn a_named_value_of_the_projects_dotenv_comes_in_once_the_project_is_trusted_and_the_file_itself_does_not(
) {
    let mut world = World::new();
    world.role("default").env = vec![("FROM_FILE".into(), "${dotenv:KEY_IN_FILE}".into())];
    world.d.ensure_project();
    std::fs::write(
        world.d.project.join(".env"),
        "KEY_IN_FILE=test-from-the-file\nNOT_NAMED=test-not-named\n",
    )
    .expect("a .env");
    // Before the yes the file is not opened: the name is left out and the start says that the file is held back.
    let ran = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(started_with(&world).get("FROM_FILE").is_none());
    assert!(
        ran.stderr.contains(".env") && ran.stderr.contains("trust"),
        "{}",
        ran.said()
    );
    trust(&mut world);
    world.started.clear();
    let ran = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    let env = started_with(&world);
    assert_eq!(env["FROM_FILE"], "test-from-the-file", "{env}");
    assert!(
        env.get("NOT_NAMED").is_none() && env.get("KEY_IN_FILE").is_none(),
        "{env}"
    );
    assert!(!ran.said().contains("test-from-the-file"), "{}", ran.said());
}

#[test]
fn a_role_whose_env_names_a_ctxloom_variable_is_refused_at_once_by_the_name_and_where_it_stands() {
    let mut world = World::new();
    world.role("default").env = vec![("CTXLOOM_ELSE".into(), "${env:OUTSIDE_ELSE}".into())];
    world
        .d
        .extra_env
        .push(("OUTSIDE_ELSE".into(), "test-else".into()));
    let began = std::time::Instant::now();
    let ran = asked(&mut world);
    assert!(
        began.elapsed() < std::time::Duration::from_secs(10),
        "no word for {:?}: {}",
        began.elapsed(),
        ran.said()
    );
    assert_ne!(ran.code, Some(0), "{}", ran.said());
    assert!(ran.stderr.contains("CTXLOOM_ELSE"), "{}", ran.said());
    // Where it stands: the role and the library's file.
    assert!(
        ran.stderr.contains("default") && ran.stderr.contains("config.yaml"),
        "{}",
        ran.said()
    );
    assert!(!ran.said().contains("test-else"), "{}", ran.said());
}
