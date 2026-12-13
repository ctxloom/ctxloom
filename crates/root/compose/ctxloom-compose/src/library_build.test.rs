use super::{advising_engines, hook_losses, words, words_catalog};

/// The compose catalog sources merge into one catalog; no source repeats another's message.
#[test]
fn test_the_compose_catalog_sources_build_into_one_catalog() {
    presentation::Catalog::en_us(&crate::catalog_sources())
        .expect("no source repeats a message of another");
}

/// The library words catalog builds; if it did not, every diagnostic would fall back to code and args.
#[test]
fn test_the_library_words_catalog_builds() {
    if let Err(e) = words_catalog() {
        panic!("the library words catalog does not build, so every diagnostic falls back to code and args: {e:?}");
    }
}

/// Every library diagnostic sample renders in English rather than falling back to its code and args.
#[test]
fn test_a_library_diagnostic_is_said_in_english_not_by_code_and_args() {
    let say = words();
    for sample in library_application::diagnostic_samples() {
        assert_ne!(
            say(sample.as_ref()),
            sample.to_string(),
            "{} fell back to code and args",
            sample.code()
        );
    }
}

/// The engines a run's plan is advised by are the real ones it can drive.
#[test]
fn test_the_advising_engines_are_the_real_ones_a_run_drives() {
    let names: Vec<String> = advising_engines()
        .iter()
        .map(|engine| engine.name().to_string())
        .collect();
    assert_eq!(names, ["claude-code", "opencode"]);
}

/// Each composed engine is listed with the hook events it has no native form for; omitting one would claim it carries every hook.
#[test]
fn test_hook_losses_are_listed_by_each_composed_engine() {
    let losses = hook_losses();
    let composed = crate::compose::engines().names();
    assert_eq!(losses.keys().cloned().collect::<Vec<_>>(), {
        let mut names = composed;
        names.sort();
        names
    });
}

/// The composed engines declare the credential variables their auth setting governs, from their adapters' own credentials, so a project's config cannot hand one on.
#[test]
fn test_the_composed_engines_declare_their_governed_credentials() {
    let declared = super::declared_engines();
    let claude = declared.engine("claude-code").expect("claude is composed");
    assert!(claude
        .governed_env
        .iter()
        .any(|n| n == "ANTHROPIC_AUTH_TOKEN"));
    assert!(claude
        .governed_env
        .iter()
        .any(|n| n == "CLAUDE_CODE_OAUTH_TOKEN"));
}
