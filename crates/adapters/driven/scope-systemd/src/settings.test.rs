//! The settings: the default, the config's words, the environment's winning,
//! `none`, and the first word that is not one named with its source.

use process_env::EnvSnapshot;

use super::*;

presentation::english_for!(&[crate::scope::EN_US.1]);

fn env(vars: &[(&str, &str)]) -> EnvSnapshot {
    EnvSnapshot::of(vars.iter().map(|(n, v)| (n.to_string(), v.to_string())))
}

fn says<'a>(scope: &'a str, memory_max: &'a str, swap_max: &'a str) -> ConfigSays<'a> {
    ConfigSays {
        scope,
        memory_max,
        swap_max,
    }
}

/// With nothing said the daemon is scoped and an engine is capped at 8G of memory and 1G of swap.
#[test]
fn test_nothing_said_scopes_the_daemon_and_caps_an_engine_at_8g_and_1g() {
    let settings = Settings::resolve(&ConfigSays::default(), &env(&[])).unwrap();
    assert_eq!(settings, Settings::default());
    assert!(settings.daemon_scope);
    assert_eq!(settings.memory_max.as_deref(), Some("8G"));
    assert_eq!(settings.swap_max, "1G");
}

/// The home config's words are the settings, each alone.
#[test]
fn test_the_configs_words_are_the_settings() {
    let settings = Settings::resolve(&says("off", "16G", "512M"), &env(&[])).unwrap();
    assert!(!settings.daemon_scope);
    assert_eq!(settings.memory_max.as_deref(), Some("16G"));
    assert_eq!(settings.swap_max, "512M");
}

/// The environment wins over the config, per setting, and an empty variable says nothing.
#[test]
fn test_the_environment_wins_over_the_config_per_setting() {
    let vars = env(&[
        (ENGINE_MEMORY_MAX_VARIABLE, "32G"),
        (DAEMON_SCOPE_VARIABLE, ""),
    ]);
    let settings = Settings::resolve(&says("off", "16G", "512M"), &vars).unwrap();
    assert_eq!(settings.memory_max.as_deref(), Some("32G"));
    assert!(
        !settings.daemon_scope,
        "an empty variable leaves the config's off"
    );
    assert_eq!(settings.swap_max, "512M");
}

/// `none` turns the memory cap off (no scope for an engine) and lifts the swap limit.
#[test]
fn test_none_turns_the_memory_cap_off_and_lifts_the_swap_limit() {
    let settings = Settings::resolve(&says("", "none", "none"), &env(&[])).unwrap();
    assert_eq!(settings.memory_max, None);
    assert_eq!(settings.swap_max, "infinity");
}

/// A word that is no size or no switch is refused naming where it came from: the variable when the environment said it, else the config key.
#[test]
fn test_a_bad_word_is_named_with_its_source() {
    let from_env = Settings::resolve(
        &says("", "", ""),
        &env(&[(ENGINE_MEMORY_MAX_VARIABLE, "lots")]),
    );
    let bad = from_env.unwrap_err();
    assert_eq!(bad.source, ENGINE_MEMORY_MAX_VARIABLE);
    assert_eq!(bad.value, "lots");
    assert!(
        bad.english().contains("CTXLOOM_ENGINE_MEMORY_MAX"),
        "{}",
        bad.english()
    );
    let from_config = Settings::resolve(&says("maybe", "", ""), &env(&[])).unwrap_err();
    assert_eq!(from_config.source, "daemon.scope");
    assert_eq!(from_config.code(), "scope-systemd-bad-setting");
    for word in ["8GB", "G", "-1", "8 G", "1.5G"] {
        assert!(!is_size(word), "{word} is no size");
    }
    for word in ["8", "8G", "512M", "2T"] {
        assert!(is_size(word), "{word} is a size");
    }
}

/// The settings handed on as environment read back as the same settings, so a runner told them by the daemon caps as the daemon would.
#[test]
fn test_settings_handed_on_as_environment_read_back_the_same() {
    for settings in [
        Settings::default(),
        Settings {
            daemon_scope: false,
            memory_max: None,
            swap_max: "infinity".to_string(),
        },
        Settings {
            daemon_scope: true,
            memory_max: Some("12G".to_string()),
            swap_max: "0".to_string(),
        },
    ] {
        let pairs = settings.env_pairs();
        let handed = env(&pairs
            .iter()
            .map(|(n, v)| (*n, v.as_str()))
            .collect::<Vec<_>>());
        assert_eq!(
            Settings::resolve(&ConfigSays::default(), &handed).unwrap(),
            settings
        );
    }
}
