//! The materials of a role's loadout: its profiles resolved, its parents that are not there, and fragments put into words.

use crate::fakes::{plain, Setup, ENVELOPE};

const HOUSE: &[(&str, &str)] = &[
    ENVELOPE,
    ("fragments/naming.md", "NAMING-BODY {{WHO}}\n"),
    ("fragments/errors.md", "ERRORS-BODY\n"),
];

const PROJECT: &[(&str, &str)] = &[
    ENVELOPE,
    (
        "profiles/base.yaml",
        "bundles: [house]\nvariables:\n  WHO: Alice\n",
    ),
    ("profiles/dev.yaml", "parents: [base, gone]\n"),
];

const AGENT: &str = "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles: [dev]\n    runtime: host\n";

fn library() -> crate::Library {
    Setup {
        bundles: &[("house", HOUSE), ("project", PROJECT)],
        layers: &[AGENT],
        ..Setup::default()
    }
    .library()
}

#[test]
fn a_role_s_profiles_come_resolved_and_a_parent_that_is_not_there_is_named() {
    let got = library()
        .materials(&plain(), "dev")
        .result
        .expect("materials");
    assert_eq!(got.profiles.len(), 1);
    assert_eq!(got.profiles[0].bundles, ["house"]);
    assert_eq!(got.missing_parents, [["gone".to_owned()]]);
    assert!(got.catalog.lookup("ctxloom+local:house").is_ok());
}

#[test]
fn fragments_are_put_into_words_with_the_variables_of_the_profiles_in_the_order_asked() {
    let got = library()
        .materials(&plain(), "dev")
        .result
        .expect("materials");
    let rendered = got.render(&[
        "ctxloom+local:house#fragments/errors".to_owned(),
        "ctxloom+local:house#fragments/naming".to_owned(),
    ]);
    let texts: Vec<&str> = rendered.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["ERRORS-BODY", "NAMING-BODY Alice"]);
}
