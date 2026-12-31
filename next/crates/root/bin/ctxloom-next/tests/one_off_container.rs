//! A one-off request whose role runs in a container, as a real process against a real daemon and a REAL podman, with the stand-in agent
//! in the box. They make real networks and boxes (labelled with ctxloom's owner), so they run only when asked:
//!
//! `NEXT_REAL_CONTAINERS_HOME=/dir just next-test -p ctxloom-next --features test-support --run-ignored only --no-capture one_off_container`
//!
//! `/dir` holds `home` and `data` of a `container build --program claude-code` and `container build --proxy` that were run with that
//! home and that data directory: the images that they made are the test's, and the test's own home is linked to them. What a test makes
//! carries ctxloom's label, and what it leaves is looked for by that label alone.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of real programs: it reads and writes the folders of its own home"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use next_acceptance::world::World;
use serde_json::json;

const AGENT: &str = "one-off";
const LABEL: &str = "io.ctxloom.next.owner";

fn images() -> Option<PathBuf> {
    std::env::var_os("NEXT_REAL_CONTAINERS_HOME").map(PathBuf::from)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// What the runtime of the test's home has that carries ctxloom's label: containers and networks, by name.
fn labelled(home: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for (what, field) in [
        (["ps", "-a"], "{{.Names}}"),
        (["network", "ls"], "{{.Name}}"),
    ] {
        let out = Command::new("podman")
            .args(what)
            .args(["--filter", &format!("label={LABEL}"), "--format", field])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env(
                "XDG_RUNTIME_DIR",
                std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
            )
            .output()
            .expect("podman");
        found.extend(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|l| !l.is_empty())
                .map(str::to_owned),
        );
    }
    found
}

/// The tests share the runtime's storage, and each looks for what it left by the label alone: one at a time, across processes.
fn alone(images: &Path) -> std::fs::File {
    use std::os::fd::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(images.join("tests.lock"))
        .expect("a lock file");
    // SAFETY: the descriptor is open for as long as `file` is.
    assert_eq!(unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) }, 0);
    file
}

/// A request whose role runs in a container, in a project that is a repository with one commit.
fn world(images: &Path) -> World {
    let mut world = World::new();
    world.role("default").container = true;
    let (home, data, project) = (
        world.d.home.clone(),
        world.d.data.clone(),
        world.d.project.clone(),
    );
    // The test's own home has the images that were built, and the data directory has the ids that the build recorded.
    let shared = images.join("home/.local/share/containers");
    std::fs::create_dir_all(home.join(".local/share")).expect("a home");
    std::os::unix::fs::symlink(&shared, home.join(".local/share/containers")).expect("linked");
    let recorded = data.join("container/proxy-images");
    std::fs::create_dir_all(&recorded).expect("recorded");
    for entry in std::fs::read_dir(images.join("data/container/proxy-images")).expect("recorded") {
        let entry = entry.expect("an entry");
        std::fs::copy(entry.path(), recorded.join(entry.file_name())).expect("copied");
    }
    world.d.extra_env.push((
        "XDG_RUNTIME_DIR".to_owned(),
        std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
    ));
    std::fs::create_dir_all(&project).expect("a project");
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Ada Lovelace"],
        vec!["config", "user.email", "ada@example.invalid"],
    ] {
        git(&project, &args);
    }
    std::fs::write(project.join("a.txt"), "a\n").expect("a file");
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    world
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_request_in_a_container_is_answered_and_leaves_no_tree_no_box_no_network_when_nothing_changed()
{
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    world
        .cmd(r#"ctxloom run --one-shot "say hi""#)
        .expect("ran");
    let ran = world.last().expect("ran");
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(ran.stdout, "re: say hi\n", "{}", ran.said());
    assert!(
        ran.stderr.contains("worktree: branch ctxloom/"),
        "{}",
        ran.said()
    );
    let project = world.d.project.clone();
    // Nothing changed in the tree: it went with its branch.
    assert_eq!(git(&project, &["branch", "--list", "ctxloom/*"]), "");
    assert_eq!(git(&project, &["worktree", "list"]).lines().count(), 1);
    assert_eq!(
        labelled(&world.d.home),
        Vec::<String>::new(),
        "{}",
        ran.said()
    );
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_request_that_commits_in_the_box_keeps_its_tree_and_its_branch_and_names_them() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    world.plan(AGENT)["held"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run --one-shot "add b""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    let agent = world.agent(AGENT);
    agent
        .order(&json!({"op":"file","name":"b.txt","text":"b\n"}))
        .expect("written");
    agent
        .order(&json!({"op":"commit","text":"add b"}))
        .expect("committed");
    world.wait_event(AGENT, "committed", 1).expect("committed");
    agent
        .order(&json!({"op":"write","text":"done"}))
        .expect("answered");
    world.wait_event(AGENT, "wrote", 1).expect("wrote");
    agent.order(&json!({"op":"end"})).expect("ended");
    let ran = world.started[0].wait();
    // What a start printed, for whoever compares it with the page.
    println!("STDERR OF THE START:\n{}", ran.stderr);
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(ran.stdout, "done\n");
    assert!(
        ran.stderr.contains("kept: branch ctxloom/"),
        "{}",
        ran.said()
    );
    assert!(ran.stderr.contains("1 commit"), "{}", ran.said());
    let project = world.d.project.clone();
    let branch = git(&project, &["branch", "--list", "ctxloom/*"]);
    assert!(!branch.is_empty());
    let name = branch.trim_start_matches(['*', '+', ' ']).to_owned();
    assert_eq!(
        git(&project, &["log", "-1", "--format=%an <%ae>", &name]),
        "Ada Lovelace <ada@example.invalid>"
    );
    assert_eq!(git(&project, &["show", &format!("{name}:b.txt")]), "b");
    assert_eq!(
        labelled(&world.d.home),
        Vec::<String>::new(),
        "{}",
        ran.said()
    );
}

/// What the next request says and does when an earlier one was killed: it clears what that left, and the request itself ends clean.
fn next_request_clears(world: &mut World) -> String {
    world.plan(AGENT)["held"] = json!(false);
    world.flush_plan(AGENT).expect("planned");
    world
        .cmd(r#"ctxloom run --one-shot "after the kill""#)
        .expect("ran");
    let ran = world.last().expect("ran");
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(
        labelled(&world.d.home),
        Vec::<String>::new(),
        "{}",
        ran.said()
    );
    ran.stderr.clone()
}

/// A request that is held at its agent's first turn, and its command's process.
fn held_request(world: &mut World) -> u32 {
    world.plan(AGENT)["held"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run --one-shot "held""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    world.started[0].pid()
}

fn wait_labelled_gone(home: &Path) -> Vec<String> {
    let began = std::time::Instant::now();
    loop {
        let left = labelled(home);
        if left.is_empty() || began.elapsed() > std::time::Duration::from_secs(60) {
            return left;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn ctrl_c_and_a_closed_command_end_the_box_by_its_name_and_nothing_stays() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    for (name, signal) in [
        ("Ctrl-C", libc::SIGINT),
        ("a closed terminal", libc::SIGHUP),
    ] {
        let mut world = world(&images);
        let pid = held_request(&mut world);
        assert!(
            !labelled(&world.d.home).is_empty(),
            "{name}: the box is there while the request works"
        );
        World::signal(&[pid], signal);
        let ran = world.started[0].wait();
        let left = wait_labelled_gone(&world.d.home);
        assert!(left.is_empty(), "{name}: {left:?}\n{}", ran.said());
        let project = world.d.project.clone();
        // Nothing changed in its tree: it went with its branch.
        assert_eq!(
            git(&project, &["branch", "--list", "ctxloom/*"]),
            "",
            "{name}"
        );
        assert_eq!(
            git(&project, &["worktree", "list"]).lines().count(),
            1,
            "{name}"
        );
    }
}

/// The command is killed (SIGKILL, nothing cleaned up) at `moment` of its start, and the next start clears what it left.
fn killed_at(moment: &str, leaves_boxes: bool) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    world.d.moments.kill(moment).expect("armed");
    world
        .cmd(r#"ctxloom run --one-shot "to be killed""#)
        .expect("ran");
    let killed = world.last().expect("ran");
    assert_eq!(
        killed.signal,
        Some(libc::SIGKILL),
        "{moment}: {}",
        killed.said()
    );
    if leaves_boxes {
        assert!(
            !labelled(&world.d.home).is_empty(),
            "{moment}: a way was left to clear"
        );
    }
    let said = next_request_clears(&mut world);
    let project = world.d.project.clone();
    assert_eq!(
        git(&project, &["branch", "--list", "ctxloom/*"]),
        "",
        "{moment}: {said}"
    );
    assert_eq!(
        git(&project, &["worktree", "list"]).lines().count(),
        1,
        "{moment}"
    );
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_command_killed_once_it_has_its_claim_leaves_nothing_that_the_next_start_cannot_clear() {
    killed_at("box-claimed", false);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_command_killed_once_its_tree_is_made_has_it_and_its_home_cleared_by_the_next_start() {
    killed_at("box-tree-made", false);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_command_killed_once_its_way_is_made_has_the_proxy_and_the_networks_cleared_by_the_next_start()
{
    killed_at("box-way-made", true);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_command_killed_outright_while_its_agent_works_leaves_its_box_which_the_next_start_ends_and_what_was_committed_stays(
) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let pid = held_request(&mut world);
    let agent = world.agent(AGENT);
    agent
        .order(&json!({"op":"file","name":"b.txt","text":"b\n"}))
        .expect("written");
    agent
        .order(&json!({"op":"commit","text":"add b"}))
        .expect("committed");
    world.wait_event(AGENT, "committed", 1).expect("committed");
    World::signal(&[pid], libc::SIGKILL);
    let killed = world.started[0].wait();
    assert_eq!(killed.signal, Some(libc::SIGKILL), "{}", killed.said());
    assert!(
        !labelled(&world.d.home).is_empty(),
        "a killed command leaves its box and its way"
    );
    let said = next_request_clears(&mut world);
    assert!(
        said.contains("kept: branch ctxloom/") && said.contains("1 commit"),
        "{said}"
    );
    let project = world.d.project.clone();
    let branch = git(&project, &["branch", "--list", "ctxloom/*"]);
    let name = branch.trim_start_matches(['*', '+', ' ']).to_owned();
    assert_eq!(git(&project, &["show", &format!("{name}:b.txt")]), "b");
}

/// The one request that goes to the real Claude Code (the cheapest model), with the token of the person's plan by name, a home of the
/// test's own, and nothing printed of the environment. It is run by hand, and says what each run showed: `NEXT_REAL_CLAUDE=1` too.
#[test]
#[ignore = "needs podman, the images, and a real login: NEXT_REAL_CONTAINERS_HOME and NEXT_REAL_CLAUDE"]
fn a_request_in_a_container_is_answered_by_the_real_claude_code_and_the_request_does_not_hang() {
    let Some(images) = images() else { return };
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let _alone = alone(&images);
    let mut world = world(&images);
    world.role("default").model = "claude-haiku-5-5".to_owned();
    world.d.pass_login = true;
    world
        .d
        .extra_env
        .push(("CTXLOOM_NEXT_TEST_REAL_AGENT".to_owned(), "1".to_owned()));
    world
        .cmd(r#"ctxloom run --one-shot "Reply with the single word PONG and nothing else.""#)
        .expect("ran");
    let ran = world.last().expect("ran");
    // The answer and how it ended are said; the environment never is.
    println!("exit: {:?}\nstdout: {}", ran.code, ran.stdout.trim());
    for line in ran.stderr.lines().filter(|l| !l.contains("TOKEN")) {
        println!("stderr: {line}");
    }
    assert_eq!(ran.code, Some(0));
    assert!(ran.stdout.to_uppercase().contains("PONG"), "{}", ran.stdout);
    assert_eq!(labelled(&world.d.home), Vec::<String>::new());
}
