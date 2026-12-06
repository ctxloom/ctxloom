use super::*;

#[test]
fn test_a_shipped_companion_is_its_own_program_and_any_other_is_prefixed() {
    assert_eq!(program("ltk"), "ltk");
    assert_eq!(program("taskloom"), "taskloom");
    assert_eq!(program("reprise"), "reprise");
    assert_eq!(program("acme"), "ctxloom-companion-acme");
    assert_eq!(program("ltk2"), "ctxloom-companion-ltk2");
}

#[test]
fn test_a_state_is_its_word_and_anything_but_disabled_is_enabled() {
    assert_eq!(State::Enabled.word(), "enabled");
    assert_eq!(State::Disabled.word(), "disabled");
    assert_eq!(State::of("disabled"), State::Disabled);
    assert_eq!(State::of("enabled"), State::Enabled);
    assert_eq!(State::of(""), State::Enabled);
    assert_eq!(State::default(), State::Enabled);
    assert_eq!(STATE_WORDS, ["enabled", "disabled"]);
}

fn names(rust: bool) -> Vec<&'static str> {
    known(rust).iter().map(|known| known.name).collect()
}

#[test]
fn test_every_shipped_companion_is_known_in_the_order_init_offers_them() {
    assert_eq!(names(false), SHIPPED);
}

#[test]
fn test_local_pins_is_known_only_to_a_rust_project_and_after_the_shipped() {
    assert_eq!(names(true), ["ltk", "taskloom", "reprise", LOCAL_PINS]);
    assert!(!names(false).contains(&LOCAL_PINS));
}

#[test]
fn test_local_pins_is_the_program_ctxloom_companion_local_pins() {
    assert_eq!(program(LOCAL_PINS), "ctxloom-companion-local-pins");
}

#[test]
fn test_a_rust_project_is_one_with_a_cargo_toml_at_its_root() {
    assert_eq!(RUST_MARKER, "Cargo.toml");
}

#[test]
fn test_each_known_companion_says_how_it_is_installed() {
    for known in known(true) {
        assert!(!known.install.is_empty(), "{}", known.name);
    }
    let install = |name: &str| {
        known(true)
            .into_iter()
            .find(|k| k.name == name)
            .unwrap()
            .install
    };
    assert_eq!(
        install(LOCAL_PINS),
        "cargo install --git https://github.com/benjaminabbitt/cargo-local-pins --locked"
    );
    assert_eq!(install("reprise"), "brew install ctxloom/tap/reprise");
    assert_eq!(
        install("ltk"),
        "cargo install --git https://github.com/ctxloom/llm-tool-killer --locked ltk"
    );
    assert_eq!(
        install("taskloom"),
        "cargo install --git https://github.com/ctxloom/taskloom --locked taskloom"
    );
}
