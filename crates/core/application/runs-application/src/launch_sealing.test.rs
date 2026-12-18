//! The daemon seals the one call: what a gate does with the launch a client
//! sent.

use sessions::{AgentLaunch, ChildEnvEntry, LaunchChild};

use super::{sealed_by, LaunchSealing};

fn asked() -> LaunchChild {
    LaunchChild {
        launch: Some(AgentLaunch {
            env: vec![ChildEnvEntry {
                name: "ANTHROPIC_API_KEY".to_string(),
                plain: "sk-secret".to_string(),
                sealed: Vec::new(),
            }],
            settings_places: vec![ChildEnvEntry {
                name: "CLAUDE_CONFIG_DIR".to_string(),
                plain: "/home/alice/.claude".to_string(),
                sealed: Vec::new(),
            }],
            ..AgentLaunch::default()
        }),
        ..LaunchChild::default()
    }
}

/// A sealer that moves each value to `sealed`, prefixed.
struct Prefixing;

impl LaunchSealing for Prefixing {
    fn sealed(&self, asked: &LaunchChild) -> Option<AgentLaunch> {
        let mut launch = asked.launch.clone()?;
        for entry in &mut launch.env {
            entry.sealed = format!("sealed:{}", entry.plain).into_bytes();
            entry.plain.clear();
        }
        Some(launch)
    }
}

/// A sealer that cannot seal.
struct Failing;

impl LaunchSealing for Failing {
    fn sealed(&self, _: &LaunchChild) -> Option<AgentLaunch> {
        None
    }
}

/// The sealing's launch replaces the client's: the value rides only sealed.
#[test]
fn a_launch_is_the_sealings_not_the_clients() {
    let stamped = sealed_by(Some(&Prefixing), asked());
    let env = &stamped.launch.expect("a launch").env;
    assert_eq!(env[0].sealed, b"sealed:sk-secret");
    assert!(env[0].plain.is_empty());
}

/// A launch that cannot be sealed is left with none, which the owner refuses:
/// the secret is never recorded plain as a fallback.
#[test]
fn a_launch_that_cannot_be_sealed_is_left_with_none() {
    assert_eq!(sealed_by(Some(&Failing), asked()).launch, None);
}

/// With no sealing at all, an environment value sent in the clear is dropped;
/// a settings place, which is no secret, stays.
#[test]
fn with_no_sealing_a_value_sent_in_the_clear_is_dropped() {
    let launch = sealed_by(None, asked()).launch.expect("a launch");
    assert!(launch.env.is_empty());
    assert_eq!(launch.settings_places.len(), 1);
}
