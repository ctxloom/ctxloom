//! A secret in what a role brings (a server's environment, a hook's argument, a skill's text) reaches the agent's own home, where the
//! program reads it, and nowhere else: in no event, message, log or record of ctxloom-next's data directory, and in no argument list of
//! a process. The runner makes these things from the library's files at the launch; the daemon and the bus never hold them.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of what is on a disk and in the process table: it reads both as they are"
)]

use std::path::Path;

use next_acceptance::world::World;

const SECRET: &str = "planted-value-93b1c7";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

/// Every file under `dir` that holds the secret, but the homes of the agents, where the program's own files are.
fn holding(dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            // `workers/<name>/home` is the agent's own configuration folder: its files are private and are the one place for these.
            let is_home = path.file_name().is_some_and(|n| n == "home")
                && path
                    .parent()
                    .and_then(Path::parent)
                    .is_some_and(|w| w.file_name().is_some_and(|n| n == "workers"));
            if !is_home {
                holding(&path, found);
            }
        } else if std::fs::read(&path).is_ok_and(|bytes| {
            bytes
                .windows(SECRET.len())
                .any(|window| window == SECRET.as_bytes())
        }) {
            found.push(path.display().to_string());
        }
    }
}

#[test]
fn a_planted_secret_is_in_the_agents_home_and_in_no_event_message_log_or_argument_list() {
    let mut world = World::new();
    world.d.library.fragment("house", "naming", "NAMING");
    world.d.library.role("scribe", &["house"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    let bundle = world.d.project.join(".ctxloom/content/bundles/v2/house");
    write(
        &bundle.join("mcp/search.yaml"),
        &format!("command: search\nenv:\n  TOKEN: {SECRET}\nheaders:\n  Authorization: {SECRET}\n"),
    );
    write(
        &bundle.join("hooks/pre_shell/check.yaml"),
        &format!("command: check\nargs: [--key, {SECRET}]\n"),
    );
    write(
        &bundle.join("skills/review/SKILL.md"),
        &format!("---\nname: review\ndescription: d\n---\nThe key is {SECRET}\n"),
    );
    // She has said yes to the project, so that the server and the hook are given.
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
    world
        .start_own("amber-quiet-heron", "scribe")
        .expect("started");
    let home = world.d.data.join("workers/amber-quiet-heron/home");
    let mut files = Vec::new();
    holding(&home, &mut files);
    // It is given: the server's file in the home has the value, for the program to read.
    let mcp = std::fs::read_to_string(home.join("ctxloom-mcp.json")).expect("the servers' file");
    assert!(mcp.contains(SECRET), "the program was not given the server");
    // Nowhere else.
    let mut leaked = Vec::new();
    holding(&world.d.data, &mut leaked);
    assert!(leaked.is_empty(), "the secret is in {leaked:?}");
    // No argument list of any process on this machine has it.
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        assert!(
            !cmdline
                .windows(SECRET.len())
                .any(|window| window == SECRET.as_bytes()),
            "an argument list holds the secret: {} {:?}",
            entry.path().display(),
            String::from_utf8_lossy(&cmdline)
                .replace('\0', " ")
                .replace(SECRET, "<SECRET>")
        );
    }
    // Nor the arguments that the program was started with.
    let starts = world.agent("amber-quiet-heron").events_of("start");
    assert!(
        !starts
            .iter()
            .any(|s| s["args"].to_string().contains(SECRET)),
        "the program's arguments hold the secret"
    );
    // What the person was told at the start names the items and none of their values.
    let screen = world
        .workers
        .get("amber-quiet-heron")
        .and_then(|w| w.terminal.as_ref())
        .map(next_acceptance::driver::Terminal::screen)
        .unwrap_or_default();
    assert!(!screen.contains(SECRET), "{screen}");
}
