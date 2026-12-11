//! The data `config show`, `agent show` and `engine show` render: the
//! evaluated value with each leaf's layer. The formatting is not tested here.

use super::*;
use crate::config::fixture::{evaluated, HOME, PROJECT};

fn leaf<'a>(leaves: &'a [ShownLeaf], path: &str) -> &'a ShownLeaf {
    leaves
        .iter()
        .find(|l| l.path == path)
        .unwrap_or_else(|| panic!("no leaf {path} in {leaves:?}"))
}

/// Showing an agent's engine overlay lists every evaluated leaf with the layer it came
/// from, including engine values the agent did not override.
#[test]
fn test_a_show_of_an_agent_s_engine_overlay_prints_each_evaluated_leaf_with_its_layer() {
    let config = evaluated(&[("home", HOME), ("project", PROJECT)]);
    let leaves = config_leaves(config.graph(), Some("agents.batch.#engine")).unwrap();
    let key = leaf(&leaves, "auth.api-key.env.ANTHROPIC_API_KEY");
    assert_eq!(key.value, "${file:/run/secrets/team-key}");
    assert_eq!(key.layer, "project");
    let url = leaf(&leaves, "auth.api-key.env.ANTHROPIC_BASE_URL");
    assert_eq!(url.layer, "home");
    // the engine's value the agent did not override still shows, from the engine's layer
    assert_eq!(leaf(&leaves, "env.DISABLE_TELEMETRY").layer, "home");
    assert_eq!(leaf(&leaves, "env.SHARED").value, "from-agent");
}

/// Showing an engine block lists its own values and layers, not a project agent's
/// override of them.
#[test]
fn test_a_show_of_an_engine_block_prints_it_with_layers() {
    let config = evaluated(&[("home", HOME), ("project", PROJECT)]);
    let leaves = config_leaves(config.graph(), Some("engines.claude-code")).unwrap();
    assert_eq!(leaf(&leaves, "auth.use").value, "subscription");
    assert_eq!(leaf(&leaves, "auth.use").layer, "home");
    // the project's agent override is not the engine's own value
    assert_eq!(
        leaf(&leaves, "auth.api-key.env.ANTHROPIC_API_KEY").value,
        "${env:WORK_ANTHROPIC_KEY}"
    );
}

/// A path shows only that subtree, and no path shows every leaf of every layer.
#[test]
fn test_config_show_of_a_path_prints_that_subtree_and_the_whole_prints_everything() {
    let config = evaluated(&[("home", HOME), ("project", PROJECT)]);
    let one = config_leaves(config.graph(), Some("agents.batch.auth.use")).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].value, "api-key");
    assert_eq!(one[0].layer, "home");
    let all = config_leaves(config.graph(), None).unwrap();
    assert!(all.iter().any(|l| l.path == "engines.claude-code.auth.use"));
    assert!(all.iter().any(|l| l.layer == "project"));
}

/// Virtual nodes such as `#used` are read through the same path grammar as stored keys.
#[test]
fn test_config_show_reads_a_virtual_node_through_the_same_path_grammar() {
    let config = evaluated(&[("home", HOME), ("project", PROJECT)]);
    let used = config_leaves(config.graph(), Some("agents.batch.#engine.auth.#used.env")).unwrap();
    assert!(used
        .iter()
        .any(|l| l.path == "ANTHROPIC_API_KEY" && l.layer == "project"));
}

/// Text that is not a valid path is refused rather than showing nothing.
#[test]
fn test_config_show_refuses_text_that_is_no_path() {
    let config = evaluated(&[("home", HOME)]);
    assert!(config_leaves(config.graph(), Some("a..b")).is_err());
}
