//! A copy of a fragment, a profile and a role.

use super::*;
use crate::change::apply::Quiet;
use crate::change::work::tests::{content_id_of, put, read, rig};

#[test]
fn test_a_fragment_is_copied_byte_for_byte_and_the_original_stays() {
    let rig = rig("change-copy-fragment");

    let made = rig
        .writing(|t| t.to_string(), &Quiet)
        .copy_file(
            ("fragments", "fragments", ".md"),
            "house#fragments/rules",
            "house#fragments/rules-too",
        )
        .unwrap();

    let new = rig
        .app
        .join("content/bundles/v2/house/fragments/rules-too.md");
    assert_eq!(read(&new).as_deref(), Some("RULES-OLD\n"));
    assert_eq!(read(&rig.rules()).as_deref(), Some("RULES-OLD\n"));
    assert_eq!(made.changed.len(), 1);
    assert_eq!(made.changed[0].after, content_id_of(&new));
}

#[test]
fn test_a_copy_does_not_write_over_a_file_that_is_there() {
    let rig = rig("change-copy-exists");
    let there = rig
        .app
        .join("content/bundles/v2/house/fragments/rules-too.md");
    put(&there, "MINE\n");

    let refused = rig
        .writing(|t| t.to_string(), &Quiet)
        .copy_file(
            ("fragments", "fragments", ".md"),
            "house#fragments/rules",
            "house#fragments/rules-too",
        )
        .err()
        .unwrap();

    assert!(matches!(refused, ChangeError::Stale { .. }), "{refused:?}");
    assert_eq!(read(&there).as_deref(), Some("MINE\n"));
}

#[test]
fn test_a_profile_is_copied_into_another_bundle_that_is_there() {
    let rig = rig("change-copy-profile");
    put(
        &rig.app.join("content/bundles/v2/other/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );

    rig.writing(|t| t.to_string(), &Quiet)
        .copy_file(
            ("profiles", "profiles", ".yaml"),
            "house#profiles/writing",
            "other#profiles/writing",
        )
        .unwrap();

    assert_eq!(
        read(
            &rig.app
                .join("content/bundles/v2/other/profiles/writing.yaml")
        )
        .as_deref(),
        Some("bundles: [house]\n")
    );
}

#[test]
fn test_a_copy_into_a_bundle_that_is_not_there_is_refused() {
    let rig = rig("change-copy-no-bundle");

    let refused = rig
        .writing(|t| t.to_string(), &Quiet)
        .copy_file(
            ("fragments", "fragments", ".md"),
            "house#fragments/rules",
            "nowhere#fragments/rules",
        )
        .err()
        .unwrap();

    assert!(
        matches!(refused, ChangeError::Refused { .. }),
        "{refused:?}"
    );
}

#[test]
fn test_a_name_that_is_not_a_reference_is_refused_with_what_it_should_look_like() {
    let rig = rig("change-copy-bad-ref");

    let refused = rig
        .writing(|t| t.to_string(), &Quiet)
        .copy_file(
            ("fragments", "fragments", ".md"),
            "rules",
            "house#fragments/x",
        )
        .err()
        .unwrap();

    assert!(
        matches!(&refused, ChangeError::Refused { why } if why.contains("bundle#fragments/name")),
        "{refused:?}"
    );
}

#[test]
fn test_a_role_is_copied_with_everything_it_says() {
    let rig = rig("change-copy-role");
    put(
        &rig.app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: plan\n",
    );

    let made = rig
        .writing(|t| t.to_string(), &Quiet)
        .copy_role("scribe", "scribe-too", false)
        .unwrap();

    let config = read(&rig.app.join("config.yaml")).unwrap();
    assert_eq!(config.matches("defaultMode: plan").count(), 2, "{config}");
    assert!(config.contains("scribe-too:"), "{config}");
    assert_eq!(made.changed[0].file, "config.yaml");
}

#[test]
fn test_a_role_is_not_copied_over_one_that_is_there_nor_from_one_that_is_not() {
    let rig = rig("change-copy-role-refused");

    let there = rig
        .writing(|t| t.to_string(), &Quiet)
        .copy_role("scribe", "scribe", false)
        .err()
        .unwrap();
    let missing = rig
        .writing(|t| t.to_string(), &Quiet)
        .copy_role("nobody", "other", false)
        .err()
        .unwrap();

    assert!(matches!(there, ChangeError::Refused { .. }), "{there:?}");
    assert!(
        matches!(missing, ChangeError::Refused { .. }),
        "{missing:?}"
    );
}
