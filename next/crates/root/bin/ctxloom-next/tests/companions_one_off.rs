//! The companions of a one-off request, as they were of every run before it went over the new core: asked once, all at the same time,
//! each within the person's own time; what they bring is given to the agent and stands in the start; one that is missing, slow or fails
//! is said on the person's screen, and the request goes on without it. Each is a program in the folder that the test's programs are
//! found in, and what it did is read from what it left there.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of what is on a disk and in the process table: it reads both as they are"
)]

use std::time::{Duration, Instant};

use next_acceptance::library_fixture::{Companion, How};
use next_acceptance::world::World;

const AGENT: &str = "one-off";

/// A world whose project has the role `scribe` with one fragment, and the companion `acme` as `companion` makes it.
fn world_with(companion: impl FnOnce(&mut Companion)) -> World {
    let mut world = World::new();
    world.d.library.fragment("house", "naming", "NAMING");
    world.d.library.role("scribe", &["house"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    let mut acme = Companion::new("acme");
    acme.fragments = vec![("tasks".to_owned(), "COMPANION-TASKS".to_owned())];
    companion(&mut acme);
    world.d.companions.push(acme);
    // One second is what a companion that does not end is given, and no more.
    world
        .d
        .settings
        .insert("companions.within".to_owned(), "1".to_owned());
    world
}

/// The request is asked and runs to its end; what it printed and how long it took.
fn asked(world: &mut World) -> (next_acceptance::driver::Ran, Duration) {
    let began = Instant::now();
    world
        .start_cmd(r#"ctxloom run scribe --one-shot "check the tests""#)
        .expect("started");
    let ran = world.started[0].wait();
    (ran, began.elapsed())
}

/// What the agent of the request was given as its guidance.
fn given(world: &World) -> String {
    world
        .runs_of(AGENT)
        .last()
        .map(|run| run.guidance.join("\n"))
        .unwrap_or_default()
}

#[test]
fn a_companion_of_the_person_brings_its_guidance_to_the_agent_of_a_one_off_request() {
    let mut world = world_with(|_| {});
    let (ran, _) = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(
        given(&world).contains("COMPANION-TASKS"),
        "{}",
        given(&world)
    );
    assert!(given(&world).contains("NAMING"), "{}", given(&world));
}

#[test]
fn a_companion_is_run_once_for_a_one_off_request() {
    let mut world = world_with(|_| {});
    let (ran, _) = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    let c = world.d.companions[0].clone();
    let asked = std::fs::read_to_string(c.ran_file(&world.d.bin)).unwrap_or_default();
    assert_eq!(asked.lines().count(), 1, "the program was run {asked:?}");
}

#[test]
fn a_companion_that_does_not_end_is_given_its_limit_and_the_request_goes_on_without_it() {
    let mut world = world_with(|c| c.how = How::Hangs);
    let (ran, took) = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(took < Duration::from_secs(60), "it took {took:?}");
    assert!(!given(&world).contains("COMPANION-TASKS"));
    assert!(given(&world).contains("NAMING"));
    assert!(
        ran.stderr.contains(
            "the guidance of the companion acme is missing: its program did not end in time"
        ),
        "{}",
        ran.said()
    );
}

#[test]
fn a_companion_that_ends_with_an_error_is_said_and_the_request_goes_on_without_it() {
    let mut world = world_with(|c| c.how = How::Errors);
    let (ran, _) = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(!given(&world).contains("COMPANION-TASKS"));
    assert!(
        ran.stderr.contains(
            "the guidance of the companion acme is missing: its program ended with an error"
        ),
        "{}",
        ran.said()
    );
}

#[test]
fn a_companion_that_is_not_installed_is_said_and_the_request_goes_on_without_it() {
    let mut world = world_with(|c| c.how = How::NotInstalled);
    let (ran, _) = asked(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(given(&world).contains("NAMING"));
    assert!(
        ran.stderr
            .contains("the guidance of the companion acme is missing"),
        "{}",
        ran.said()
    );
}

/// A value that is new for each run, never printed.
fn fresh_secret() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("planted-{:x}-{:x}", std::process::id(), nanos)
}

/// Every file under `dir` that holds `secret`, but the homes of the agents, where the program's own files are.
fn holding(dir: &std::path::Path, secret: &str, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let is_home = path.file_name().is_some_and(|n| n == "home")
                && path
                    .parent()
                    .and_then(std::path::Path::parent)
                    .is_some_and(|w| w.file_name().is_some_and(|n| n == "workers"));
            if !is_home {
                holding(&path, secret, found);
            }
        } else if kind.is_file()
            && std::fs::read(&path)
                .is_ok_and(|bytes| bytes.windows(secret.len()).any(|w| w == secret.as_bytes()))
        {
            found.push(path.display().to_string());
        }
    }
}

/// The processes whose argument list holds `secret`: by number only.
fn holders_of(secret: &str) -> Vec<String> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter(|e| {
            std::fs::read(e.path().join("cmdline"))
                .is_ok_and(|c| c.windows(secret.len()).any(|w| w == secret.as_bytes()))
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn a_secret_in_a_companions_server_reaches_the_agents_home_and_no_event_record_log_or_error_of_the_new_core(
) {
    let secret = fresh_secret();
    let mut world = world_with(|_| {});
    world.d.companions[0].more = format!(
        "  mcp:\n    search:\n      command: search\n      env:\n        TOKEN: {secret}\n      headers:\n        Authorization: {secret}\n"
    );
    // The agent is held in its turn: the files of its home that can hold a secret go with the run's end.
    world.plan(AGENT)["held"] = serde_json::json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run scribe --one-shot "check the tests""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    // It is given: a companion's server is the program's to read, as any bundle's.
    let file = std::fs::read_dir(world.d.data.join("workers"))
        .expect("the workers")
        .flatten()
        .map(|e| e.path().join("home/ctxloom-mcp.json"))
        .find(|p| p.exists())
        .expect("the file of the servers in the home of the agent");
    let mcp: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(file).expect("the servers' file"))
            .expect("json");
    assert_eq!(mcp["mcpServers"]["search"]["env"]["TOKEN"], secret.as_str());
    let agent = world.agent(AGENT);
    agent
        .order(&serde_json::json!({"op":"write","text":"done"}))
        .expect("written");
    world.wait_event(AGENT, "wrote", 1).expect("wrote");
    agent
        .order(&serde_json::json!({"op":"end"}))
        .expect("ended");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    // Nowhere else: no event, record or log of the data directory, no argument list, no word of what the request said.
    let mut leaked = Vec::new();
    holding(&world.d.data, &secret, &mut leaked);
    assert!(leaked.is_empty(), "the secret is in {leaked:?}");
    assert!(
        holders_of(&secret).is_empty(),
        "argument lists hold the secret"
    );
    assert!(!ran.said().contains(&secret), "{}", ran.said());
}

#[test]
fn what_a_companion_prints_when_it_fails_is_in_no_log_event_or_error_of_a_one_off_request() {
    let secret = fresh_secret();
    let mut world = world_with(|c| c.how = How::Errors);
    world.d.companions[0].prints = secret.clone();
    let (ran, _) = asked(&mut world);
    assert!(!ran.said().contains(&secret), "{}", ran.said());
    let mut leaked = Vec::new();
    holding(&world.d.data, &secret, &mut leaked);
    assert!(
        leaked.is_empty(),
        "what the companion printed is in {leaked:?}"
    );
}
