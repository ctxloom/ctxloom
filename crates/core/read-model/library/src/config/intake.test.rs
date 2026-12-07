//! ctxloom's rules for ply's intake: the variable spelling, what is a list,
//! and the layers a load puts together.

use super::*;
use crate::config::fixture::{declared, tree};

fn ingredients(environ: &[(&str, &str)], config_set: &[&str]) -> Ingredients {
    Ingredients {
        files: vec![
            FileInput {
                role: HOME,
                path: PathBuf::from("/home/u/.ctxloom/config.yaml"),
                tree: Some(tree(
                    "schema_version: 11\nengines:\n  claude-code:\n    command: claude\nagents:\n  dev:\n    profiles: [a]\n",
                )),
            },
            FileInput {
                role: PROJECT,
                path: PathBuf::from("/work/app/.ctxloom/config.yaml"),
                tree: None,
            },
        ],
        environ: environ
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        config_set: config_set.iter().map(ToString::to_string).collect(),
        declared: declared(),
    }
}

fn roles(taken: &ply::intake::Intaken) -> Vec<String> {
    taken.layers.iter().map(|l| l.role.clone()).collect()
}

#[test]
fn test_the_prefix_nests_with_a_double_underscore() {
    assert_eq!(ENV_PREFIX, "CTXLOOM_CONFIG__");
}

#[test]
fn test_an_engine_name_with_a_hyphen_is_spelled_with_an_underscore_in_a_variable() {
    let set = declared();
    assert_eq!(
        spelled(&set, "ENGINES__CLAUDE_CODE__COMMAND"),
        "ENGINES__claude-code__COMMAND"
    );
    // a key that is not an engine's hyphenated name is as it was
    assert_eq!(
        spelled(&set, "AGENTS__MY_AGENT__ENGINE"),
        "AGENTS__MY_AGENT__ENGINE"
    );
    assert_eq!(spelled(&set, "SYNC__ON_RUN"), "SYNC__ON_RUN");
}

#[test]
fn test_only_the_keys_the_schema_makes_lists_are_split_at_commas() {
    let list = BySchema.coerce(&["agents".into(), "dev".into(), "profiles".into()], "a, b");
    assert_eq!(
        list,
        Value::Seq(vec![Value::Str("a".into()), Value::Str("b".into())])
    );
    let text = BySchema.coerce(&["default_agent".into()], "a, b");
    assert_eq!(text, Value::Str("a, b".into()));
    // text that looks like a number stays text: the schema judges it
    assert_eq!(
        BySchema.coerce(&["sync".into()], "12"),
        Value::Str("12".into())
    );
}

#[test]
fn test_the_layers_are_the_files_then_the_environment_then_the_flags() {
    let all = ingredients(
        &[("CTXLOOM_CONFIG__DEFAULT_AGENT", "dev")],
        &["sync.on_run=none"],
    );
    let taken = all.intake(None, &mut |_, _| {});
    assert!(taken.errors.is_empty(), "{:?}", taken.errors);
    assert_eq!(roles(&taken), ["home", "env", "--config-set"]);
    // a file is shown by its path, the others by their names
    assert_eq!(taken.layers[0].shown, "/home/u/.ctxloom/config.yaml");
    assert_eq!(taken.layers[1].shown, "env");
}

#[test]
fn test_a_variable_under_the_old_prefix_is_no_config() {
    let all = ingredients(&[("CTXLOOM_CONFIG_DEFAULT_AGENT", "dev")], &[]);
    let taken = all.intake(None, &mut |_, _| {});
    assert_eq!(roles(&taken), ["home"]);
}

#[test]
fn test_a_hyphenated_engine_is_reached_by_its_underscore_spelling() {
    let all = ingredients(
        &[("CTXLOOM_CONFIG__ENGINES__CLAUDE_CODE__COMMAND", "mine")],
        &[],
    );
    let taken = all.intake(None, &mut |_, _| {});
    let graph = taken.builder.build().unwrap();
    let node = graph
        .get(&ply::path!("engines.claude-code.command"))
        .unwrap();
    let leaf = &node.leaves()[0];
    assert_eq!(graph.layer_name(leaf.origin), "env");
}

// the seam a load shares with `override_layers`: the same names, the new spelling
#[test]
fn test_the_override_layers_are_named_env_then_flags_and_the_flag_wins() {
    use crate::config::evaluated::{override_layers, Evaluated, LAYER_ENV, LAYER_FLAGS};
    let base =
        tree("schema_version: 11\nengines:\n  claude-code:\n    auth: { use: subscription }\n");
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
    let mut all = vec![crate::config::fixture::layer(
        "home",
        "schema_version: 11\nengines:\n  claude-code:\n    auth: { use: subscription }\n",
    )];
    all.extend(layers);
    let config = Evaluated::new(all, &declared()).unwrap();
    let used = config
        .graph()
        .get(&ply::path!("engines.claude-code.auth.use"))
        .unwrap();
    assert_eq!(
        config.graph().layer_name(used.leaves()[0].origin),
        LAYER_FLAGS
    );
}

#[test]
fn test_a_name_that_two_keys_match_is_refused_not_guessed() {
    let mut all = ingredients(&[("CTXLOOM_CONFIG__AGENTS__DEV__PROFILES", "x")], &[]);
    all.files[0].tree = Some(tree(
        "schema_version: 11\nagents:\n  dev:\n    profiles: [a]\n  DEV:\n    profiles: [b]\n",
    ));
    let taken = all.intake(None, &mut |_, _| {});
    assert!(taken
        .errors
        .iter()
        .any(|e| matches!(e, ply::intake::IntakeError::AmbiguousKey { .. })));
}

#[test]
fn test_a_flag_keeps_the_case_it_was_typed_in() {
    let all = ingredients(&[], &["agents.Dev.profiles=a"]);
    let taken = all.intake(None, &mut |_, _| {});
    let graph = taken.builder.build().unwrap();
    assert!(graph.get(&ply::path!("agents.Dev.profiles")).is_some());
}

#[test]
fn test_the_filter_sees_each_file_by_role_and_may_take_keys_out() {
    let all = ingredients(&[], &[]);
    let mut seen = Vec::new();
    let taken = all.intake(None, &mut |role, tree| {
        seen.push(role.to_string());
        if role == HOME {
            crate::config::value_ops::remove(tree, "agents");
        }
    });
    let graph = taken.builder.build().unwrap();
    assert_eq!(seen, [HOME]);
    assert!(graph.get(&ply::path!("agents")).is_none());
}
