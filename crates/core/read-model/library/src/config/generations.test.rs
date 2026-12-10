//! The generations' steps, each pinned on its own: the registry's steps are
//! the spec of what an older layer becomes. Every test writes the OLD shape.

use super::*;
use crate::config::fixture::tree;
use tidemark_files::DocPath;

fn at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    v.get(&DocPath::parse(path).unwrap())
}

fn said(v: &Value, path: &str) -> Option<String> {
    at(v, path).and_then(Value::text)
}

/// The upcast registry spans the oldest readable generation to the current one.
#[test]
fn test_the_registry_reads_the_oldest_to_the_current_generation() {
    assert_eq!(registry().oldest(), OLDEST);
    assert_eq!(registry().current(), CURRENT);
}

/// A generation above the current is unreadable as newer, one below the oldest (zero
/// included) as older, and both ends of the range are readable.
#[test]
fn test_a_generation_outside_the_range_is_not_readable() {
    assert_eq!(readable(u64::from(CURRENT) + 1), Err(Unreadable::Newer));
    assert_eq!(readable(u64::from(u32::MAX) + 1), Err(Unreadable::Newer));
    assert_eq!(readable(u64::from(OLDEST) - 1), Err(Unreadable::Older));
    assert_eq!(readable(0), Err(Unreadable::Older));
    assert_eq!(readable(u64::from(OLDEST)), Ok(OLDEST));
    assert_eq!(readable(u64::from(CURRENT)), Ok(CURRENT));
}

/// A layer already at the current generation is returned exactly as written.
#[test]
fn test_a_current_layer_is_returned_as_written_with_its_stamp_untouched() {
    let v = tree("schema_version: 11\ncompanions: [acme]\n");
    assert_eq!(migrate(v.clone(), CURRENT), v);
}

/// Migrating from any older generation leaves the current-generation stamp.
#[test]
fn test_each_step_stamps_the_generation_it_reaches() {
    let v = tree("schema_version: 7\n");
    assert_eq!(
        said(&migrate(v, 7), "schema_version").as_deref(),
        Some("11")
    );
    let v = tree("schema_version: 10\n");
    assert_eq!(
        said(&migrate(v, 10), "schema_version").as_deref(),
        Some("11")
    );
}

/// Only the steps at or after the generation found run: the step that drops
/// `essence_max_chars` leaves a generation 8 file alone.
#[test]
fn test_the_steps_run_from_the_generation_found_and_no_earlier() {
    // 7 to 8 is the only step that drops the key: a generation 8 file keeps it.
    let doc = "schema_version: 8\nconfig:\n  essence_max_chars: 1\n";
    assert!(at(&migrate(tree(doc), 8), "config").is_some());
    let doc = "schema_version: 7\nconfig:\n  essence_max_chars: 1\n";
    assert!(at(&migrate(tree(doc), 7), "config").is_none());
}

/// Dropping a generation 7 key keeps the `config` section's other keys.
#[test]
fn test_generation_7_keeps_a_config_section_the_key_did_not_fill() {
    let doc = "schema_version: 7\nconfig:\n  essence_max_chars: 1\n  premised: always\n";
    let v = migrate(tree(doc), 7);
    assert_eq!(said(&v, "config.premised").as_deref(), Some("always"));
    assert!(at(&v, "config.essence_max_chars").is_none());
}

/// A generation 9 file still holding a name list is left for the strict decode to refuse,
/// not quietly repaired by the chain.
#[test]
fn test_a_generation_9_name_list_is_left_for_the_strict_decode() {
    let v = migrate(tree("schema_version: 9\ncompanions: [acme]\n"), 9);
    assert!(matches!(at(&v, "companions"), Some(Value::Seq(_))));
}

/// A generation 8 companion name list becomes one entry per name; an empty or null list
/// leaves no section.
#[test]
fn test_a_generation_8_name_list_registers_each_name() {
    let v = migrate(tree("schema_version: 8\ncompanions: [acme, beta]\n"), 8);
    assert!(matches!(at(&v, "companions.acme"), Some(Value::Map(_))));
    assert!(matches!(at(&v, "companions.beta"), Some(Value::Map(_))));
    let none = migrate(tree("schema_version: 8\ncompanions: []\n"), 8);
    assert!(at(&none, "companions").is_none());
    let null = migrate(tree("schema_version: 8\ncompanions:\n"), 8);
    assert!(at(&null, "companions").is_none());
}

/// A value the upcaster cannot interpret is left as written for the strict decode to
/// refuse.
#[test]
fn test_a_malformed_value_is_left_for_the_strict_decode() {
    let v = migrate(
        tree("schema_version: 9\nengines:\n  e:\n    env: [a, {b: c}]\n"),
        9,
    );
    assert!(matches!(at(&v, "engines.e.env"), Some(Value::Seq(_))));
}

/// Migrating from generation 7 applies every step in order, 7 to 10, and ends at the
/// current generation.
#[test]
fn test_every_step_has_a_forward_form_and_the_chain_is_whole() {
    let m = registry()
        .migrate_from(Generation7(tree("schema_version: 7\n")), 7)
        .unwrap();
    assert_eq!(m.applied, [7, 8, 9, 10]);
    assert_eq!((m.from, m.to), (7, 11));
}

/// An old env name list becomes a mapping that passes each variable through from the
/// environment.
#[test]
fn test_a_name_list_env_is_a_pass_through_mapping_and_other_lists_stay() {
    let v = migrate(
        tree("schema_version: 9\nengines:\n  e:\n    env: [HTTPS_PROXY]\nagents:\n  a:\n    env: [X]\n"),
        9,
    );
    assert_eq!(
        said(&v, "engines.e.env.HTTPS_PROXY").as_deref(),
        Some("${env:HTTPS_PROXY}")
    );
    assert_eq!(said(&v, "agents.a.env.X").as_deref(), Some("${env:X}"));
}

fn infrastructure(v: &Value, function: &str) -> Option<String> {
    said(v, &format!("infrastructure.{function}"))
}

/// An old agent named `distiller` becomes both the titling and the distilling
/// infrastructure function.
#[test]
fn test_a_declared_distiller_becomes_both_infrastructure_functions() {
    let v = migrate(
        tree("schema_version: 9\nagents:\n  distiller:\n    engine: opencode\n"),
        9,
    );
    assert_eq!(infrastructure(&v, "titling").as_deref(), Some("distiller"));
    assert_eq!(
        infrastructure(&v, "distilling").as_deref(),
        Some("distiller")
    );
}

/// Without a distiller agent, every infrastructure function stays off and no section is
/// made.
#[test]
fn test_no_distiller_leaves_every_infrastructure_function_off() {
    let v = migrate(
        tree("schema_version: 9\nagents:\n  dev:\n    engine: opencode\n"),
        9,
    );
    assert!(at(&v, "infrastructure").is_none());
    let v = migrate(tree("schema_version: 9\n"), 9);
    assert!(at(&v, "infrastructure").is_none());
}

/// An infrastructure map already written keeps its entries, and only the missing function
/// is filled in.
#[test]
fn test_a_migration_keeps_an_infrastructure_map_already_written() {
    let doc = "schema_version: 9\ninfrastructure:\n  titling: mine\nagents:\n  distiller: {}\n";
    let v = migrate(tree(doc), 9);
    assert_eq!(infrastructure(&v, "titling").as_deref(), Some("mine"));
    assert_eq!(
        infrastructure(&v, "distilling").as_deref(),
        Some("distiller")
    );
}

// ---- generation 10 to 11: the OLD shapes, each lifted to `use:` ----

/// An old auth word, or an auth file, becomes an `auth.use` mapping, the file as the
/// login type with its path.
#[test]
fn test_an_old_auth_word_or_file_becomes_a_use_mapping() {
    let doc = "schema_version: 10\nengines:\n  claude-code:\n    auth: none\n  opencode:\n    auth:\n      file: /home/u/.local/auth.json\n";
    let v = migrate(tree(doc), 10);
    assert_eq!(
        said(&v, "engines.claude-code.auth.use").as_deref(),
        Some("none")
    );
    assert_eq!(
        said(&v, "engines.opencode.auth.use").as_deref(),
        Some("login")
    );
    assert_eq!(
        said(&v, "engines.opencode.auth.login.file").as_deref(),
        Some("/home/u/.local/auth.json")
    );
}

/// The old `token` auth maps to each known engine's default type, and an engine the table
/// never held keeps the word for the declared-variant check to refuse.
#[test]
fn test_the_frozen_token_table_names_each_engine_s_default_and_no_other_engine() {
    let doc = "schema_version: 10\nengines:\n  claude-code:\n    auth: token\n  opencode:\n    auth: token\n  acme:\n    auth: token\n";
    let v = migrate(tree(doc), 10);
    assert_eq!(
        said(&v, "engines.claude-code.auth.use").as_deref(),
        Some("subscription")
    );
    assert_eq!(
        said(&v, "engines.opencode.auth.use").as_deref(),
        Some("provider-keys")
    );
    // an engine the table never held keeps the word, for the declared-variant judge to refuse
    assert_eq!(said(&v, "engines.acme.auth").as_deref(), Some("token"));
}

/// An old auth that lists env variables, alone or beside a file, is refused as ambiguous,
/// naming the path and variables.
#[test]
fn test_an_ambiguous_old_auth_is_named_with_its_variables() {
    let one = tree(
        "schema_version: 10\nengines:\n  claude-code:\n    auth:\n      env: [A_KEY, B_KEY]\n",
    );
    assert_eq!(
        refuse_ambiguous_auth(&one),
        Err(ConfigError::AuthAmbiguous {
            path: "engines.claude-code.auth".to_string(),
            names: "A_KEY, B_KEY".to_string(),
        })
    );
    let both = tree(
        "schema_version: 10\nengines:\n  opencode:\n    auth:\n      env: [K]\n      file: /f\n",
    );
    assert!(matches!(
        refuse_ambiguous_auth(&both),
        Err(ConfigError::AuthAmbiguous { .. })
    ));
}

/// A clear old auth, a current-shape auth, or no auth is not ambiguous.
#[test]
fn test_a_clear_or_new_auth_is_not_ambiguous() {
    let clear = tree("schema_version: 10\nengines:\n  claude-code:\n    auth: login\n  opencode:\n    auth: { file: /f }\n");
    assert_eq!(refuse_ambiguous_auth(&clear), Ok(()));
    let new = tree("schema_version: 11\nengines:\n  claude-code:\n    auth: { use: api-key, api-key: { env: { K: x } } }\n");
    assert_eq!(refuse_ambiguous_auth(&new), Ok(()));
    assert_eq!(refuse_ambiguous_auth(&tree("schema_version: 10\n")), Ok(()));
}

/// An agent's old engine word and engine blocks merge into one engine mapping; an agent
/// with a blank or no engine gains none.
#[test]
fn test_an_agent_s_engine_word_and_blocks_become_one_engine_mapping() {
    let doc = "schema_version: 10\nagents:\n  dev:\n    engine: claude-code\n    engines:\n      claude-code:\n        model: haiku\n      opencode:\n        model: big\n  bare:\n    profiles: [p]\n  blank:\n    engine: ''\n    profiles: [p]\n";
    let v = migrate(tree(doc), 10);
    assert_eq!(
        said(&v, "agents.dev.engine.use").as_deref(),
        Some("claude-code")
    );
    assert_eq!(
        said(&v, "agents.dev.engine.claude-code.model").as_deref(),
        Some("haiku")
    );
    assert_eq!(
        said(&v, "agents.dev.engine.opencode.model").as_deref(),
        Some("big")
    );
    assert!(at(&v, "agents.dev.engines").is_none());
    assert!(at(&v, "agents.bare.engine").is_none());
    assert!(at(&v, "agents.blank.engine").is_none());
}

/// An old runtime word becomes a `runtime.use` mapping at the project, engine and agent
/// level.
#[test]
fn test_a_runtime_word_becomes_a_use_mapping_at_every_level() {
    let doc = "schema_version: 10\nruntime: host\nengines:\n  claude-code:\n    runtime: container-rootless\nagents:\n  d:\n    runtime: container-rootful\n";
    let v = migrate(tree(doc), 10);
    assert_eq!(said(&v, "runtime.use").as_deref(), Some("host"));
    assert_eq!(
        said(&v, "engines.claude-code.runtime.use").as_deref(),
        Some("container-rootless")
    );
    assert_eq!(
        said(&v, "agents.d.runtime.use").as_deref(),
        Some("container-rootful")
    );
}

/// The old `isolation.base` moves into both container variants, so nothing of it is lost,
/// while other isolation keys stay.
#[test]
fn test_the_old_image_base_moves_into_both_container_variants() {
    let doc =
        "schema_version: 10\nruntime: host\nisolation:\n  base: ctxloom\n  wsl_distro: Ubuntu\n";
    let v = migrate(tree(doc), 10);
    for variant in ["container-rootless", "container-rootful"] {
        assert_eq!(
            said(&v, &format!("runtime.{variant}.base.use")).as_deref(),
            Some("ctxloom")
        );
    }
    assert_eq!(said(&v, "runtime.use").as_deref(), Some("host"));
    assert!(at(&v, "isolation.base").is_none());
    assert_eq!(said(&v, "isolation.wsl_distro").as_deref(), Some("Ubuntu"));
}

/// A free-text isolation base becomes an image reference and the word `devcontainer`
/// stays a word; an isolation section the base alone filled leaves with it.
#[test]
fn test_a_free_text_base_is_an_image_ref_and_devcontainer_is_a_word() {
    let image = migrate(
        tree("schema_version: 10\nisolation:\n  base: registry.example/agent:7\n"),
        10,
    );
    assert_eq!(
        said(&image, "runtime.container-rootless.base.use").as_deref(),
        Some("image")
    );
    assert_eq!(
        said(&image, "runtime.container-rootless.base.image.ref").as_deref(),
        Some("registry.example/agent:7")
    );
    assert!(
        at(&image, "isolation").is_none(),
        "an isolation the base alone filled leaves with it"
    );
    assert!(at(&image, "runtime.use").is_none());
    let dev = migrate(
        tree("schema_version: 10\nisolation:\n  base: devcontainer\n"),
        10,
    );
    assert_eq!(
        said(&dev, "runtime.container-rootful.base.use").as_deref(),
        Some("devcontainer")
    );
}

/// Keys no step names are carried over with their types.
#[test]
fn test_every_other_key_survives_the_step_with_its_type() {
    let doc = "schema_version: 10\nnote: kept\nui:\n  list_window: 12\nagents:\n  d:\n    custom: { deep: [1, 2.5, true] }\n";
    let v = migrate(tree(doc), 10);
    assert_eq!(at(&v, "ui.list_window"), Some(&Value::Int(12)));
    assert!(matches!(at(&v, "agents.d.custom.deep"), Some(Value::Seq(items)) if items.len() == 3));
    assert_eq!(said(&v, "note").as_deref(), Some("kept"));
}
