//! The steps of the daemon compatibility spec (`cli/daemon_compat.feature`): a
//! command, a terminal session's frontend and a hosted runner meeting a daemon
//! of another build. The build is the stamp a daemon is started under
//! (`CTXLOOM_TEST_STAMP`); the packages a client offers are `CTXLOOM_TEST_OFFER`,
//! `CTXLOOM_TEST_OFFER_FILE` (read at each call, so a running frontend's change)
//! and `CTXLOOM_TEST_RUNNER_OFFER`.

use std::time::Duration;

use crate::tests::files;
use cucumber::{given, then, when};

use super::daemon_spec::{
    child_stub, daemon_dir, discovery_now, env_of, hosted_child, kill_with_supervisor, seed_owner,
    session_ran, start_daemon_stamped, stub_claude, until, DAEMON_WAIT, NEWER_STAMP,
    STAMP_VARIABLE,
};
use super::World;

const OFFER_VARIABLE: &str = "CTXLOOM_TEST_OFFER";
const OFFER_FILE_VARIABLE: &str = "CTXLOOM_TEST_OFFER_FILE";
const RUNNER_OFFER_VARIABLE: &str = "CTXLOOM_TEST_RUNNER_OFFER";

/// The pid of the daemon the scenario started: the one that must go on serving.
fn started_pid(w: &World) -> u32 {
    w.daemon_spec
        .daemon
        .as_ref()
        .expect("the scenario started a daemon")
        .id()
}

#[given(
    expr = "a ctxloom daemon of another build is serving for this home, hosting a child {string}"
)]
fn another_build_hosting(w: &mut World, child: String) {
    assert_eq!(child, "brisk-copper-moth", "the child the harness hosts");
    // The child is launched by a client of the daemon's own build, so the
    // launch finds a daemon it need not replace; the scenario's commands are
    // this build's again afterwards.
    w.common.set_env(STAMP_VARIABLE, NEWER_STAMP.to_string());
    start_daemon_stamped(w, NEWER_STAMP);
    hosted_child(w);
    w.common.env.retain(|(name, _)| name != STAMP_VARIABLE);
}

#[given(expr = "the commands of this scenario offer the package {string}")]
fn commands_offer(w: &mut World, package: String) {
    w.common.set_env(OFFER_VARIABLE, package);
}

#[then("the daemon of the other build still serves, and nothing replaced it")]
fn other_build_still_serves(w: &mut World) {
    let found = discovery_now(w);
    assert_eq!(
        found.stamp, NEWER_STAMP,
        "the daemon serving is the other build's"
    );
    assert_eq!(found.pid, started_pid(w), "no other daemon replaced it");
}

#[then("the daemon of the other build was replaced by this build's")]
fn other_build_replaced(w: &mut World) {
    let old = started_pid(w);
    until(w, "the other build's daemon replaced", DAEMON_WAIT, |w| {
        let found = discovery_now(w);
        (found.stamp != NEWER_STAMP && found.pid != old).then_some(())
    });
}

#[given("its daemon was replaced by a daemon of another build")]
fn daemon_replaced_by_another_build(w: &mut World) {
    let pid = discovery_now(w).pid;
    kill_with_supervisor(w, pid);
    start_daemon_stamped(w, NEWER_STAMP);
}

#[given("the frontends of this scenario read their offer from a file")]
fn frontends_read_offer_from_file(w: &mut World) {
    let file = w.common.project.dir().join("test-offer");
    w.common
        .set_env(OFFER_FILE_VARIABLE, file.display().to_string());
}

#[given(expr = "the session's frontend comes to offer the package {string}")]
fn frontend_comes_to_offer(w: &mut World, package: String) {
    let file = w.common.project.dir().join("test-offer");
    files::put(file, package);
    // The frontend already holds its environment; the commands that follow
    // are of this build and offer what it does.
    w.common.env.retain(|(name, _)| name != OFFER_FILE_VARIABLE);
}

#[then(expr = "the session's terminal said {string}")]
fn terminal_said(w: &mut World, text: String) {
    let session = session_ran(w);
    assert!(
        session.output().contains(&text),
        "its terminal said {text:?}: {}",
        session.said()
    );
}

#[given(expr = "the runners of this daemon offer the package {string}")]
fn runners_offer(w: &mut World, package: String) {
    w.common.set_env(RUNNER_OFFER_VARIABLE, package);
}

#[when("a child is launched that will be hosted by a runner")]
fn child_launched(w: &mut World) {
    stub_claude(w, &child_stub());
    seed_owner(w);
    let mut env = env_of(w);
    env.push(("ANTHROPIC_API_KEY".to_string(), "a-key".to_string())); // gitleaks:allow
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    // Its launch is answered whether or not its runner attaches: what the
    // runner met is the runner's log's to say.
    w.common.project.run_with(
        &env,
        &[
            "session",
            "launch",
            "amber-quiet-heron",
            "--runtime",
            "host",
            "--workspace",
            "none",
            "--name",
            "brisk-copper-moth",
            "a task",
        ],
    );
}

/// What every runner process the daemon spawned has said, in its log.
fn runner_logs(w: &World) -> String {
    files::children(&daemon_dir(w).join("runners"))
        .iter()
        .map(|run| files::read(run.join("runner.log")).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

#[then(expr = "the runner's log says the daemon does not accept its offer, naming {string}")]
fn runner_refused(w: &mut World, package: String) {
    let said = until(
        w,
        "the runner's refusal",
        DAEMON_WAIT + Duration::from_secs(30),
        |w| {
            let logs = runner_logs(w);
            logs.contains("does not accept what this runner offers")
                .then_some(logs)
        },
    );
    assert!(said.contains(&package), "{package}: {said}");
}
