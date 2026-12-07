//! The evaluated configuration: `use:` selection, per-key layering at every
//! depth, and each value's layer. Scenarios are the design's own
//! (engine-auth-types.design.md, 2b and 3).

use std::collections::BTreeMap;

use ply::{path, Sourced};
use serde::Deserialize;

use super::*;
use crate::config::fixture::{evaluated, HOME, PROJECT};

fn env_of(config: &Evaluated, agent: &str) -> BTreeMap<String, (String, String)> {
    config
        .env(agent)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_iter()
        .map(|(name, said)| {
            let layer = config.layer_of(&said).to_string();
            (name, (said.into_inner(), layer))
        })
        .collect()
}

fn said(value: &str, layer: &str) -> (String, String) {
    (value.to_string(), layer.to_string())
}

// auth `use:`: the engine's selector picks its sibling block
#[test]
fn test_the_engine_s_auth_use_selects_its_sibling_block() {
    let config = evaluated(&[("home", HOME)]);
    #[derive(Deserialize)]
    struct Block {
        env: BTreeMap<String, String>,
    }
    let used = config
        .graph()
        .get(&path!("engines.claude-code.auth.#used"))
        .expect("#used on a mapping with use: subscription")
        .decode::<Block>()
        .unwrap();
    assert_eq!(
        used.env.get("CLAUDE_CODE_OAUTH_TOKEN").map(String::as_str),
        Some("${file:~/.config/secrets/claude-oauth-token}")
    );
    assert!(!used.env.contains_key("ANTHROPIC_API_KEY"));
}

// R3: an agent selects another type; the engine's block of that name is its base
#[test]
fn test_an_agent_overriding_auth_use_selects_the_engine_s_other_block() {
    let config = evaluated(&[("home", HOME)]);
    let effective = config.effective("batch").unwrap();
    assert_eq!(*effective.auth, "api-key");
    assert_eq!(config.layer_of(&effective.auth), "home");
    let plain = config.effective("plain").unwrap();
    assert_eq!(*plain.auth, "subscription");
    assert_eq!(config.layer_of(&plain.auth), "home");
}

// R1, composition: the selected type's env composes over the engine env, per
// key, each value with its layer; an unselected type's env is not in it
#[test]
fn test_the_selected_type_s_env_composes_over_the_engine_env_with_layers() {
    let config = evaluated(&[("home", HOME)]);
    let env = env_of(&config, "plain");
    assert_eq!(env["DISABLE_TELEMETRY"], said("1", "home"));
    assert_eq!(
        env["CLAUDE_CODE_OAUTH_TOKEN"],
        said("${file:~/.config/secrets/claude-oauth-token}", "home")
    );
    assert!(!env.contains_key("ANTHROPIC_API_KEY"));
}

// the agent's own env wins per key over the engine's; keys it does not say stay
#[test]
fn test_an_agent_env_entry_overrides_one_key_and_leaves_the_engine_s_others() {
    let config = evaluated(&[("home", HOME)]);
    let env = env_of(&config, "batch");
    assert_eq!(env["SHARED"], said("from-agent", "home"));
    assert_eq!(env["DISABLE_TELEMETRY"], said("1", "home"));
    assert_eq!(
        env["ANTHROPIC_BASE_URL"],
        said("https://api.example.test", "home")
    );
}

// per key at EVERY depth: a project overrides one key inside a variant block
// and its siblings, and the home's other blocks, stay
#[test]
fn test_a_project_overrides_one_key_inside_a_variant_block_only() {
    let config = evaluated(&[("home", HOME), ("project", PROJECT)]);
    let env = env_of(&config, "batch");
    assert_eq!(
        env["ANTHROPIC_API_KEY"],
        said("${file:/run/secrets/team-key}", "project")
    );
    assert_eq!(
        env["ANTHROPIC_BASE_URL"],
        said("https://api.example.test", "home")
    );
    // the engine's own subscription block is untouched by an agent's api-key edit
    let engine_side = config
        .graph()
        .get(&path!(
            "engines.claude-code.auth.subscription.env.CLAUDE_CODE_OAUTH_TOKEN"
        ))
        .unwrap();
    assert_eq!(engine_side.leaves().len(), 1);
}

// agent-over-engine is one generic merge: today `engines::resolve` replaces an
// env entry or a permissions document whole; here a nested key is the unit
#[test]
fn test_an_agent_overrides_a_nested_engine_key_without_replacing_its_parent() {
    let home = "schema_version: 11\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: { A: a, B: b }\nagents:\n  x:\n    engine: { use: claude-code }\n    auth:\n      api-key:\n        env: { B: agent }\n";
    let config = evaluated(&[("home", home)]);
    let env = env_of(&config, "x");
    assert_eq!(env["A"], said("a", "home"));
    assert_eq!(env["B"], said("agent", "home"));
}

// lists replace whole at every layer
#[test]
fn test_a_higher_layer_s_list_replaces_the_lower_whole() {
    let low = "schema_version: 11\nagents:\n  x:\n    engine: { use: claude-code }\n    profiles: [a, b]\n";
    let high = "schema_version: 11\nagents:\n  x:\n    profiles: [c]\n";
    let config = evaluated(&[("home", low), ("project", high)]);
    let leaves = config
        .graph()
        .get(&path!("agents.x.profiles"))
        .unwrap()
        .leaves();
    assert_eq!(leaves.len(), 1);
    assert_eq!(config.graph().layer_name(leaves[0].origin), "project");
}

// the model of an agent is read from the engine block of its own `engine:`
// variant, and carries its layer
#[test]
fn test_an_agent_s_model_comes_from_its_engine_variant_block() {
    let config = evaluated(&[("home", HOME), ("project", PROJECT)]);
    let effective = config.effective("batch").unwrap();
    assert_eq!(
        effective.model.as_deref().map(String::as_str),
        Some("haiku")
    );
    assert_eq!(config.layer_of(effective.model.as_ref().unwrap()), "home");
    assert!(config.effective("plain").unwrap().model.is_none());
}

#[test]
fn test_an_agent_no_layer_holds_is_not_found() {
    let config = evaluated(&[("home", HOME)]);
    assert_eq!(
        config.effective("ghost").unwrap_err(),
        EvaluateError::AgentNotFound {
            name: "ghost".to_string()
        }
    );
}

// the env and `--config-set` layers sit above home and project and name
// themselves as the origin
#[test]
fn test_the_environment_and_flag_layers_are_named_origins_above_the_files() {
    let base = crate::config::fixture::tree(HOME);
    let layers = override_layers(
        &base,
        &[(
            "CTXLOOM_CONFIG__ENGINES__CLAUDE-CODE__AUTH__USE".to_string(),
            "subscription".to_string(),
        )],
        &["engines.claude-code.auth.use=api-key".to_string()],
    );
    let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, [LAYER_ENV, LAYER_FLAGS]);
    let mut all = vec![crate::config::fixture::layer("home", HOME)];
    all.extend(layers);
    let config = Evaluated::new(all, &crate::config::fixture::declared()).unwrap();
    let used = config
        .graph()
        .get(&path!("engines.claude-code.auth.use"))
        .unwrap();
    let leaf = &used.leaves()[0];
    assert_eq!(config.graph().layer_name(leaf.origin), LAYER_FLAGS);
}

// compile-time use of Sourced: a field of a decoded struct carries its layer
#[test]
fn test_a_sourced_field_of_a_decoded_node_names_its_layer() {
    let config = evaluated(&[("home", HOME), ("project", PROJECT)]);
    #[derive(Deserialize)]
    struct Key {
        #[serde(rename = "ANTHROPIC_API_KEY")]
        key: Sourced<String>,
    }
    let key = config
        .graph()
        .get(&path!("agents.batch.#env"))
        .unwrap()
        .decode::<Key>()
        .unwrap();
    assert_eq!(config.layer_of(&key.key), "project");
}
