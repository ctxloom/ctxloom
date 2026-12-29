//! A removal says first what would go and who uses it, and goes only when told to: by `--yes`, or by the person at a terminal.

use super::*;
use crate::change::apply::Quiet;
use crate::change::work::tests::{put, read, rig, Rig};

/// A bundle `dev` whose profile `dev` names the bundle `house`: what removing `house` leaves unable to start.
fn with_a_user(rig: &Rig) {
    put(
        &rig.app.join("content/bundles/v2/dev/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &rig.app.join("content/bundles/v2/dev/profiles/dev.yaml"),
        "bundles: [house]\n",
    );
}

fn house(rig: &Rig) -> std::path::PathBuf {
    rig.app.join("content/bundles/v2/house")
}

fn remove_bundle(rig: &Rig, yes: bool, ask: Ask<'_>) -> Report {
    run(
        &rig.writing(|t| t.to_string(), &Quiet),
        Command::Bundle(BundleChange::Remove {
            name: "house".to_string(),
            yes,
        }),
        ask,
    )
    .unwrap()
}

#[test]
fn test_a_bundle_in_use_is_not_removed_off_a_terminal_and_the_answer_lists_what_would_go_and_who_uses_it(
) {
    let rig = rig("change-removal-bundle");
    with_a_user(&rig);

    let said = remove_bundle(&rig, false, None);

    assert!(matches!(
        said.refused,
        Some(ChangeError::NotConfirmed { .. })
    ));
    assert!(!said.done);
    let goes = said.would_go.join("\n");
    assert!(
        goes.contains("fragments/rules.md") && goes.contains("fragments/rules.distilled.md"),
        "{goes}"
    );
    assert!(goes.contains("profiles/writing.yaml"), "{goes}");
    assert!(
        said.used_by
            .iter()
            .any(|(kind, name)| kind == "profile" && name.contains("dev")),
        "{:?}",
        said.used_by
    );
    assert!(
        said.text.contains("ctxloom-next bundle remove house --yes"),
        "{}",
        said.text
    );
    assert!(read(&house(&rig).join("fragments/rules.md")).is_some());
}

#[test]
fn test_a_bundle_goes_when_told_to_and_the_profile_that_used_it_is_still_named() {
    let rig = rig("change-removal-bundle-yes");
    with_a_user(&rig);

    let said = remove_bundle(&rig, true, None);

    assert!(said.refused.is_none() && said.done);
    assert!(read(&house(&rig).join("bundle.yaml")).is_none());
    assert!(
        said.used_by.iter().any(|(kind, _)| kind == "profile"),
        "{:?}",
        said.used_by
    );
    assert!(!said.changed.is_empty());
}

#[test]
fn test_the_person_at_a_terminal_is_shown_the_listing_and_her_yes_removes_and_her_no_does_not() {
    let rig = rig("change-removal-terminal");
    with_a_user(&rig);
    let mut shown = String::new();
    let mut no = |question: &str| {
        shown = question.to_string();
        false
    };

    let refused = remove_bundle(&rig, false, Some(&mut no));

    assert!(refused.refused.is_some());
    assert!(
        shown.contains("rules.md")
            && shown.contains("used by profile")
            && shown.ends_with("Go ahead? [y/N] "),
        "{shown}"
    );
    assert!(read(&house(&rig).join("bundle.yaml")).is_some());

    let mut yes = |_: &str| true;
    let done = remove_bundle(&rig, false, Some(&mut yes));
    assert!(done.refused.is_none() && done.done);
    assert!(read(&house(&rig).join("bundle.yaml")).is_none());
}

#[test]
fn test_a_fragment_a_profile_and_a_role_are_listed_before_they_go_too() {
    let rig = rig("change-removal-others");
    let fragment = run(
        &rig.writing(|t| t.to_string(), &Quiet),
        Command::Fragment(FragmentChange::Remove {
            reference: "house#fragments/rules".to_string(),
            yes: false,
        }),
        None,
    )
    .unwrap();
    let profile = run(
        &rig.writing(|t| t.to_string(), &Quiet),
        Command::Profile(ProfileChange::Remove {
            name: "house#profiles/writing".to_string(),
            yes: false,
        }),
        None,
    )
    .unwrap();
    let role = run(
        &rig.writing(|t| t.to_string(), &Quiet),
        Command::Role(RoleChange::Remove {
            name: "scribe".to_string(),
            yes: false,
        }),
        None,
    )
    .unwrap();

    assert_eq!(fragment.would_go.len(), 2, "{:?}", fragment.would_go);
    assert!(
        profile.would_go[0].ends_with("profiles/writing.yaml"),
        "{:?}",
        profile.would_go
    );
    assert!(
        role.would_go[0].ends_with("config.yaml"),
        "{:?}",
        role.would_go
    );
    for refused in [&fragment, &profile, &role] {
        assert!(refused.refused.is_some() && refused.changed.is_empty());
    }
    assert!(read(&rig.rules()).is_some());
    assert!(read(&rig.app.join("config.yaml"))
        .unwrap()
        .contains("scribe"));
}

#[test]
fn test_what_a_report_says_reaches_the_terminal_without_a_sign_that_turns_or_hides_text() {
    let report = Report {
        done: false,
        changed: Vec::new(),
        tree: std::path::PathBuf::from("/tree"),
        notices: vec!["a notice\u{202e}evil".to_owned()],
        result: json!({}),
        text: "this would run:\n  curl \u{202e}moc.live\u{200b}\n".to_owned(),
        would_go: Vec::new(),
        used_by: Vec::new(),
        refused: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());

    print(&report, false, &mut out, &mut err).unwrap();

    let (out, err) = (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    );
    for shown in [&out, &err] {
        assert!(
            !shown.contains('\u{202e}') && !shown.contains('\u{200b}'),
            "{shown:?}"
        );
    }
    assert!(out.contains("curl") && out.contains('\n'), "{out:?}");
}
