//! The statusline's count of waiting asks: nothing where it cannot be asked.

use crate::fixtures::World;

const SESSION: &str = "projects/swift-amber-falcon/sessions/brisk-copper-moth";

/// With no daemon serving the home, the statusline's waiting-ask count is 0 and no daemon is started (a unit test's executable never spawns itself as the daemon).
#[test]
fn test_no_daemon_serving_counts_no_ask() {
    let mut world = World::new("statusline-asks-no-daemon");
    world.set(run_ports::SESSION_VARIABLE, SESSION);
    assert_eq!(super::waiting(&world.env()), 0);
}

/// A session name that carries no project is counted as having no waiting ask rather than failing the statusline.
#[test]
fn test_a_session_naming_no_project_counts_no_ask() {
    let mut world = World::new("statusline-asks-no-project");
    world.set(run_ports::SESSION_VARIABLE, "not-a-session-name");
    assert_eq!(super::waiting(&world.env()), 0);
}

/// With no session in the environment the statusline shows no waiting asks.
#[test]
fn test_no_session_counts_no_ask() {
    let world = World::new("statusline-asks-no-session");
    assert_eq!(super::waiting(&world.env()), 0);
}
