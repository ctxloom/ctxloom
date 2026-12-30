//! The companions of a run, with the real program, its bus and the stand-in agent: a companion that does not end, one that writes for
//! ever, one that starts a helper and exits, and a secret that a companion's answer holds. Each is a program in the folder that the test's
//! programs are found in, and what it did is read from what it left there.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of what is on a disk and in the process table: it reads both as they are"
)]

use std::path::Path;
use std::time::{Duration, Instant};

use next_acceptance::library_fixture::{Companion, How};
use next_acceptance::world::World;

const WORKER: &str = "amber-quiet-heron";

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

fn given(world: &World) -> String {
    world
        .runs_of(WORKER)
        .last()
        .map(|run| run.guidance.join("\n"))
        .unwrap_or_default()
}

fn screen(world: &World) -> String {
    world
        .workers
        .get(WORKER)
        .and_then(|w| w.terminal.as_ref())
        .map(next_acceptance::driver::Terminal::screen)
        .unwrap_or_default()
}

/// Whether the process `pid` runs: gone, or ended and not yet reaped, is not.
fn runs(pid: &str) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    !stat.is_empty()
        && !stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
}

/// The helpers that the companion's program started, as the program wrote their numbers; none ran at that moment's end.
fn assert_helpers_gone(world: &World, companion: &Companion) {
    let text = std::fs::read_to_string(companion.pids_file(&world.d.bin)).unwrap_or_default();
    assert!(!text.trim().is_empty(), "the program started no helper");
    let until = Instant::now() + Duration::from_secs(10);
    for pid in text.split_whitespace() {
        while runs(pid) {
            assert!(Instant::now() < until, "the helper {pid} still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn started_in_time(world: &mut World, longest: Duration) {
    let began = Instant::now();
    world
        .start_own(WORKER, "scribe")
        .expect("the agent started");
    assert!(
        began.elapsed() < longest,
        "the start took {:?}, and a companion may take one second",
        began.elapsed()
    );
}

#[test]
fn a_companion_that_does_not_end_is_given_its_limit_the_run_starts_without_it_and_its_helper_goes()
{
    let mut world = world_with(|c| c.how = How::Hangs);
    started_in_time(&mut world, Duration::from_secs(60));
    let at = world.d.companions[0].clone();
    assert!(
        !given(&world).contains("COMPANION-TASKS"),
        "{}",
        given(&world)
    );
    assert!(given(&world).contains("NAMING"));
    let said = screen(&world);
    assert!(
        said.contains(
            "the guidance of the companion acme is missing: its program did not end in time"
        ),
        "{said}"
    );
    assert_helpers_gone(&world, &at);
}

#[test]
fn a_companion_that_writes_for_ever_is_cut_off_and_the_run_starts_without_it() {
    let mut world = world_with(|c| c.how = How::Endless);
    started_in_time(&mut world, Duration::from_secs(60));
    assert!(!given(&world).contains("COMPANION-TASKS"));
    assert!(given(&world).contains("NAMING"));
    let said = screen(&world);
    assert!(
        said.contains("the guidance of the companion acme is missing"),
        "{said}"
    );
}

#[test]
fn a_companion_that_starts_a_helper_and_exits_has_the_helper_ended_and_is_given_to_the_agent() {
    let mut world = world_with(|c| c.how = How::Leaves);
    started_in_time(&mut world, Duration::from_secs(60));
    let at = world.d.companions[0].clone();
    assert!(
        given(&world).contains("COMPANION-TASKS"),
        "{}",
        given(&world)
    );
    assert_helpers_gone(&world, &at);
}

#[test]
fn a_companion_is_run_once_for_the_run() {
    let mut world = world_with(|_| {});
    started_in_time(&mut world, Duration::from_secs(60));
    let c = world.d.companions[0].clone();
    let asked = std::fs::read_to_string(c.ran_file(&world.d.bin)).unwrap_or_default();
    assert_eq!(asked.lines().count(), 1, "the program was run {asked:?}");
}

/// A value that is new for each run, never printed.
fn fresh_secret() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("planted-{:x}-{:x}", std::process::id(), nanos)
}

/// Every file under `dir` that holds `secret`, but the homes of the agents, where the program's own files are.
fn holding(dir: &Path, secret: &str, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            let is_home = path.file_name().is_some_and(|n| n == "home")
                && path
                    .parent()
                    .and_then(Path::parent)
                    .is_some_and(|w| w.file_name().is_some_and(|n| n == "workers"));
            if !is_home {
                holding(&path, secret, found);
            }
        } else if std::fs::read(&path)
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
fn a_secret_in_a_companions_answer_reaches_the_agents_home_and_no_event_message_log_or_error() {
    let secret = fresh_secret();
    let mut world = world_with(|_| {});
    world.d.companions[0].more = format!(
        "  mcp:\n    search:\n      command: search\n      env:\n        TOKEN: {secret}\n      headers:\n        Authorization: {secret}\n"
    );
    world.start_own(WORKER, "scribe").expect("started");
    let home = world.d.data.join("workers/amber-quiet-heron_1/home");
    // It is given: a companion's server is the program's to read, as any bundle's.
    let mcp: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("ctxloom-mcp.json")).expect("the servers' file"),
    )
    .expect("json");
    assert_eq!(mcp["mcpServers"]["search"]["env"]["TOKEN"], secret.as_str());
    // Nowhere else: no event, message, log or record of the data directory, no argument list, no word of the person's screen.
    let mut leaked = Vec::new();
    holding(&world.d.data, &secret, &mut leaked);
    assert!(leaked.is_empty(), "the secret is in {leaked:?}");
    assert!(
        holders_of(&secret).is_empty(),
        "argument lists hold the secret"
    );
    let starts = world.agent(WORKER).events_of("start");
    assert!(!starts
        .iter()
        .any(|s| s["args"].to_string().contains(&secret)));
    assert!(!screen(&world).contains(&secret));
}

#[test]
fn what_a_companion_prints_when_it_fails_is_in_no_log_event_or_error() {
    let secret = fresh_secret();
    let mut world = world_with(|c| c.how = How::Errors);
    world.d.companions[0].prints = secret.clone();
    world.start_own(WORKER, "scribe").expect("started");
    let said = screen(&world);
    assert!(
        said.contains(
            "the guidance of the companion acme is missing: its program ended with an error"
        ),
        "{said}"
    );
    assert!(!said.contains(&secret));
    let mut leaked = Vec::new();
    holding(&world.d.data, &secret, &mut leaked);
    assert!(
        leaked.is_empty(),
        "what the companion printed is in {leaked:?}"
    );
}
