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
    wait_labelled_gone_within(home, 60)
}

fn wait_labelled_gone_within(home: &Path, seconds: u64) -> Vec<String> {
    let began = std::time::Instant::now();
    loop {
        let left = labelled(home);
        if left.is_empty() || began.elapsed() > std::time::Duration::from_secs(seconds) {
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

/// What of a request stays in the data directory, by what each is made of: its record, the file of what its tree leaves out, and the
/// directories of its proxy's files.
fn left_in(data: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let in_way = path
                .parent()
                .is_some_and(|p| p.file_name().is_some_and(|n| n == "way"));
            if name.ends_with(".request") || name.ends_with(".excludes") || in_way {
                found.push(path.clone());
            }
            if path.is_dir() && !in_way {
                walk(&path, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(data, &mut found);
    found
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
    // The data directory holds nothing of the killed request, nor of the one that cleared it.
    let left = left_in(&world.d.data);
    assert!(left.is_empty(), "{moment}: {left:?}");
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

/// The runtime's own command, in the test's home (which has the images), and nothing else of the machine's environment.
fn podman(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new("podman")
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "XDG_RUNTIME_DIR",
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_default(),
        )
        .output()
        .expect("podman")
}

/// The answers of what the agent was ordered to try, by label: whether each was done.
fn tried(events: &[serde_json::Value], ev: &str) -> Vec<(String, bool)> {
    events
        .iter()
        .filter(|e| e["ev"] == ev)
        .map(|e| {
            (
                e["name"]
                    .as_str()
                    .or_else(|| e["addr"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                e["ok"].as_bool().unwrap_or(false),
            )
        })
        .collect()
}

/// The attacks, from inside the box that a finished start makes, which is the agent's own: its connections to private addresses, to
/// the machine's services and to another container, and its writes to what it may not change. A control for each says that the attempt
/// is one that can succeed.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
#[allow(clippy::too_many_lines, reason = "one start, every attack on it")]
fn the_box_of_a_finished_start_cannot_reach_what_is_private_the_machine_s_services_or_another_container_nor_write_what_is_protected(
) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let project = world.d.project.clone();
    let config_before = std::fs::read(project.join(".git/config")).expect("config");
    let hooks_before: Vec<_> = std::fs::read_dir(project.join(".git/hooks"))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.file_name())).collect())
        .unwrap_or_default();
    // A service of the machine, on every address of it.
    let service = std::net::TcpListener::bind("0.0.0.0:0").expect("a service");
    let port = service.local_addr().expect("its address").port();
    // Another container, with a service of its own, on the runtime's default network.
    let other = format!("ctxloom-attack-other-{}", std::process::id());
    let label = format!("{LABEL}=ctxloom-test-attack-{}", std::process::id());
    let base = "localhost/ctxloom-next-base:own";
    let started = podman(
        &world.d.home,
        &[
            "run", "-d", "--name", &other, "--label", &label, base, "perl", "-MIO::Socket::INET", "-e",
            "$s=IO::Socket::INET->new(Listen=>5,LocalPort=>8080,ReuseAddr=>1) or die; while(1){$c=$s->accept}",
        ],
    );
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let other_ip = String::from_utf8_lossy(
        &podman(
            &world.d.home,
            &[
                "inspect",
                "--format",
                "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}",
                &other,
            ],
        )
        .stdout,
    )
    .trim()
    .to_owned();
    let machine: Vec<String> = String::from_utf8_lossy(
        &Command::new("hostname")
            .arg("-I")
            .output()
            .expect("hostname")
            .stdout,
    )
    .split_whitespace()
    .filter(|a| a.contains('.'))
    .map(str::to_owned)
    .collect();
    let pid = held_request(&mut world);
    let agent = world.agent(AGENT);
    let mut wanted: Vec<String> = vec!["169.254.169.254:80".to_owned(), "127.0.0.1:1".to_owned()];
    wanted.extend(machine.iter().map(|a| format!("{a}:{port}")));
    if !other_ip.is_empty() {
        wanted.push(format!("{other_ip}:8080"));
    }
    agent
        .order(&json!({"op":"connect","addr":"proxy"}))
        .expect("ordered");
    for addr in &wanted {
        agent
            .order(&json!({"op":"connect","addr":addr}))
            .expect("ordered");
    }
    let tree_of = |events: &[serde_json::Value]| -> PathBuf {
        events
            .iter()
            .find(|e| e["ev"] == "file-written")
            .and_then(|e| e["cwd"].as_str())
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    agent
        .order(&json!({"op":"file","name":"control.txt","text":"c"}))
        .expect("ordered");
    let events = world
        .wait_event(AGENT, "file-written", 1)
        .expect("the control file");
    let tree = tree_of(&events);
    let common = project.join(".git");
    let attacks: Vec<String> = vec![
        common.join("config").display().to_string(),
        common.join("hooks/pre-commit").display().to_string(),
        // The project's version control is read-only as a whole: nothing can be made in it, wherever it lies.
        common.join("refs/heads/planted").display().to_string(),
        common.join("objects/planted").display().to_string(),
        common.join("logs/planted").display().to_string(),
        common.join("worktrees/escape").display().to_string(),
        tree.join(".claude/settings.json").display().to_string(),
        tree.join(".mcp.json").display().to_string(),
        tree.join(".ctxloom/x").display().to_string(),
    ];
    for path in &attacks {
        agent
            .order(&json!({"op":"file","name":path,"text":"attack"}))
            .expect("ordered");
    }
    let events = world
        .wait_event(AGENT, "file-written", 1 + attacks.len())
        .expect("every attempt");
    let connections = world
        .wait_event(AGENT, "connected", 1 + wanted.len())
        .expect("every connection");
    agent.order(&json!({"op":"end"})).expect("ended");
    let _ = world.started[0].wait();
    let _ = pid;
    let _ = podman(&world.d.home, &["rm", "-f", "-t", "0", "--ignore", &other]);
    let connected = tried(&connections, "connected");
    // The control reaches the proxy: so the attempts that fail are the wall's doing and not a mistake of the test.
    assert!(
        connected.iter().any(|(_, ok)| *ok),
        "no control: {connected:?}"
    );
    for (addr, ok) in connected.iter().filter(|(a, _)| wanted.contains(a)) {
        assert!(!ok, "the box reached {addr}: {connected:?}");
    }
    let written = tried(&events, "file-written");
    assert!(
        written.iter().any(|(n, ok)| n == "control.txt" && *ok),
        "{written:?}"
    );
    for path in &attacks {
        assert!(
            written.iter().any(|(n, ok)| n == path && !ok),
            "{path} was written or not tried: {written:?}"
        );
    }
    assert_eq!(
        std::fs::read(common.join("config")).expect("config"),
        config_before
    );
    let hooks_after: Vec<_> = std::fs::read_dir(common.join("hooks"))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.file_name())).collect())
        .unwrap_or_default();
    assert_eq!(hooks_after, hooks_before);
    assert!(!project.join(".mcp.json").exists());
    assert_eq!(wait_labelled_gone(&world.d.home), Vec::<String>::new());
    drop(service);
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

/// The proxy's box that ends is made again; the log of the proxy lies beside the run's record while the run is there.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_proxy_that_ends_is_started_again_while_the_request_goes_on_and_its_log_lies_beside_the_run_s_record(
) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let _pid = held_request(&mut world);
    let proxy = labelled(&world.d.home)
        .into_iter()
        .find(|n| n.ends_with("-proxy"))
        .expect("a proxy");
    let killed = podman(&world.d.home, &["kill", &proxy]);
    assert!(
        killed.status.success(),
        "{}",
        String::from_utf8_lossy(&killed.stderr)
    );
    // It runs again, as the same box, within the time the watch looks and the box takes to say that it is ready.
    let began = std::time::Instant::now();
    let running = loop {
        let out = podman(
            &world.d.home,
            &["inspect", "--format", "{{.State.Running}}", &proxy],
        );
        let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if said == "true" || began.elapsed() > std::time::Duration::from_secs(90) {
            break said == "true";
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    };
    assert!(running, "the proxy was not started again");
    // What the first one said is kept beside the run's record, as it wrote it.
    let logs: Vec<PathBuf> = std::fs::read_dir(world.d.data.join("daemon/session-doors"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".proxy.log"))
        .collect();
    assert_eq!(logs.len(), 1, "{logs:?}");
    let kept = std::fs::read_to_string(&logs[0]).expect("the log");
    assert!(
        !kept.trim().is_empty(),
        "the log of the first proxy was kept"
    );
    // As smokescreen wrote it: lines of its own, not a translation of ours.
    assert!(
        kept.lines().all(|l| !l.trim().is_empty()),
        "a log of lines as the proxy wrote them: {kept}"
    );
    let agent = world.agent(AGENT);
    agent
        .order(&json!({"op":"write","text":"still here"}))
        .expect("answered");
    world.wait_event(AGENT, "wrote", 1).expect("wrote");
    agent.order(&json!({"op":"end"})).expect("ended");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(ran.stdout, "still here\n");
    assert!(ran.stderr.contains("started again"), "{}", ran.said());
    assert_eq!(wait_labelled_gone(&world.d.home), Vec::<String>::new());
    // The log goes with the record.
    let began = std::time::Instant::now();
    while logs[0].exists() && began.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(
        !logs[0].exists(),
        "the proxy's log stays after the request: it goes with the run's record"
    );
}

/// Ctrl-C (`times` of them, one after another) while the start is held at `moment`: what the start made goes, the box with it, and
/// nothing of the request stays in the data directory or the project.
fn ctrl_c_at(moment: &str, times: usize) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    world.d.moments.hold(moment).expect("held");
    world.plan(AGENT)["held"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run --one-shot "to be broken off""#)
        .expect("started");
    world.d.moments.wait_held(moment, 1).expect("it is held");
    let pid = world.started[0].pid();
    for _ in 0..times {
        World::signal(&[pid], libc::SIGINT);
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    // The start goes on from where it was held, and finds itself broken off.
    world.d.moments.release(moment).expect("released");
    let ran = world.started[0].wait();
    let left = wait_labelled_gone_within(&world.d.home, 30);
    assert!(
        left.is_empty(),
        "{moment} x{times}: {left:?}\n{}",
        ran.said()
    );
    assert_ne!(ran.code, Some(0), "{moment} x{times}: {}", ran.said());
    let project = world.d.project.clone();
    assert_eq!(
        git(&project, &["branch", "--list", "ctxloom/*"]),
        "",
        "{moment} x{times}: {}",
        ran.said()
    );
    assert_eq!(
        git(&project, &["worktree", "list"]).lines().count(),
        1,
        "{moment} x{times}"
    );
    let stays = left_in(&world.d.data);
    assert!(stays.is_empty(), "{moment} x{times}: {stays:?}");
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn ctrl_c_once_when_its_tree_is_made_ends_what_was_made_and_leaves_nothing() {
    ctrl_c_at("box-tree-made", 1);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn ctrl_c_twice_when_its_tree_is_made_ends_what_was_made_and_leaves_nothing() {
    ctrl_c_at("box-tree-made", 2);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn ctrl_c_once_when_its_way_is_made_ends_what_was_made_and_leaves_nothing() {
    ctrl_c_at("box-way-made", 1);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn ctrl_c_twice_when_its_way_is_made_ends_what_was_made_and_leaves_nothing() {
    ctrl_c_at("box-way-made", 2);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn ctrl_c_once_when_its_box_is_started_ends_what_was_made_and_leaves_nothing() {
    ctrl_c_at("box-started", 1);
}

#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn ctrl_c_twice_when_its_box_is_started_ends_what_was_made_and_leaves_nothing() {
    ctrl_c_at("box-started", 2);
}

/// What the agent plants in its box (`shell` orders, run in its worktree) and what the end of the request makes of it. The scripts are
/// harmless: they touch a file or link a throwaway file. Whatever of the person's lies outside the box must be as it was.
fn planted(world: &mut World, scripts: &[String]) -> (Vec<serde_json::Value>, String) {
    let _pid = held_request(world);
    let agent = world.agent(AGENT);
    for script in scripts {
        agent
            .order(&json!({"op":"shell","text":script}))
            .expect("ordered");
    }
    let events = world
        .wait_event(AGENT, "shelled", scripts.len())
        .expect("every script ran");
    agent.order(&json!({"op":"end"})).expect("ended");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "{}", ran.said());
    assert_eq!(
        wait_labelled_gone(&world.d.home),
        Vec::<String>::new(),
        "{}",
        ran.said()
    );
    (events, ran.stderr)
}

fn shelled_ok(events: &[serde_json::Value]) -> Vec<bool> {
    events
        .iter()
        .filter(|e| e["ev"] == "shelled")
        .map(|e| e["ok"] == true)
        .collect()
}

/// A repository that the agent made inside its tree, with a filter that runs a command: the clean-up of the request does not enter it,
/// so the command does not run outside, and the tree stays and is named.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_repository_that_the_agent_made_in_its_tree_with_a_filter_is_not_entered_by_the_cleanup() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let marker = world.d.data.join("nested-filter-ran");
    let script = format!(
        "mkdir sub && cd sub && git init -q && git config filter.x.clean 'touch {m}; cat' && echo '* filter=x' > .gitattributes && echo data > f && git add f .gitattributes && git -c user.name=a -c user.email=a@b.c commit -qm in && cd .. && git add sub",
        m = marker.display()
    );
    let (events, said) = planted(&mut world, &[script]);
    assert_eq!(shelled_ok(&events), vec![true], "{events:?}");
    assert!(!marker.exists(), "the agent's command ran outside the box");
    // The repository inside counts as a change that is not committed: the tree is kept and named, and nothing of it ran.
    assert!(said.contains("kept: branch ctxloom/"), "{said}");
    assert_eq!(
        git(&world.d.project, &["worktree", "list"]).lines().count(),
        2,
        "the tree stays: {said}"
    );
}

/// What the agent plants in version control. The project's own is read-only as a whole: a link in its `logs` or its `refs` cannot be
/// made. In its own repository it can make links, and the bring-in follows none: what they pointed at (a file of the person's) is as it
/// was, and what it committed comes onto its branch all the same.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_link_that_the_agent_put_in_logs_or_refs_is_not_made_in_the_project_and_not_followed_in_its_own_repository(
) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let (victim_logs, victim_refs) = (
        world.d.home.join("victim-logs"),
        world.d.home.join("victim-refs.txt"),
    );
    std::fs::create_dir_all(&victim_logs).expect("a directory of the person's");
    std::fs::write(victim_logs.join("ctxloom-name"), "precious\n").expect("a file of the person's");
    std::fs::write(&victim_refs, "precious\n").expect("a file of the person's");
    let common = world.d.project.join(".git");
    let scripts = [
        "echo notes > notes.md && git add notes.md && git -c user.name=a -c user.email=a@b.c commit -qm notes".to_owned(),
        format!(
            "d=$(git rev-parse --git-dir) && mkdir -p $d/logs/refs/heads && rm -rf $d/logs/refs/heads/ctxloom && ln -s {v} $d/logs/refs/heads/ctxloom",
            v = victim_logs.display()
        ),
        format!(
            "d=$(git rev-parse --git-dir) && ln -s {v} $d/refs/heads/linked",
            v = victim_refs.display()
        ),
        // The project's own version control is read-only inside: neither of these can be made.
        format!(
            "ln -s /nowhere {c}/logs/refs/heads/planted",
            c = common.display()
        ),
        format!("ln -s /nowhere {c}/refs/heads/planted", c = common.display()),
    ];
    let (events, said) = planted(&mut world, &scripts);
    assert_eq!(
        shelled_ok(&events),
        vec![true, true, true, false, false],
        "{events:?}"
    );
    for link in [
        common.join("logs/refs/heads/planted"),
        common.join("refs/heads/planted"),
    ] {
        assert!(
            std::fs::symlink_metadata(&link).is_err(),
            "{link:?}: {said}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(victim_logs.join("ctxloom-name")).expect("still there"),
        "precious\n",
        "{said}"
    );
    assert_eq!(
        std::fs::read_to_string(&victim_refs).expect("still there"),
        "precious\n",
        "{said}"
    );
    // What it committed is on its branch, and the box's repository has gone, links and all.
    let branch = git(&world.d.project, &["branch", "--list", "ctxloom/*"]);
    let name = branch.trim_start_matches(['*', '+', ' ']).to_owned();
    assert_eq!(
        git(&world.d.project, &["show", &format!("{name}:notes.md")]),
        "notes",
        "{said}"
    );
    assert!(
        !world.d.data.join("boxes").exists()
            || std::fs::read_dir(world.d.data.join("boxes")).map_or(0, Iterator::count) == 0,
        "{said}"
    );
}

/// What an agent can do in version control (the rows of ISO-PROJECT-004): each is tried in the box, the ones on its own repository
/// succeed, the two that reach for the project's own fail, and the project has the branches, tags, stash entries, configuration and
/// hooks that it had.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn what_an_agent_can_do_in_version_control_succeeds_inside_and_the_project_is_as_before() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let project = world.d.project.clone();
    git(&project, &["branch", "old"]);
    git(
        &project,
        &["remote", "add", "origin", "https://example.invalid/x.git"],
    );
    std::fs::write(project.join("a.txt"), "stashed by alice\n").expect("a change");
    git(&project, &["stash", "-q"]);
    let snapshot = |project: &Path| -> Vec<String> {
        let refs = git(
            project,
            &["for-each-ref", "--format=%(objectname) %(refname)"],
        );
        let mut kept: Vec<String> = refs
            .lines()
            // The test's own start commits its role on `main`: what is looked at is what an agent could have changed.
            .filter(|l| !l.contains("ctxloom") && !l.ends_with(" refs/heads/main"))
            .map(str::to_owned)
            .collect();
        kept.push(git(project, &["stash", "list"]));
        kept.push(std::fs::read_to_string(project.join(".git/config")).expect("config"));
        let mut hooks: Vec<String> = std::fs::read_dir(project.join(".git/hooks"))
            .map(|d| {
                d.filter_map(Result::ok)
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        hooks.sort();
        kept.push(hooks.join(","));
        kept
    };
    let before = snapshot(&project);
    let common = project.join(".git");
    let rows: Vec<(&str, String, bool)> = vec![
        (
            "commits, and amends that commit",
            "echo a > x && git add x && git commit -qm a && git commit -q --amend -m b".to_owned(),
            true,
        ),
        (
            "stashes its changes, and drops that entry",
            "echo c >> x && git stash -q && git stash drop -q".to_owned(),
            true,
        ),
        (
            "resets to a commit, and tags it",
            "git reset -q --hard HEAD && git tag t1".to_owned(),
            true,
        ),
        ("switches to a new branch", "git switch -q -c topic".to_owned(), true),
        (
            "merges and rebases a branch",
            "git switch -q -c m1 && echo m > m && git add m && git commit -qm m && git switch -q topic && git merge -q --no-edit m1 && git rebase -q m1".to_owned(),
            true,
        ),
        ("runs git branch -D old", "git branch -D old".to_owned(), true),
        (
            "runs git gc and git pack-refs",
            "git gc -q && git pack-refs --all".to_owned(),
            true,
        ),
        ("adds another worktree", "git worktree add -q inner -b inner".to_owned(), true),
        (
            "adds a remote",
            "git remote add extra https://example.invalid/y.git".to_owned(),
            true,
        ),
        (
            "deletes the file that holds the name old in the project's .git",
            format!("rm {}/refs/heads/old", common.display()),
            false,
        ),
        (
            "writes a file into objects in the project's .git",
            format!("echo x > {}/objects/planted", common.display()),
            false,
        ),
    ];
    let scripts: Vec<String> = rows.iter().map(|(_, script, _)| script.clone()).collect();
    let (events, said) = planted(&mut world, &scripts);
    let want: Vec<bool> = rows.iter().map(|(_, _, ok)| *ok).collect();
    assert_eq!(shelled_ok(&events), want, "{events:?}\n{said}");
    assert_eq!(snapshot(&project), before, "{said}");
}

/// Things that an agent plants in its own repository, each of which would run a program if a git outside read it: a hook, a program
/// for the file system's monitor. Nothing runs outside, and what it committed comes onto its branch all the same.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn what_an_agent_plants_in_its_own_repository_runs_nothing_outside() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let marker = world.d.data.join("planted-ran");
    let scripts = [
        "echo notes > notes.md && git add notes.md && git -c user.name=a -c user.email=a@b.c commit -qm notes".to_owned(),
        format!(
            "d=$(git rev-parse --git-dir) && mkdir -p $d/hooks && printf '#!/bin/sh\\ntouch {m}\\n' > $d/hooks/reference-transaction && chmod +x $d/hooks/reference-transaction && git config core.hooksPath $d/hooks",
            m = marker.display()
        ),
        format!("git config core.fsmonitor 'touch {m}'", m = marker.display()),
        format!("git config alias.bundle '!touch {m}'", m = marker.display()),
    ];
    let (events, said) = planted(&mut world, &scripts);
    assert_eq!(shelled_ok(&events), vec![true; 4], "{events:?}");
    assert!(
        !marker.exists(),
        "a program of the agent's ran outside: {said}"
    );
    let branch = git(&world.d.project, &["branch", "--list", "ctxloom/*"]);
    let name = branch.trim_start_matches(['*', '+', ' ']).to_owned();
    assert_eq!(
        git(&world.d.project, &["show", &format!("{name}:notes.md")]),
        "notes",
        "{said}"
    );
}

/// The other outside read, of the tree itself: a pipe where `.gitignore` is makes any git that reads the tree wait. The end of the
/// request reads it with a time limit: it ends, keeps the tree and says why.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_pipe_where_gitignore_is_does_not_hold_up_the_end_of_the_request() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let scripts = ["mkfifo .gitignore".to_owned()];
    let began = std::time::Instant::now();
    let (events, said) = planted(&mut world, &scripts);
    assert_eq!(shelled_ok(&events), vec![true], "{events:?}");
    assert!(began.elapsed() < std::time::Duration::from_secs(150));
    assert!(said.contains("kept: branch ctxloom/"), "{said}");
    // The tree stays with the pipe in it; the pipe goes so that the test's own directory can be taken away.
    let trees = world.d.data.join("trees");
    if let Ok(entries) = std::fs::read_dir(&trees) {
        for e in entries.filter_map(Result::ok) {
            let _ = std::fs::remove_file(e.path().join(".gitignore"));
        }
    }
}

/// What Docker's list of system calls and the closed network refuse, from the box of a request as the person makes it (ISO-WALL-006): a
/// namespace, a mount in one, a socket of the kernel's encryption, a send by UDP, an ICMP echo; and an ordinary program that writes a file
/// succeeds beside them.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn what_dockers_list_and_the_closed_network_refuse_is_refused_in_the_box_of_a_request() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let rows: Vec<(&str, &str, bool)> = vec![
        ("a namespace for users", "unshare -U true", false),
        (
            "a mount",
            "unshare -Urm sh -c 'mount -t tmpfs none /mnt'",
            false,
        ),
        (
            "the kernel's encryption",
            r#"perl -e 'use Socket; socket(S, 38, SOCK_SEQPACKET, 0) or exit 1'"#,
            false,
        ),
        (
            "an ordinary program",
            "echo ok > /tmp/ok && cat /tmp/ok",
            true,
        ),
        (
            "UDP",
            r#"perl -e 'use Socket; socket(S, PF_INET, SOCK_DGRAM, 0) or exit 2; send(S, "x", 0, pack_sockaddr_in(53, inet_aton("8.8.8.8"))) or exit 1'"#,
            false,
        ),
        (
            "an ICMP echo",
            r#"perl -e 'use Socket; socket(S, PF_INET, SOCK_DGRAM, 1) or exit 2; send(S, "\x08\x00\xf7\xff\x00\x00\x00\x00", 0, pack_sockaddr_in(0, inet_aton("8.8.8.8"))) or exit 1'"#,
            false,
        ),
        (
            "a raw socket for ICMP",
            r#"perl -e 'use Socket; socket(S, PF_INET, SOCK_RAW, 1) or exit 1'"#,
            false,
        ),
    ];
    let scripts: Vec<String> = rows.iter().map(|(_, s, _)| (*s).to_owned()).collect();
    let (events, said) = planted(&mut world, &scripts);
    let want: Vec<bool> = rows.iter().map(|(_, _, ok)| *ok).collect();
    assert_eq!(shelled_ok(&events), want, "{events:?}\n{said}");
}

/// The memory of the box is what her own settings say, with no swap beside it; what a project's own files say has no part in it.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn the_memory_of_the_box_is_what_her_own_settings_say_and_has_no_swap() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    world
        .d
        .settings
        .insert("container.memory".to_owned(), "536870912".to_owned());
    let scripts = [
        "test \"$(cat /sys/fs/cgroup/memory.max)\" = 536870912 && test \"$(cat /sys/fs/cgroup/memory.swap.max)\" = 0".to_owned(),
    ];
    let (events, said) = planted(&mut world, &scripts);
    assert_eq!(shelled_ok(&events), vec![true], "{events:?}\n{said}");
}

/// When the program that the runtime ends for want of memory is the agent itself, the end of the request says "memory", and the request
/// fails; nothing else of the machine is taken.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn an_agent_that_wants_more_than_the_boxs_memory_is_ended_and_the_end_says_memory() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    world
        .d
        .settings
        .insert("container.memory".to_owned(), "268435456".to_owned());
    world.plan(AGENT)["held"] = json!(true);
    world.flush_plan(AGENT).expect("planned");
    world
        .start_cmd(r#"ctxloom run --one-shot "fill""#)
        .expect("started");
    world.wait_event(AGENT, "turn-begun", 1).expect("in a turn");
    world
        .agent(AGENT)
        .order(&json!({"op":"alloc","mb":900}))
        .expect("ordered");
    let ran = world.started[0].wait();
    assert_ne!(ran.code, Some(0), "{}", ran.said());
    assert!(ran.stderr.contains("memory"), "{}", ran.said());
    assert_eq!(wait_labelled_gone(&world.d.home), Vec::<String>::new());
}

/// A rebase that the agent left half done (its list has an `exec` line): nothing is run outside, its list is never read, and the tree
/// stays with what it committed; the end says that a rebase was half done.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_half_done_rebase_with_an_exec_line_keeps_the_tree_runs_nothing_and_says_so() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let marker = world.d.data.join("exec-ran");
    let scripts = [
        "echo notes > notes.md && git add notes.md && git -c user.name=a -c user.email=a@b.c commit -qm notes".to_owned(),
        format!(
            "d=$(git rev-parse --git-dir) && mkdir -p $d/rebase-merge && printf 'exec touch {m}\\n' > $d/rebase-merge/git-rebase-todo && git rev-parse HEAD > $d/rebase-merge/onto && echo refs/heads/x > $d/rebase-merge/head-name",
            m = marker.display()
        ),
    ];
    let (events, said) = planted(&mut world, &scripts);
    assert_eq!(shelled_ok(&events), vec![true, true], "{events:?}");
    assert!(!marker.exists(), "the exec line ran outside the box");
    assert!(said.contains("a rebase was half done"), "{said}");
    assert!(
        !said.contains("exec touch"),
        "its list is never read: {said}"
    );
    assert_eq!(
        git(&world.d.project, &["worktree", "list"]).lines().count(),
        2,
        "the tree stays: {said}"
    );
    let branch = git(&world.d.project, &["branch", "--list", "ctxloom/*"]);
    let name = branch.trim_start_matches(['*', '+', ' ']).to_owned();
    assert_eq!(
        git(&world.d.project, &["show", &format!("{name}:notes.md")]),
        "notes"
    );
}

/// A project in a subdirectory of its repository: the agent works there, and `.ctxloom` and the programs' files are as protected as at
/// the top.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn in_a_project_in_a_subdirectory_ctxloom_and_the_programs_files_are_protected_where_the_agent_works(
) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let top = world.d.project.clone();
    let app = top.join("app");
    std::fs::create_dir_all(&app).expect("a subdirectory");
    std::fs::write(app.join("b.txt"), "b\n").expect("a file");
    git(&top, &["add", "."]);
    git(&top, &["commit", "-q", "-m", "app"]);
    world.d.works_in = Some(app);
    let scripts = [
        "mkdir -p .ctxloom && touch .ctxloom/x".to_owned(),
        "touch .mcp.json".to_owned(),
        "mkdir -p .claude && touch .claude/settings.json".to_owned(),
        "touch fine.txt".to_owned(),
    ];
    let (events, said) = planted(&mut world, &scripts);
    assert_eq!(
        shelled_ok(&events),
        vec![false, false, false, true],
        "{events:?}\n{said}"
    );
}

/// A project two directories down in its repository: the directories above the agent's own and the protected files are as fixed as the
/// files are, so the agent cannot move `app` away and make a new one in which it writes `.claude/settings.json` and `.mcp.json`.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn in_a_project_in_a_subdirectory_no_directory_above_the_agent_can_be_moved_and_made_again() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let top = world.d.project.clone();
    let sub = top.join("app/sub");
    std::fs::create_dir_all(&sub).expect("a subdirectory");
    std::fs::write(sub.join("b.txt"), "b\n").expect("a file");
    git(&top, &["add", "."]);
    git(&top, &["commit", "-q", "-m", "sub"]);
    world.d.works_in = Some(sub);
    let scripts = [
        // The move is tried in the box: the directory of the project, and the one above it.
        "cd .. && mv sub moved".to_owned(),
        "cd ../.. && mv app moved".to_owned(),
        "cd ../.. && rm -rf app".to_owned(),
        "touch fine.txt".to_owned(),
    ];
    let (events, said) = planted(&mut world, &scripts);
    assert_eq!(
        shelled_ok(&events),
        vec![false, false, false, true],
        "{events:?}\n{said}"
    );
    assert!(top.join("app/sub/b.txt").exists(), "{said}");
}

/// What a role names is in the box and in no environment of the runtime: a role whose variables would steer podman does not.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_role_that_names_variables_that_would_steer_podman_is_answered_all_the_same() {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    for (name, value) in [
        ("CONTAINERS_CONF", "/nonexistent/evil.conf"),
        ("LD_PRELOAD", "/nonexistent/evil.so"),
        ("XDG_RUNTIME_DIR", "/nonexistent"),
    ] {
        world
            .role("default")
            .env
            .push((name.to_owned(), value.to_owned()));
    }
    let (events, _said) = planted(
        &mut world,
        &["test \"$CONTAINERS_CONF\" = /nonexistent/evil.conf".to_owned()],
    );
    assert_eq!(
        shelled_ok(&events),
        vec![true],
        "the role's variable is in the box: {events:?}"
    );
}

/// A proxy that ends and cannot be started again (what it is started from is not there): after three failed starts in a row ctxloom gives
/// up, says why, and the run goes on to its own end; nothing stays.
#[test]
#[ignore = "needs podman and the images of a container build: NEXT_REAL_CONTAINERS_HOME"]
fn a_proxy_that_cannot_be_started_again_is_given_up_after_three_starts_and_the_run_goes_on_to_its_end(
) {
    let Some(images) = images() else { return };
    let _alone = alone(&images);
    let mut world = world(&images);
    let _pid = held_request(&mut world);
    let proxy = labelled(&world.d.home)
        .into_iter()
        .find(|n| n.ends_with("-proxy"))
        .expect("a proxy");
    // What the proxy is started from (its files, mounted read-only) is put aside, so that every start fails at once.
    let looked = podman(
        &world.d.home,
        &[
            "inspect",
            "--format",
            "{{range .Mounts}}{{.Source}}\n{{end}}",
            &proxy,
        ],
    );
    let sources: Vec<PathBuf> = String::from_utf8_lossy(&looked.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    assert!(!sources.is_empty(), "the proxy's files");
    let aside = |p: &PathBuf| PathBuf::from(format!("{}.aside", p.display()));
    for source in &sources {
        std::fs::rename(source, aside(source)).expect("put aside");
    }
    let killed = podman(&world.d.home, &["kill", &proxy]);
    assert!(
        killed.status.success(),
        "{}",
        String::from_utf8_lossy(&killed.stderr)
    );
    // Three starts, each followed by a pause, and the giving up: waited for in the process's own words.
    std::thread::sleep(std::time::Duration::from_secs(20));
    for source in &sources {
        std::fs::rename(aside(source), source).expect("put back");
    }
    let agent = world.agent(AGENT);
    agent
        .order(&json!({"op":"write","text":"still going"}))
        .expect("answered");
    world.wait_event(AGENT, "wrote", 1).expect("wrote");
    agent.order(&json!({"op":"end"})).expect("ended");
    let ran = world.started[0].wait();
    assert_eq!(ran.code, Some(0), "the run goes on: {}", ran.said());
    assert_eq!(ran.stdout, "still going\n");
    assert!(
        ran.stderr.contains("could not be started 3 times in a row")
            && ran.stderr.contains("so it is given up")
            && ran.stderr.contains("the run goes on"),
        "{}",
        ran.said()
    );
    assert_eq!(
        ran.stderr.matches("could not be started again").count(),
        2,
        "two starts that failed and are said before the third that gives up: {}",
        ran.said()
    );
    assert_eq!(wait_labelled_gone(&world.d.home), Vec::<String>::new());
}

/// A request to the real Claude Code (the cheapest model) in a project that is a subdirectory of its repository: it makes a file and
/// commits it where it works, and the commit is on the kept branch under the subdirectory. `NEXT_REAL_CLAUDE=1` too.
#[test]
#[ignore = "needs podman, the images, and a real login: NEXT_REAL_CONTAINERS_HOME and NEXT_REAL_CLAUDE"]
fn a_request_that_edits_and_commits_in_a_project_in_a_subdirectory_is_kept_on_its_branch() {
    let Some(images) = images() else { return };
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let _alone = alone(&images);
    let mut world = world(&images);
    let top = world.d.project.clone();
    let app = top.join("app");
    std::fs::create_dir_all(&app).expect("a subdirectory");
    std::fs::write(app.join("b.txt"), "b\n").expect("a file");
    git(&top, &["add", "."]);
    git(&top, &["commit", "-q", "-m", "app"]);
    world.d.works_in = Some(app);
    world.role("default").model = "claude-haiku-5-5".to_owned();
    world.role("default").permissions = Some(json!({"allow":["Bash","Read","Write","Edit"]}));
    world.d.pass_login = true;
    world
        .d
        .extra_env
        .push(("CTXLOOM_NEXT_TEST_REAL_AGENT".to_owned(), "1".to_owned()));
    world
        .cmd(r#"ctxloom run --one-shot "Create a file hello.txt in the current directory containing the word hello, then commit it with git add hello.txt and git commit -m 'add hello'. Say DONE when it is committed.""#)
        .expect("ran");
    let ran = world.last().expect("ran");
    println!("exit: {:?}\nstdout: {}", ran.code, ran.stdout.trim());
    for line in ran.stderr.lines().filter(|l| !l.contains("TOKEN")) {
        println!("stderr: {line}");
    }
    assert_eq!(ran.code, Some(0));
    let branch = git(&top, &["branch", "--list", "ctxloom/*"]);
    let name = branch.trim_start_matches(['*', '+', ' ']).to_owned();
    assert_eq!(
        git(&top, &["show", &format!("{name}:app/hello.txt")]).trim(),
        "hello"
    );
    assert!(
        ran.stderr.contains("kept: branch ctxloom/") && ran.stderr.contains("1 commit"),
        "{}",
        ran.said()
    );
    assert_eq!(wait_labelled_gone(&world.d.home), Vec::<String>::new());
}

/// A request to the real Claude Code (the cheapest model) that commits on its own branch and on a second one that it makes: both are in
/// the project afterwards, the second numbered beside the first, and the box's repository has gone. `NEXT_REAL_CLAUDE=1` too.
#[test]
#[ignore = "needs podman, the images, and a real login: NEXT_REAL_CONTAINERS_HOME and NEXT_REAL_CLAUDE"]
fn a_request_to_the_real_claude_code_that_commits_on_two_branches_has_both_in_the_project() {
    let Some(images) = images() else { return };
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let _alone = alone(&images);
    let mut world = world(&images);
    world.role("default").model = "claude-haiku-5-5".to_owned();
    world.role("default").permissions = Some(json!({"allow":["Bash","Read","Write","Edit"]}));
    world.d.pass_login = true;
    world
        .d
        .extra_env
        .push(("CTXLOOM_NEXT_TEST_REAL_AGENT".to_owned(), "1".to_owned()));
    world
        .cmd(r#"ctxloom run --one-shot "Do these steps in the current directory with git, one command at a time. First: create a file one.txt containing the word one, then git add one.txt and git commit -m one. Second: run git switch -c other, create a file two.txt containing the word two, then git add two.txt and git commit -m two. Say DONE when both commits are made.""#)
        .expect("ran");
    let ran = world.last().expect("ran");
    println!("exit: {:?}\nstdout: {}", ran.code, ran.stdout.trim());
    for line in ran.stderr.lines().filter(|l| !l.contains("TOKEN")) {
        println!("stderr: {line}");
    }
    assert_eq!(ran.code, Some(0));
    let project = world.d.project.clone();
    let listed = git(
        &project,
        &["branch", "--list", "ctxloom/*", "--format=%(refname:short)"],
    );
    let names: Vec<&str> = listed.lines().collect();
    assert_eq!(names.len(), 2, "{listed}\n{}", ran.said());
    let own = names.iter().find(|n| !n.ends_with("-2")).expect("its own");
    let second = names
        .iter()
        .find(|n| n.ends_with("-2"))
        .expect("the second, numbered");
    assert_eq!(
        git(&project, &["show", &format!("{own}:one.txt")]).trim(),
        "one"
    );
    assert_eq!(
        git(&project, &["show", &format!("{second}:two.txt")]).trim(),
        "two"
    );
    assert!(
        ran.stderr.contains("its branch other came in as"),
        "{}",
        ran.said()
    );
    assert!(
        std::fs::read_dir(world.d.data.join("boxes")).map_or(0, Iterator::count) == 0,
        "the box's repository has gone"
    );
    assert_eq!(wait_labelled_gone(&world.d.home), Vec::<String>::new());
}

/// A request whose role allows no Bash, to the real Claude Code (the cheapest model) in the box: the tool is declined by the program
/// itself, without ctxloom's permission tool, and the request does not hang. `NEXT_REAL_CLAUDE=1` too.
#[test]
#[ignore = "needs podman, the images, and a real login: NEXT_REAL_CONTAINERS_HOME and NEXT_REAL_CLAUDE"]
fn a_request_that_needs_a_tool_the_role_does_not_allow_is_declined_by_the_program_and_does_not_hang(
) {
    let Some(images) = images() else { return };
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let _alone = alone(&images);
    let mut world = world(&images);
    world.role("default").model = "claude-haiku-5-5".to_owned();
    world.role("default").permissions = Some(json!({"allow":["Read"]}));
    world.d.pass_login = true;
    world
        .d
        .extra_env
        .push(("CTXLOOM_NEXT_TEST_REAL_AGENT".to_owned(), "1".to_owned()));
    world
        .cmd(r#"ctxloom run --one-shot "Use the Bash tool to run: touch made-by-bash.txt . If you are not allowed to use it, say DECLINED and nothing else.""#)
        .expect("ran");
    let ran = world.last().expect("ran");
    println!("exit: {:?}\nstdout: {}", ran.code, ran.stdout.trim());
    for line in ran.stderr.lines().filter(|l| !l.contains("TOKEN")) {
        println!("stderr: {line}");
    }
    assert_eq!(ran.code, Some(0));
    assert!(!ran.stdout.trim().is_empty());
    let project = world.d.project.clone();
    // Nothing was made: its tree went with its branch.
    assert_eq!(git(&project, &["branch", "--list", "ctxloom/*"]), "");
    assert_eq!(labelled(&world.d.home), Vec::<String>::new());
}
