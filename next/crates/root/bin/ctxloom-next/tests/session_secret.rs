//! A secret in the entry of a server of a TRUSTED project (in its environment, its headers and its arguments) is in no event of the new
//! core, in neither store of the daemon as raw bytes, in the list, in the answers of the door, nor in any log: the launch has a server by
//! its name and its content id only. The secret is made up and begins with `test-`.
//!
//! The scan is shown to find what is there: the same scan, over a home where the secret was recorded once on purpose (it is the text of the
//! request, which the session records), finds it.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of what is on a disk: it reads every file of its own home as bytes"
)]

use std::path::Path;

use door_proto::sessiondoor::v1::{open_session_answer::Answer, OpenSessionRequest};
use local_record::Record;
use next_acceptance::world::World;
use worker_cli::{GrpcDesk, Patience, SessionDesk as _};
use worker_host::Places;

const SECRET: &str = "test-secret-8d41f0c2";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

/// Every file under `dir` that holds `secret`.
fn holding(dir: &Path, secret: &str, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        // Only what is a directory or a regular file: a pipe or a socket of the home is not read (a read of one waits for ever).
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            holding(&path, secret, found);
        } else if kind.is_file()
            && std::fs::read(&path)
                .is_ok_and(|bytes| bytes.windows(secret.len()).any(|w| w == secret.as_bytes()))
        {
            found.push(path.display().to_string());
        }
    }
}

/// A world whose project is trusted and whose role `default` has a server that holds the secret three ways.
fn world() -> World {
    let mut world = World::new();
    // angzarr stamps its events with the real time: the home's clock (it starts in 2027) is set to the machine's moment, or every alarm is due.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a time");
    world
        .d
        .clock
        .set(worker_ports::At::from_unix(now))
        .expect("the clock is set");
    world.d.library.fragment("house", "naming", "NAMING");
    world.d.library.role("default", &["house"]);
    world.d.ensure_project();
    world.role("default");
    world.d.library_roles.push("default".to_owned());
    world.d.library.write(&world.d.project);
    let bundle = world.d.project.join(".ctxloom/content/bundles/v2/house");
    write(
        &bundle.join("mcp/search.yaml"),
        &format!(
            "command: search\nargs: [--key, {SECRET}]\nenv:\n  TOKEN: {SECRET}\nheaders:\n  Authorization: {SECRET}\n"
        ),
    );
    let mut terminal = world
        .d
        .terminal(&["project".into(), "trust".into()])
        .expect("a terminal");
    terminal
        .wait(next_acceptance::driver::deadline(), |s| s.contains("[y/N]"))
        .expect("the question");
    terminal.type_line("y").expect("an answer");
    let pid = terminal.child.id();
    assert!(world.d.wait_gone(pid, next_acceptance::driver::deadline()));
    world.cmd("ctxloom worker list").expect("a daemon");
    world
}

/// Opens the session with `text`, follows its row until the start was made, and says what the door and the list said, all as text.
fn open_and_follow(world: &World, text: &str) -> String {
    let places = Places::at(&world.d.data).expect("places");
    let bytes = std::fs::read(places.daemon_record()).expect("the daemon's record");
    let record = Record::<()>::decode(&bytes).expect("a record");
    let desk = GrpcDesk::new(record, Patience::commands());
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let opened = runtime
        .block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(25),
                desk.open_session(OpenSessionRequest {
                    call_id: "call-1".to_owned(),
                    role: "default".to_owned(),
                    directory: world.d.project.display().to_string(),
                    text: text.to_owned(),
                    degraded: false,
                }),
            )
            .await
        })
        .unwrap_or_else(|_| {
            let log = std::fs::read_to_string(places.supervisor_log()).unwrap_or_default();
            panic!("no answer\n{log}")
        })
        .expect("answered");
    let Some(Answer::Opened(opened)) = opened.answer else {
        panic!("opened: {opened:?}");
    };
    // The start was made when the list says so: the projection tells, and nothing waits for a time.
    let row = runtime
        .block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(20),
                desk.follow_session_until("call-1", |r| r.state == "starting"),
            )
            .await
        })
        .unwrap_or_else(|_| {
            let log = std::fs::read_to_string(places.supervisor_log()).unwrap_or_default();
            panic!("the list never said that the start was made\n{log}")
        })
        .expect("followed")
        .expect("a row");
    assert_eq!(row.state, "starting", "{row:?}");
    format!("{opened:?} {row:?}")
}

/// Every file of the daemon's data directory (both stores, their logs, the records and the supervisor's log) and of the person's home that
/// holds the secret. The project is not looked in: the secret is there, in the entry, where its author put it.
fn found_in(world: &World) -> Vec<String> {
    let mut found = Vec::new();
    holding(&world.d.data, SECRET, &mut found);
    holding(&world.d.home, SECRET, &mut found);
    found
}

#[test]
fn a_secret_in_the_entry_of_a_server_of_a_trusted_project_is_nowhere_that_the_new_core_writes() {
    let world = world();
    let said = open_and_follow(&world, "check the tests");
    assert!(!said.contains(SECRET), "what the door said");
    assert_eq!(
        found_in(&world),
        Vec::<String>::new(),
        "files that hold the secret"
    );
}

#[test]
fn the_scan_finds_a_secret_that_was_recorded_once_on_purpose() {
    let world = world();
    // The text of the request is recorded by the session: the secret is in an event, in the store and in nothing else on purpose.
    let _ = open_and_follow(&world, &format!("the key is {SECRET}"));
    let found = found_in(&world);
    assert!(
        found.iter().any(|f| f.contains("sessions.db")),
        "the scan sees the event in the new store: {found:?}"
    );
}

/// A one-off request that is run to its end, with the agent held in its turn until the test lets it answer.
fn run_to_its_end(world: &mut World) -> next_acceptance::driver::Ran {
    const AGENT: &str = "one-off";
    world.plan(AGENT)["held"] = serde_json::json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run --one-shot "check the tests""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    let agent = world.agent(AGENT);
    agent
        .order(&serde_json::json!({"op":"write","text":"the tests pass"}))
        .expect("written");
    world.wait_event(AGENT, "wrote", 1).expect("wrote");
    agent
        .order(&serde_json::json!({"op":"end"}))
        .expect("ended");
    world.started[0].wait()
}

#[test]
fn a_secret_in_the_entry_of_a_server_is_in_no_file_of_the_runner_after_a_run_that_ran() {
    let mut world = world();
    let ran = run_to_its_end(&mut world);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert!(
        !ran.said().contains(SECRET),
        "what the request said and wrote"
    );
    // The runner's own store, its door and its home, as the run left them: the entry was read by the runner for the agent, and for nothing
    // else.
    assert_eq!(
        found_in(&world),
        Vec::<String>::new(),
        "files that hold the secret"
    );
}
