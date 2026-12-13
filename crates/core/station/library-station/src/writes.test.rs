//! A planned write shaped into its one step, its command named by git's
//! ids, and what it left read back.

use ctxloom_ports::{Base, Change, Put, Scope};
use library_application::write::recording::Planned;
use library_tree::{DirtyPath, Evidence, LibraryTreeRejection};

use super::{
    content_for, expected, expected_step, intent_of, left_by, operation, operation_of, shape,
    Intended, Lands, Shape,
};
use crate::fakes::Tree;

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
        oid: library_tree::content_id(text.as_bytes()),
    }
}

/// A plan with no changes shapes into no step at all.
#[test]
fn test_nothing_planned_is_no_step() {
    assert_eq!(shape(Vec::new()), Ok(None));
    let empty = Planned::Changed {
        bundle: "demo".to_string(),
        changes: Vec::new(),
        bases: Vec::new(),
    };
    assert_eq!(shape(vec![empty]), Ok(None));
}

/// A new bundle is one new directory of its files in the content tree.
#[test]
fn test_a_new_bundle_is_one_new_directory_of_its_files() {
    let planned = Planned::NewBundle {
        bundle: "notes".to_string(),
        files: vec![put("bundle.yaml", "v: 1\n")],
    };
    let shaped = shape(vec![planned]).unwrap().unwrap();
    assert_eq!(shaped.lands, Lands::Content);
    assert_eq!(
        shaped.shape,
        Shape::Create {
            path: "content/bundles/v2/notes".to_string(),
            files: vec![put("bundle.yaml", "v: 1\n")],
        }
    );
}

/// A config layer is its config file replaced in its own tree, written over the text the use case read.
#[test]
fn test_a_layer_is_its_config_file_replaced_in_its_tree() {
    let planned = Planned::Layer {
        scope: Scope::Home,
        text: "a: 1\n".to_string(),
        base_oid: "read".to_string(),
    };
    let shaped = shape(vec![planned]).unwrap().unwrap();
    assert_eq!(shaped.lands, Lands::Layer(Scope::Home));
    assert_eq!(shaped.shape.path(), "config.yaml");
    // Written over the text the use case read.
    assert!(matches!(
        &shaped.shape,
        Shape::Replace { base_oid, .. } if base_oid == "read"
    ));
}

/// A scaffold file below the tree's .ctxloom is that one file replaced in the content tree; several at once are more than one change per call and refused.
#[test]
fn test_a_scaffold_file_is_that_file_replaced_in_the_content_tree() {
    let one = Planned::TreeFiles {
        files: vec![put(".gitignore", "/cache\n")],
        bases: vec![base(".gitignore", "old")],
    };
    let shaped = shape(vec![one]).unwrap().unwrap();
    assert_eq!(shaped.lands, Lands::Content);
    assert_eq!(
        shaped.shape,
        Shape::Replace {
            path: ".gitignore".to_string(),
            bytes: b"/cache\n".to_vec(),
            executable: false,
            base_oid: library_tree::content_id(b"old"),
        }
    );
    let several = Planned::TreeFiles {
        files: vec![put(".gitignore", "a"), put("remotes.yaml", "b")],
        bases: Vec::new(),
    };
    assert!(matches!(
        shape(vec![several]),
        Err(LibraryTreeRejection::OneChangePerCall { paths }) if paths == [".gitignore", "remotes.yaml"]
    ));
}

/// A tree written whole where there was none, as in a first init, is one new directory at the tree's root.
#[test]
fn test_a_new_tree_is_one_new_directory_at_the_trees_root() {
    let files = vec![put("config.yaml", "a"), put("remotes.yaml", "b")];
    let shaped = shape(vec![Planned::NewTree {
        files: files.clone(),
    }])
    .unwrap()
    .unwrap();
    assert_eq!(shaped.lands, Lands::Content);
    assert_eq!(
        shaped.shape,
        Shape::Create {
            path: String::new(),
            files
        }
    );
}

/// A create at the tree's root expects each file at its own path with no leading separator, leaving out the tree's private state.
#[test]
fn test_a_root_create_expects_each_file_at_its_own_path() {
    let root = Shape::Create {
        path: String::new(),
        files: vec![put("config.yaml", "a"), put("state/checkout", "c\n")],
    };
    let Intended::Create(create) = intent_of("t", "init", &root, evidence(), "r") else {
        panic!()
    };
    let step = library_tree::Step {
        create: Some(create),
        replace: None,
        trash: None,
        r#move: None,
        purge: None,
    };
    assert_eq!(
        expected_step(&step, Some(&root)),
        [DirtyPath {
            path: "config.yaml".to_string(),
            oid: library_tree::content_id(b"a"),
        }]
    );
}

/// One file written is a replace step and one file taken away is a trash step, each at its path in the bundle with the content id it was read as.
#[test]
fn test_one_file_written_or_taken_away_is_that_one_step() {
    let write = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![Change::Write(put("fragments/rules.md", "be kind"))],
        bases: vec![base("fragments/rules.md", "be rude")],
    };
    assert_eq!(
        shape(vec![write]).unwrap().unwrap().shape,
        Shape::Replace {
            path: "content/bundles/v2/demo/fragments/rules.md".to_string(),
            bytes: b"be kind".to_vec(),
            executable: false,
            base_oid: library_tree::content_id(b"be rude"),
        }
    );
    let gone = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![Change::Remove {
            path: "fragments/rules.md".to_string(),
        }],
        bases: vec![
            base("bundle.yaml", "y"),
            base("fragments/rules.md", "be rude"),
        ],
    };
    assert_eq!(
        shape(vec![gone]).unwrap().unwrap().shape,
        Shape::Trash {
            path: "content/bundles/v2/demo/fragments/rules.md".to_string(),
            bases: vec![base(
                "content/bundles/v2/demo/fragments/rules.md",
                "be rude"
            )],
        }
    );
}

/// A bundle taken away is one trash of its directory listing each of its files as the plan read them.
#[test]
fn test_a_bundle_taken_away_lists_its_files() {
    let gone = Planned::BundleGone {
        bundle: "demo".to_string(),
        bases: vec![base("bundle.yaml", "y")],
    };
    assert_eq!(
        shape(vec![gone]).unwrap().unwrap().shape,
        Shape::Trash {
            path: "content/bundles/v2/demo".to_string(),
            bases: vec![base("content/bundles/v2/demo/bundle.yaml", "y")],
        }
    );
}

/// Several files into a directory that does not exist are one new directory, but the same files into an existing one are more than one change and refused.
#[test]
fn test_several_files_into_a_directory_nobody_has_are_one_new_directory() {
    let skill = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![
            Change::Write(put("skills/review/SKILL.md", "s")),
            Change::Write(put("skills/review/.meta.yaml", "m")),
        ],
        bases: Vec::new(),
    };
    assert_eq!(
        shape(vec![skill.clone()]).unwrap().unwrap().shape,
        Shape::Create {
            path: "content/bundles/v2/demo/skills/review".to_string(),
            files: vec![put("SKILL.md", "s"), put(".meta.yaml", "m"),],
        }
    );
    let Planned::Changed {
        bundle, changes, ..
    } = skill
    else {
        panic!()
    };
    let there = Planned::Changed {
        bundle,
        changes,
        bases: vec![base("skills/review/SKILL.md", "s")],
    };
    assert_eq!(
        shape(vec![there]),
        Err(LibraryTreeRejection::OneChangePerCall {
            paths: vec![
                "skills/review/SKILL.md".to_string(),
                "skills/review/.meta.yaml".to_string()
            ]
        })
    );
}

/// Two files of an existing bundle, or two different writes in one plan, are more than one change per call and refused.
#[test]
fn test_two_files_of_an_existing_bundle_are_one_change_per_call() {
    let two = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![
            Change::Write(put("fragments/a.md", "a")),
            Change::Write(put("bundle.yaml", "y")),
        ],
        bases: Vec::new(),
    };
    assert_eq!(
        shape(vec![two]),
        Err(LibraryTreeRejection::OneChangePerCall {
            paths: vec!["fragments/a.md".to_string(), "bundle.yaml".to_string()]
        })
    );
    let two_writes = vec![
        Planned::Layer {
            scope: Scope::Home,
            text: String::new(),
            base_oid: String::new(),
        },
        Planned::BundleGone {
            bundle: "demo".to_string(),
            bases: Vec::new(),
        },
    ];
    assert!(matches!(
        shape(two_writes),
        Err(LibraryTreeRejection::OneChangePerCall { .. })
    ));
}

fn evidence() -> Evidence {
    Evidence {
        tree_reads: true,
        plan_rejection: None,
        builtin: false,
        writer: String::new(),
    }
}

/// A write's intent names the content ids of what it writes, and what it expects to find afterwards, based on the file the plan read.
#[test]
fn test_an_intent_names_the_content_ids_of_what_it_writes() {
    let create = Shape::Create {
        path: "content/bundles/v2/notes".to_string(),
        files: vec![put("bundle.yaml", "v")],
    };
    let intended = intent_of("t", "bundle create", &create, evidence(), "r");
    let Intended::Create(command) = &intended else {
        panic!("{intended:?}")
    };
    assert_eq!(command.verb, "bundle create");
    assert_eq!(
        command.entries,
        vec![DirtyPath {
            path: "bundle.yaml".to_string(),
            oid: library_tree::content_id(b"v"),
        }]
    );
    assert_eq!(
        expected(&intended, &create),
        vec![DirtyPath {
            path: "content/bundles/v2/notes/bundle.yaml".to_string(),
            oid: library_tree::content_id(b"v"),
        }]
    );
    let replace = Shape::Replace {
        path: "config.yaml".to_string(),
        bytes: b"a".to_vec(),
        executable: false,
        base_oid: "read".to_string(),
    };
    let Intended::Replace(command) = intent_of("t", "config set", &replace, evidence(), "r") else {
        panic!()
    };
    assert_eq!(command.base_oid, "read", "based on what the plan read");
    assert_eq!(command.new_oid, library_tree::content_id(b"a"));
}

/// A trash expects each of its files gone, and a file still present afterwards is read back with its id so the record is truthful.
#[test]
fn test_a_trash_expects_each_of_its_files_gone_and_what_is_left_is_read_back() {
    let git = Tree::default().file("content/bundles/v2/demo/kept.md", "k");
    let trash = Shape::Trash {
        path: "content/bundles/v2/demo".to_string(),
        bases: vec![
            base("content/bundles/v2/demo/bundle.yaml", "y"),
            base("content/bundles/v2/demo/kept.md", "k"),
        ],
    };
    let intended = intent_of("t", "bundle remove", &trash, evidence(), "r");
    let paths = expected(&intended, &trash);
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|p| p.oid.is_empty()));
    let left = left_by(&git, "/d", &paths).unwrap();
    assert_eq!(left[0].oid, "");
    assert_eq!(left[1].oid, "k", "a file still there is read back");
}

/// A write's command book carries its request id as the command id and the tree as its cover, and a step-done fact carries its own external id.
#[test]
fn test_a_writes_book_carries_its_request_id_as_the_command_id() {
    use angzarr_embedded::v1::command_page::Body;
    let tree = library_tree::TreeName::home("brisk-copper-moth").unwrap();
    let replace = Shape::Replace {
        path: "config.yaml".to_string(),
        bytes: b"a".to_vec(),
        executable: false,
        base_oid: String::new(),
    };
    let intended = intent_of("t", "config set", &replace, evidence(), "r");
    let id = [7u8; 16];
    let book = super::command_book(&tree, &intended, id);
    let page = book.page.unwrap();
    assert_eq!(
        page.command_id,
        Some(angzarr_embedded::v1::Uuid::from_bytes(id))
    );
    let Some(Body::Command(command)) = page.body else {
        panic!()
    };
    assert!(command.payload.unwrap().type_url.ends_with("ReplaceFile"));
    assert_eq!(book.cover.unwrap().root, Some(tree.root()));
    let fact = library_tree::RecordStepDone {
        request_id: "r".to_string(),
        step: 0,
        observed: Vec::new(),
        commit: String::new(),
        revision_failed: String::new(),
    };
    let book = super::step_book(&tree, &fact, "done:r:0");
    let Some(Body::Fact(fact)) = book.page.unwrap().body else {
        panic!()
    };
    assert_eq!(fact.origin.unwrap().external_id, "done:r:0");
}

/// Each step is made by the one atomic operation of its kind, replace, create, trash or purge, at the step's path below its tree; a sequence is no single operation.
#[test]
fn test_each_step_is_made_by_the_atomic_operation_of_its_kind() {
    use ctxloom_ports::Operation;
    let replace = Shape::Replace {
        path: "config.yaml".to_string(),
        bytes: b"a: 1\n".to_vec(),
        executable: false,
        base_oid: "read".to_string(),
    };
    assert_eq!(
        operation(&replace),
        Some(Operation::Replace {
            put: put("config.yaml", "a: 1\n"),
            base_oid: "read".to_string(),
            new_oid: library_tree::content_id(b"a: 1\n"),
        })
    );
    let create = Shape::Create {
        path: "content/bundles/v2/notes".to_string(),
        files: vec![put("bundle.yaml", "v")],
    };
    assert_eq!(
        operation(&create),
        Some(Operation::CreateDir {
            path: "content/bundles/v2/notes".to_string(),
            files: vec![put("bundle.yaml", "v")],
        })
    );
    let trash = Shape::Trash {
        path: "content/bundles/v2/demo".to_string(),
        bases: vec![base("content/bundles/v2/demo/bundle.yaml", "y")],
    };
    assert_eq!(
        operation(&trash),
        Some(Operation::Trash {
            path: "content/bundles/v2/demo".to_string(),
            bases: Some(vec![base("content/bundles/v2/demo/bundle.yaml", "y")]),
        })
    );
    assert_eq!(operation(&Shape::Purge), Some(Operation::Purge));
    assert_eq!(operation(&Shape::Sequence(vec![Shape::Purge])), None);
}

/// A file the use case wrote executable stays executable, whether written whole or into a new directory.
#[test]
fn test_an_executable_file_stays_executable_in_its_operation() {
    use ctxloom_ports::Operation;
    let run = Put {
        executable: true,
        ..put("skills/review/scripts/run.sh", "#!/bin/sh\n")
    };
    let write = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![Change::Write(run.clone())],
        bases: Vec::new(),
    };
    let shaped = shape(vec![write]).unwrap().unwrap();
    let Some(Operation::Replace { put: made, .. }) = operation(&shaped.shape) else {
        panic!("{shaped:?}")
    };
    assert!(made.executable);
    let new = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![
            Change::Write(put("skills/review/SKILL.md", "s")),
            Change::Write(run),
        ],
        bases: Vec::new(),
    };
    let shaped = shape(vec![new]).unwrap().unwrap();
    let Some(Operation::CreateDir { files, .. }) = operation(&shaped.shape) else {
        panic!("{shaped:?}")
    };
    assert_eq!(
        files
            .iter()
            .map(|f| (f.path.as_str(), f.executable))
            .collect::<Vec<_>>(),
        vec![("SKILL.md", false), ("scripts/run.sh", true)]
    );
}

/// A lone removal's trash is kept for a retention period, then purged by the daemon, so it can be undone.
#[test]
fn test_a_lone_removal_is_kept_in_the_trash() {
    let trash = Shape::Trash {
        path: "content/bundles/v2/demo".to_string(),
        bases: vec![base("content/bundles/v2/demo/bundle.yaml", "y")],
    };
    let Intended::Trash(command) = intent_of("t", "bundle remove", &trash, evidence(), "r") else {
        panic!("not a trash")
    };
    assert!(command.keep);
    assert_eq!(
        command.bases,
        vec![DirtyPath {
            path: "content/bundles/v2/demo/bundle.yaml".to_string(),
            oid: library_tree::content_id(b"y"),
        }],
        "the files the plan read, each at its id"
    );
}

/// The files of the bundle `demo` as the plan read them, below it.
fn demo_files() -> Vec<Base> {
    vec![base("bundle.yaml", "y"), base("fragments/old.md", "o")]
}

/// A forced import's plan: the old bundle gone, a new one of every file.
fn forced_import() -> Vec<Planned> {
    vec![
        Planned::BundleGone {
            bundle: "demo".to_string(),
            bases: demo_files(),
        },
        Planned::NewBundle {
            bundle: "demo".to_string(),
            files: vec![put("bundle.yaml", "v: 2\n")],
        },
    ]
}

/// A bundle taken away and made anew in one plan is the sequence of trashing the old tree, creating the new one and purging the trash slot; a bundle gone and another made is still two changes, refused.
#[test]
fn test_a_bundle_replaced_whole_is_the_sequence_trash_create_purge() {
    let shaped = shape(forced_import()).unwrap().unwrap();
    assert_eq!(shaped.lands, Lands::Content);
    assert_eq!(
        shaped.shape,
        Shape::Sequence(vec![
            Shape::Trash {
                path: "content/bundles/v2/demo".to_string(),
                bases: vec![
                    base("content/bundles/v2/demo/bundle.yaml", "y"),
                    base("content/bundles/v2/demo/fragments/old.md", "o"),
                ],
            },
            Shape::Create {
                path: "content/bundles/v2/demo".to_string(),
                files: vec![put("bundle.yaml", "v: 2\n")],
            },
            Shape::Purge,
        ])
    );
    assert_eq!(shaped.shape.path(), "content/bundles/v2/demo");
    // A bundle gone and ANOTHER made is two changes, refused as ever.
    let two = vec![
        Planned::BundleGone {
            bundle: "demo".to_string(),
            bases: Vec::new(),
        },
        Planned::NewBundle {
            bundle: "notes".to_string(),
            files: vec![put("bundle.yaml", "v")],
        },
    ];
    assert!(matches!(
        shape(two),
        Err(LibraryTreeRejection::OneChangePerCall { .. })
    ));
}

/// A sequence's intent lists its steps in order, with its own trash not kept, its last step the purge, and its first path judged on the token the caller saw; each step records what it leaves.
#[test]
fn test_a_sequences_intent_lists_its_steps_its_trash_its_own() {
    let shaped = shape(forced_import()).unwrap().unwrap();
    let intended = intent_of("t", "bundle import", &shaped.shape, evidence(), "r-1");
    let Intended::Sequence(command) = &intended else {
        panic!("{intended:?}")
    };
    assert_eq!(command.verb, "bundle import");
    let [trash, create, purge] = &command.steps[..] else {
        panic!("{:?}", command.steps)
    };
    let trash = trash.trash.as_ref().expect("a trash first");
    assert_eq!(
        (trash.path.as_str(), trash.keep, trash.bases.len()),
        ("content/bundles/v2/demo", false, 2)
    );
    let create = create.create.as_ref().expect("a create second");
    assert_eq!(
        create.entries,
        vec![DirtyPath {
            path: "bundle.yaml".to_string(),
            oid: library_tree::content_id(b"v: 2\n"),
        }]
    );
    assert_eq!(
        purge.purge.as_ref().map(|p| p.request_id.as_str()),
        Some("r-1")
    );
    // What each step leaves: the old files gone, the new one's id, nothing.
    let Shape::Sequence(shapes) = &shaped.shape else {
        panic!()
    };
    let left: Vec<Vec<DirtyPath>> = command
        .steps
        .iter()
        .zip(shapes)
        .map(|(step, shape)| expected_step(step, Some(shape)))
        .collect();
    assert_eq!(
        left[0],
        vec![
            DirtyPath {
                path: "content/bundles/v2/demo/bundle.yaml".to_string(),
                oid: String::new(),
            },
            DirtyPath {
                path: "content/bundles/v2/demo/fragments/old.md".to_string(),
                oid: String::new(),
            },
        ]
    );
    assert_eq!(left[1][0].path, "content/bundles/v2/demo/bundle.yaml");
    assert!(left[2].is_empty(), "a purge leaves nothing in the library");
    // A trash step resumed with no shape expects its path alone gone.
    assert_eq!(
        expected_step(&command.steps[0], None),
        vec![DirtyPath {
            path: "content/bundles/v2/demo".to_string(),
            oid: String::new(),
        }]
    );
    let book = super::command_book(
        &library_tree::TreeName::home("brisk-copper-moth").unwrap(),
        &intended,
        [1; 16],
    );
    let Some(angzarr_embedded::v1::command_page::Body::Command(sent)) = book.page.unwrap().body
    else {
        panic!()
    };
    assert!(sent.payload.unwrap().type_url.ends_with("RunSequence"));
}

/// A resumed sequence takes the content a step writes from the re-plan's step of the same kind at the same path, and none when the re-plan has none there.
#[test]
fn test_a_resumed_step_takes_its_content_from_the_replans_step_at_its_path() {
    let shaped = shape(forced_import()).unwrap().unwrap();
    let Intended::Sequence(command) =
        intent_of("t", "bundle import", &shaped.shape, evidence(), "r-1")
    else {
        panic!()
    };
    // Re-planned after the trash: the bundle is gone, so the plan is a new
    // directory alone.
    let replanned = Shape::Create {
        path: "content/bundles/v2/demo".to_string(),
        files: vec![put("bundle.yaml", "v: 2\n")],
    };
    assert_eq!(content_for(&command.steps[1], &replanned), Some(&replanned));
    assert_eq!(content_for(&command.steps[0], &replanned), None);
    // Re-planned before the trash, each step finds its own, a trash's with
    // its files.
    let [trash, create, _] = &shaped.shape.steps()[..] else {
        panic!()
    };
    assert_eq!(content_for(&command.steps[0], &shaped.shape), Some(*trash));
    assert_eq!(content_for(&command.steps[1], &shaped.shape), Some(*create));
    assert_eq!(content_for(&command.steps[2], &replanned), None);
    let elsewhere = Shape::Create {
        path: "content/bundles/v2/other".to_string(),
        files: Vec::new(),
    };
    assert_eq!(content_for(&command.steps[1], &elsewhere), None);
}

/// A recorded step is made from its own path for a trash, move or purge, and from the plan's content for a file or a new directory; without that content it cannot be made.
#[test]
fn test_a_recorded_step_is_made_with_the_plans_content() {
    use ctxloom_ports::Operation;
    let shaped = shape(forced_import()).unwrap().unwrap();
    let Intended::Sequence(command) =
        intent_of("t", "bundle import", &shaped.shape, evidence(), "r-1")
    else {
        panic!()
    };
    assert_eq!(
        operation_of(&command.steps[0], None),
        Some(Operation::Trash {
            path: "content/bundles/v2/demo".to_string(),
            bases: Some(vec![
                base("content/bundles/v2/demo/bundle.yaml", "y"),
                base("content/bundles/v2/demo/fragments/old.md", "o"),
            ]),
        })
    );
    assert_eq!(
        operation_of(&command.steps[2], None),
        Some(Operation::Purge)
    );
    assert_eq!(operation_of(&command.steps[1], None), None);
    let create = content_for(&command.steps[1], &shaped.shape);
    assert_eq!(
        operation_of(&command.steps[1], create),
        Some(Operation::CreateDir {
            path: "content/bundles/v2/demo".to_string(),
            files: vec![put("bundle.yaml", "v: 2\n")],
        })
    );
}

/// A sequence that does not end by purging its own slot, such as clean, keeps each trash for the retention period.
#[test]
fn test_a_sequence_with_no_purge_keeps_its_trash() {
    let clean = Shape::Sequence(vec![
        Shape::Trash {
            path: "cache/repos".to_string(),
            bases: Vec::new(),
        },
        Shape::Trash {
            path: "cache/context".to_string(),
            bases: Vec::new(),
        },
    ]);
    let Intended::Sequence(command) = intent_of("t", "clean", &clean, evidence(), "r") else {
        panic!()
    };
    assert!(command
        .steps
        .iter()
        .all(|step| step.trash.as_ref().is_some_and(|t| t.keep)));
}

/// A step on a path outside the library's pathspec, such as cache, sessions or state, expects nothing the record follows, since git never sees it.
#[test]
fn test_a_step_outside_the_library_expects_nothing() {
    let cache = Shape::Trash {
        path: "cache/context".to_string(),
        bases: Vec::new(),
    };
    let Intended::Trash(trash) = intent_of("t", "clean", &cache, evidence(), "r") else {
        panic!()
    };
    let step = library_tree::Step {
        trash: Some(trash),
        replace: None,
        create: None,
        r#move: None,
        purge: None,
    };
    assert!(expected_step(&step, Some(&cache)).is_empty());
    for inside in [
        "content/bundles/v2/demo",
        "config.yaml",
        "remotes.yaml",
        "lock.yaml",
    ] {
        assert!(super::in_library(inside), "{inside}");
    }
    for outside in [
        "cache/context",
        "sessions/x",
        "state/trash/r",
        "configs.yaml",
    ] {
        assert!(!super::in_library(outside), "{outside}");
    }
}

/// Several removals of one item, its file and its distilled form, are a sequence of trashes, each kept, rather than one change per call.
#[test]
fn test_several_removals_are_the_sequence_of_their_trashes() {
    let bases = vec![
        base("fragments/rules.md", "r"),
        base("fragments/rules.distilled.md", "d"),
        base("skills/review/SKILL.md", "s"),
        base("bundle.yaml", "y"),
    ];
    let item = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![
            Change::Remove {
                path: "fragments/rules.md".to_string(),
            },
            Change::Remove {
                path: "fragments/rules.distilled.md".to_string(),
            },
        ],
        bases: bases.clone(),
    };
    assert_eq!(
        shape(vec![item]).unwrap().unwrap().shape,
        Shape::Sequence(vec![
            Shape::Trash {
                path: "content/bundles/v2/demo/fragments/rules.md".to_string(),
                bases: vec![base("content/bundles/v2/demo/fragments/rules.md", "r")],
            },
            Shape::Trash {
                path: "content/bundles/v2/demo/fragments/rules.distilled.md".to_string(),
                bases: vec![base(
                    "content/bundles/v2/demo/fragments/rules.distilled.md",
                    "d"
                )],
            },
        ])
    );
    let skill = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![Change::RemoveDir {
            path: "skills/review".to_string(),
        }],
        bases: bases.clone(),
    };
    assert_eq!(
        shape(vec![skill]).unwrap().unwrap().shape,
        Shape::Trash {
            path: "content/bundles/v2/demo/skills/review".to_string(),
            bases: vec![base("content/bundles/v2/demo/skills/review/SKILL.md", "s")],
        }
    );
    // A removal beside a write is still two changes, refused.
    let mixed = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![
            Change::Remove {
                path: "fragments/rules.md".to_string(),
            },
            Change::Write(put("fragments/other.md", "x")),
        ],
        bases,
    };
    assert!(matches!(
        shape(vec![mixed]),
        Err(LibraryTreeRejection::OneChangePerCall { .. })
    ));
}

/// Each step of a sequence is based on its own file's id, so a distilled form's removal never carries the first step's.
#[test]
fn test_a_sequences_steps_each_carry_their_own_bases() {
    let item = Shape::Sequence(vec![
        Shape::Trash {
            path: "content/bundles/v2/demo/fragments/rules.md".to_string(),
            bases: vec![base("content/bundles/v2/demo/fragments/rules.md", "r")],
        },
        Shape::Trash {
            path: "content/bundles/v2/demo/fragments/rules.distilled.md".to_string(),
            bases: vec![base(
                "content/bundles/v2/demo/fragments/rules.distilled.md",
                "d",
            )],
        },
    ]);
    let Intended::Sequence(command) = intent_of("t", "fragment remove", &item, evidence(), "r")
    else {
        panic!()
    };
    let seen: Vec<String> = command
        .steps
        .iter()
        .map(|step| step.trash.as_ref().unwrap().bases[0].oid.clone())
        .collect();
    assert_eq!(
        seen,
        [
            library_tree::content_id(b"r"),
            library_tree::content_id(b"d")
        ]
    );
}

/// A bundle moved into another project is one move out of this tree naming the other tree, expecting only its own files gone, and made by a rename into that tree.
#[test]
fn test_a_bundle_moved_into_another_tree_is_one_move_out_of_this_one() {
    let planned = Planned::MovedInto {
        bundle: "demo".to_string(),
        app_dir: "/other/.ctxloom".to_string(),
        bases: vec![base("bundle.yaml", "y"), base("fragments/a.md", "a")],
    };
    let shaped = shape(vec![planned]).unwrap().unwrap();
    assert_eq!(shaped.lands, Lands::Content);
    let Shape::Move {
        from,
        to,
        into,
        bases,
    } = &shaped.shape
    else {
        panic!("{shaped:?}")
    };
    assert_eq!(from, "content/bundles/v2/demo");
    assert_eq!(to, "content/bundles/v2/demo");
    assert_eq!(into.as_deref(), Some("/other/.ctxloom"));
    assert_eq!(
        operation(&shaped.shape),
        Some(ctxloom_ports::Operation::Move {
            from: from.clone(),
            to: to.clone(),
            into: into.clone(),
            bases: bases.clone(),
        })
    );
    let intended = intent_of("t", "bundle move", &shaped.shape, evidence(), "r");
    let Intended::Move(command) = &intended else {
        panic!("{intended:?}")
    };
    assert_eq!(command.to_tree, "/other/.ctxloom");
    assert_eq!(command.bases.len(), 2, "its files as the plan read them");
    let paths: Vec<String> = expected(&intended, &shaped.shape)
        .into_iter()
        .map(|p| p.path)
        .collect();
    assert_eq!(
        paths,
        [
            "content/bundles/v2/demo/bundle.yaml",
            "content/bundles/v2/demo/fragments/a.md"
        ]
    );
    let step = intended.step("");
    assert_eq!(
        operation_of(&step, None),
        Some(ctxloom_ports::Operation::Move {
            from: from.clone(),
            to: to.clone(),
            into: into.clone(),
            bases: bases.clone(),
        })
    );
}

/// Removals of two different items at once are two changes and refused, each named, while one item's file and distilled form stay one change.
#[test]
fn test_two_items_removed_together_are_two_changes_refused() {
    let two = Planned::Changed {
        bundle: "demo".to_string(),
        changes: vec![
            Change::Remove {
                path: "fragments/example.md".to_string(),
            },
            Change::Remove {
                path: "fragments/example.distilled.md".to_string(),
            },
            Change::Remove {
                path: "prompts/example.md".to_string(),
            },
        ],
        bases: Vec::new(),
    };
    let Err(LibraryTreeRejection::OneChangePerCall { paths }) = shape(vec![two]) else {
        panic!("two items' removals were let through");
    };
    assert!(
        paths.contains(&"fragments/example.md".to_string()),
        "{paths:?}"
    );
    assert!(
        paths.contains(&"prompts/example.md".to_string()),
        "{paths:?}"
    );
}
