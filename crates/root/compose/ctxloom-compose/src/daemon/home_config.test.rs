//! The home config read as the daemon reads it, under a temporary home.

use super::home_config;
use crate::fixtures;

fn home_with(text: Option<&str>) -> (file_system::Rooted, std::path::PathBuf) {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    fixtures::mkdirs(config_files::home_library(&home));
    if let Some(text) = text {
        fixtures::put_mode(
            config_files::home_library(&home).join(config_files::CONFIG_FILE_NAME),
            text,
            0o644,
        );
    }
    (root, home)
}

/// No config file is a config that reads: every key takes its default.
#[test]
fn a_home_without_a_config_file_reads() {
    let (_root, home) = home_with(None);
    let config = home_config(&fixtures::fs(), &home).expect("it reads");
    assert_eq!(config.drain_timeout(), None);
}

/// A config that is not YAML is an error, never silently a default.
#[test]
fn a_home_config_that_is_not_yaml_does_not_read() {
    let (_root, home) = home_with(Some("schema_version: [unclosed\n"));
    let error = home_config(&fixtures::fs(), &home).expect_err("it does not read");
    assert!(
        matches!(
            error,
            library_application::AppError::ConfigUnparsable { .. }
        ),
        "{error:?}"
    );
}

fn env_of(vars: &[(&str, &str)]) -> process_env::EnvSnapshot {
    process_env::EnvSnapshot::of(vars.iter().map(|(n, v)| (n.to_string(), v.to_string())))
}

/// With no config and no environment the daemon is scoped and an engine capped at 8G and 1G.
#[test]
fn scope_settings_default_to_a_scoped_daemon_and_8g_1g() {
    let (_root, home) = home_with(None);
    let (settings, bad) = super::scope_settings(&fixtures::fs(), &home, &env_of(&[]));
    assert_eq!(settings, scope_systemd::settings::Settings::default());
    assert_eq!(bad, None);
}

/// The home config's daemon.scope, daemon.engine_memory_max and daemon.engine_swap_max are the settings.
#[test]
fn scope_settings_are_the_home_configs_words() {
    let (_root, home) = home_with(Some(
        "schema_version: 8\ndaemon:\n  scope: off\n  engine_memory_max: 16G\n  engine_swap_max: none\n",
    ));
    let (settings, bad) = super::scope_settings(&fixtures::fs(), &home, &env_of(&[]));
    assert!(!settings.daemon_scope);
    assert_eq!(settings.memory_max.as_deref(), Some("16G"));
    assert_eq!(settings.swap_max, "infinity");
    assert_eq!(bad, None);
}

/// The environment's variables win over the config's words.
#[test]
fn scope_settings_take_the_environment_over_the_config() {
    let (_root, home) = home_with(Some(
        "schema_version: 8\ndaemon:\n  scope: off\n  engine_memory_max: 16G\n",
    ));
    let env = env_of(&[
        ("CTXLOOM_DAEMON_SCOPE", "on"),
        ("CTXLOOM_ENGINE_MEMORY_MAX", "none"),
    ]);
    let (settings, _) = super::scope_settings(&fixtures::fs(), &home, &env);
    assert!(settings.daemon_scope);
    assert_eq!(settings.memory_max, None);
}

/// A word in the environment that is no setting is answered, and the defaults hold, rather than a cap silently dropped.
#[test]
fn a_bad_environment_word_is_answered_and_the_defaults_hold() {
    let (_root, home) = home_with(None);
    let (settings, bad) = super::scope_settings(
        &fixtures::fs(),
        &home,
        &env_of(&[("CTXLOOM_ENGINE_MEMORY_MAX", "lots")]),
    );
    assert_eq!(settings, scope_systemd::settings::Settings::default());
    assert_eq!(bad.unwrap().source, "CTXLOOM_ENGINE_MEMORY_MAX");
}

/// A config that does not read says nothing; the daemon still gets the defaults.
#[test]
fn an_unreadable_config_leaves_the_defaults() {
    let (_root, home) = home_with(Some("schema_version: [unclosed\n"));
    let (settings, bad) = super::scope_settings(&fixtures::fs(), &home, &env_of(&[]));
    assert_eq!(settings, scope_systemd::settings::Settings::default());
    assert_eq!(bad, None);
}
