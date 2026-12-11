use run_ports::{Launch, LaunchKind, RunnerLauncher, Stdio, TurnCommand};

use super::Unlaunched;

/// A daemon with no launcher starts no child: the refusal is deterministic
/// (trying again fails the same way) and nothing spawned.
#[test]
fn a_daemon_given_no_launcher_starts_no_child() {
    let launch = Launch::new(
        LaunchKind::Child,
        "claude-code",
        Stdio::StreamJson,
        TurnCommand::new("claude"),
    );
    let Err(refused) = Unlaunched.start_child(&launch) else {
        panic!("a child was started");
    };
    assert!(refused.deterministic);
}
