//! A secret in what a role brings (a server's environment, a hook's argument, a skill's text) reaches the agent's own home, where the
//! program reads it, and nowhere else: in no event, message, log or record of ctxloom-next's data directory, and in no argument list of
//! a process. The runner makes these things from the library's files at the launch; the daemon and the bus never hold them.
//!
//! Two kinds of text are told apart (the owner's decision of 29 December: the context's text stands whole in the event of the start, and
//! only the secrets of SERVER entries stay out). The server's literal values, its header and its secrets file are checked as strictly as
//! ever: in no event, log or record, in no argument list; only the agent's home holds them. The text of a hook's arguments and of a skill is
//! committed text of the context: it may stand in the start's event and in the stores (`.db` files), but it is still in no log and no
//! record outside the stores, and in no argument list of ctxloom's.
//!
//! What it cannot show: a hook's own command, run by the program, holds what its author wrote in it, and the process that runs it is seen
//! with that text while it runs (a hook that is run by `sh -c`, or with its arguments, carries its author's words). That is the author's
//! text and not something that ctxloom-next puts into an argument list; the hook of this test is never run, so none is seen. The value is
//! new for each run, and a process that holds it is named by number, parent and program, never by its line.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of what is on a disk and in the process table: it reads both as they are"
)]

use std::path::Path;

use next_acceptance::world::World;

/// A value that is new for each run (the pid, the time and a count), so that nothing that was left by another run, or that is another test's
/// own, can be mistaken for it. It is never printed.
fn fresh_secret() -> String {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "planted-{:x}-{:x}-{:x}",
        std::process::id(),
        nanos,
        COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    )
}

/// The processes of this machine whose argument list holds `secret`, each as its number, its parent's and its program's name: never the
/// value, and never the rest of the line.
fn holders_of(secret: &str) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let pid = entry.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        if cmdline
            .windows(secret.len())
            .any(|w| w == secret.as_bytes())
        {
            let stat = std::fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
            // `pid (comm) state ppid ...`: the name is between the last parentheses.
            let after = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
            let parent = after.split_whitespace().nth(1).unwrap_or("?").to_owned();
            let comm = std::fs::read_to_string(entry.path().join("comm"))
                .unwrap_or_default()
                .trim()
                .to_owned();
            found.push((pid, parent, comm));
        }
    }
    found
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

/// Every file under `dir` that holds `secret`, but the homes of the agents, where the program's own files are.
fn holding(dir: &Path, secret: &str, found: &mut Vec<String>) {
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
                holding(&path, secret, found);
            }
        } else if std::fs::read(&path)
            .is_ok_and(|bytes| bytes.windows(secret.len()).any(|w| w == secret.as_bytes()))
        {
            found.push(path.display().to_string());
        }
    }
}

#[test]
fn a_planted_secret_is_in_the_agents_home_and_in_no_event_message_log_or_argument_list() {
    let secret = fresh_secret();
    let committed = fresh_secret();
    let mut world = World::new();
    world.d.library.fragment("house", "naming", "NAMING");
    world.d.library.role("scribe", &["house"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    let project = world.d.project.clone();
    let bundle = project.join(".ctxloom/content/bundles/v2/house");
    write(
        &bundle.join("mcp/search.yaml"),
        &format!("command: search\nenv:\n  TOKEN: {secret}\nheaders:\n  Authorization: {secret}\n"),
    );
    // A server whose value is kept in its secrets file: the entry holds the reference, the file the value.
    write(
        &bundle.join("mcp/docs.yaml"),
        "command: docs\nenv:\n  KEY: ${secret:env.KEY}\n",
    );
    write(
        &project.join(".ctxloom/secrets/house/docs.yaml"),
        &format!("env:\n  KEY: {secret}\n"),
    );
    // A server whose secrets file is not there cannot work: it is not given.
    write(
        &bundle.join("mcp/lonely.yaml"),
        "command: lonely\nenv:\n  KEY: ${secret:env.KEY}\n",
    );
    write(
        &bundle.join("hooks/pre_shell/check.yaml"),
        &format!("command: check\nargs: [--key, {committed}]\n"),
    );
    write(
        &bundle.join("skills/review/SKILL.md"),
        &format!("---\nname: review\ndescription: d\n---\nThe key is {committed}\n"),
    );
    // She has said yes to the project, so that the servers and the hook are given.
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
    let home = world.d.data.join("workers/amber-quiet-heron_1/home");
    // It is given: the program's file in the home has the values, for the program to read.
    let mcp: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.join("ctxloom-mcp.json")).expect("the servers' file"),
    )
    .expect("json");
    assert_eq!(mcp["mcpServers"]["search"]["env"]["TOKEN"], secret.as_str());
    assert_eq!(mcp["mcpServers"]["docs"]["env"]["KEY"], secret.as_str());
    assert!(mcp["mcpServers"].get("lonely").is_none(), "{mcp}");
    // Nowhere else.
    let mut leaked = Vec::new();
    holding(&world.d.data, &secret, &mut leaked);
    assert!(leaked.is_empty(), "the secret is in {leaked:?}");
    // The committed text may stand in the stores, nowhere else (no log, no file of a record).
    let mut held = Vec::new();
    holding(&world.d.data, &committed, &mut held);
    held.retain(|f| !(f.ends_with(".db") || f.ends_with(".db-wal") || f.ends_with(".db-shm")));
    assert!(held.is_empty(), "the committed text is in {held:?}");
    // No argument list of any process on this machine has it: a process that does is named, never shown.
    let mut holders = holders_of(&secret);
    holders.extend(holders_of(&committed));
    assert!(
        holders.is_empty(),
        "argument lists hold the secret (pid, parent, program): {holders:?}"
    );
    // Nor the arguments that the program was started with.
    let starts = world.agent("amber-quiet-heron").events_of("start");
    assert!(
        !starts
            .iter()
            .any(|s| s["args"].to_string().contains(&secret)
                || s["args"].to_string().contains(&committed)),
        "the program's arguments hold the secret"
    );
    // What the person was told at the start names the items and none of their values, and says what is not given and why.
    let screen = world
        .workers
        .get("amber-quiet-heron")
        .and_then(|w| w.terminal.as_ref())
        .map(next_acceptance::driver::Terminal::screen)
        .unwrap_or_default();
    assert!(
        !screen.contains(&secret),
        "the person's screen holds the secret"
    );
    assert!(
        screen.contains("lonely") && screen.contains("env.KEY"),
        "{screen}"
    );
}
