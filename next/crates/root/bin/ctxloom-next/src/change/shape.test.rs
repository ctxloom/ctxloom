//! What a use case planned, as the steps that make it.

use ctxloom_ports::{Base, Change, Put, Scope};
use library_application::write::recording::Planned;

use super::*;

fn put(path: &str, text: &str) -> Put {
    Put {
        path: path.to_string(),
        bytes: text.as_bytes().to_vec(),
        executable: false,
    }
}

fn base(path: &str, text: &str) -> Base {
    Base {
        path: path.to_string(),
        oid: content_id(text.as_bytes()),
    }
}

#[test]
fn test_nothing_planned_is_no_change() {
    assert_eq!(shape(Vec::new()), Ok(None));
    assert_eq!(
        shape(vec![Planned::Changed {
            bundle: "house".into(),
            changes: Vec::new(),
            bases: Vec::new()
        }]),
        Ok(None)
    );
}

#[test]
fn test_a_layer_is_one_file_replaced_over_the_id_it_was_read_at() {
    let shaped = shape(vec![Planned::Layer {
        scope: Scope::Home,
        text: "agents: {}\n".into(),
        base_oid: "abc".into(),
    }])
    .unwrap()
    .unwrap();

    assert_eq!(shaped.lands, Lands::Layer(Scope::Home));
    assert_eq!(
        shaped.touches(),
        vec![Touch {
            file: "config.yaml".into(),
            before: "abc".into(),
            after: content_id(b"agents: {}\n"),
        }]
    );
}

#[test]
fn test_a_file_written_in_a_bundle_is_based_on_what_the_plan_read_there() {
    let shaped = shape(vec![Planned::Changed {
        bundle: "house".into(),
        changes: vec![Change::Write(put("fragments/rules.md", "NEW\n"))],
        bases: vec![base("fragments/rules.md", "OLD\n")],
    }])
    .unwrap()
    .unwrap();

    assert_eq!(shaped.lands, Lands::Content);
    assert_eq!(
        shaped.touches(),
        vec![Touch {
            file: "content/bundles/v2/house/fragments/rules.md".into(),
            before: content_id(b"OLD\n"),
            after: content_id(b"NEW\n"),
        }]
    );
}

#[test]
fn test_an_item_and_its_distilled_form_taken_away_are_two_trashes_of_one_change() {
    let shaped = shape(vec![Planned::Changed {
        bundle: "house".into(),
        changes: vec![
            Change::Remove {
                path: "fragments/rules.md".into(),
            },
            Change::Remove {
                path: "fragments/rules.distilled.md".into(),
            },
        ],
        bases: vec![
            base("fragments/rules.md", "A"),
            base("fragments/rules.distilled.md", "B"),
            base("fragments/other.md", "C"),
        ],
    }])
    .unwrap()
    .unwrap();

    assert_eq!(shaped.steps.len(), 2);
    let files: Vec<String> = shaped.touches().into_iter().map(|t| t.file).collect();
    assert_eq!(
        files,
        vec![
            "content/bundles/v2/house/fragments/rules.md",
            "content/bundles/v2/house/fragments/rules.distilled.md"
        ]
    );
    assert!(shaped.touches().iter().all(|t| t.after.is_empty()));
}

#[test]
fn test_two_items_changed_at_once_are_refused_and_name_their_paths() {
    let refused = shape(vec![Planned::Changed {
        bundle: "house".into(),
        changes: vec![
            Change::Write(put("fragments/a.md", "A")),
            Change::Write(put("fragments/b.md", "B")),
        ],
        bases: vec![base("fragments/c.md", "C")],
    }])
    .unwrap_err();

    assert_eq!(
        refused,
        ChangeError::MoreThanOne {
            paths: vec!["fragments/a.md".into(), "fragments/b.md".into()]
        }
    );
}

#[test]
fn test_a_second_planned_write_is_refused() {
    let refused = shape(vec![
        Planned::Layer {
            scope: Scope::Project,
            text: String::new(),
            base_oid: String::new(),
        },
        Planned::BundleGone {
            bundle: "house".into(),
            bases: Vec::new(),
        },
    ])
    .unwrap_err();

    assert!(matches!(refused, ChangeError::MoreThanOne { .. }));
}

#[test]
fn test_a_new_bundle_is_a_directory_made_whole_with_the_ids_of_its_files() {
    let shaped = shape(vec![Planned::NewBundle {
        bundle: "house".into(),
        files: vec![put("bundle.yaml", "X"), put("fragments/a.md", "A")],
    }])
    .unwrap()
    .unwrap();

    let files: Vec<String> = shaped.touches().into_iter().map(|t| t.file).collect();
    assert_eq!(
        files,
        vec![
            "content/bundles/v2/house/bundle.yaml",
            "content/bundles/v2/house/fragments/a.md"
        ]
    );
}

#[test]
fn test_a_file_that_is_taken_away_and_made_again_is_one_touch_from_what_it_was_to_what_it_is() {
    let put = |text: &str| Put {
        path: "a.md".to_string(),
        bytes: text.as_bytes().to_vec(),
        executable: false,
    };
    let shaped = Shaped {
        lands: Lands::Content,
        steps: vec![
            Step::Trash {
                path: "b".to_string(),
                bases: vec![Base {
                    path: "b/a.md".to_string(),
                    oid: content_id(b"old"),
                }],
            },
            Step::Create {
                path: "b".to_string(),
                files: vec![put("new")],
            },
        ],
    };

    let touches = shaped.touches();

    assert_eq!(touches.len(), 1, "{touches:?}");
    assert_eq!(touches[0].before, content_id(b"old"));
    assert_eq!(touches[0].after, content_id(b"new"));
}
