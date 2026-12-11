//! `config set`: one key, schema-checked, its section rewritten.

use ctxloom_ports::Scope;

use crate::fakes::{plain, Setup, CONFIG};

fn world() -> (crate::Library, std::sync::Arc<crate::fakes::Mem>) {
    Setup {
        layers: &[CONFIG],
        ..Setup::default()
    }
    .fixture()
}

/// `config set` writes the key into the project layer and keeps the rest of the file.
#[test]
fn test_a_key_is_set_in_the_projects_layer_and_the_rest_kept() {
    let (library, mem) = world();
    let set = library
        .config_set(&plain(), "editor.command", "vim", false)
        .result
        .unwrap();
    assert_eq!(set.scope, Scope::Project);
    let text = mem.config(Scope::Project).unwrap();
    assert!(text.contains("editor:\n  command: vim"), "{text}");
    assert!(
        text.contains("schema_version: 11"),
        "the rest is kept: {text}"
    );
}

/// `config set --home` writes into the home layer instead of the project's.
#[test]
fn test_home_sets_the_homes_layer() {
    let (library, mem) = world();
    library
        .config_set(&plain(), "config.premised", "always", true)
        .result
        .unwrap();
    let text = mem.config(Scope::Home).unwrap();
    assert!(text.contains("premised: always"), "{text}");
}

/// An unknown key, a value the schema refuses or an empty path segment is refused and the config is untouched.
#[test]
fn test_an_unknown_key_or_a_value_the_schema_refuses_writes_nothing() {
    let (library, mem) = world();
    let before = mem.config(Scope::Project);
    let unknown = library.config_set(&plain(), "engines.claude-code.model", "opus", false);
    let error = format!("{:?}", unknown.result.err().unwrap());
    assert!(error.contains("ConfigBreaks"), "{error}");
    let refused = library.config_set(&plain(), "config.premised", "sometimes", false);
    assert!(refused.result.is_err());
    let empty = library.config_set(&plain(), "editor..command", "vim", false);
    assert!(empty.result.is_err());
    assert_eq!(mem.config(Scope::Project), before);
}

/// S3 (design r11 4.6, F4): a home-only key is never written to the project
/// layer, and never to the home layer by a command that did not say `--home`.
#[test]
fn a_home_only_key_without_home_from_a_project_is_refused_with_the_coded_error() {
    use coded_diagnostic::Diagnostic as _;
    let (library, mem) = world();
    let before = mem.config(Scope::Project);
    let refused = library
        .config_set(&plain(), "isolation.wsl_distro", "Ubuntu", false)
        .result
        .expect_err("refused");
    assert_eq!(
        refused.code(),
        "library-config-home-only-key-in-project-layer"
    );
    assert_eq!(mem.config(Scope::Project), before);
    assert_eq!(
        mem.config(Scope::Home),
        None,
        "no silent write to the home layer"
    );
}

/// A home-only key set with `--home` goes to the home layer and the advice about it is said as a notice.
#[test]
fn a_home_only_key_with_home_is_written_to_the_home_layer_with_its_advice() {
    let (library, mem) = world();
    let outcome = library.config_set(&plain(), "isolation.wsl_distro", "Ubuntu", true);
    assert!(
        outcome
            .notices
            .iter()
            .any(|n| n.to_string().contains("wsl_distro")),
        "the advice is said as a notice"
    );
    let set = outcome.result.unwrap();
    assert_eq!(set.scope, Scope::Home);
    assert!(mem
        .config(Scope::Home)
        .unwrap()
        .contains("wsl_distro: Ubuntu"));
    assert!(set.advice.is_some_and(|a| !a.is_empty()));
    let plain_key = library
        .config_set(&plain(), "editor.command", "vim", false)
        .result
        .unwrap();
    assert_eq!(plain_key.advice, None);
}

/// A map list such as `isolation.projects.<p>.maps` cannot be set one value at a time and is refused.
#[test]
fn a_map_list_cannot_be_set_by_config_set() {
    let (library, _mem) = world();
    let refused = library.config_set(&plain(), "isolation.projects.p.maps", "x", true);
    assert!(refused.result.is_err());
}
