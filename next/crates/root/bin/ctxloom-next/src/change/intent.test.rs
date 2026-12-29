//! The intent as it is kept: ids and paths, never a text.

use std::path::Path;
use std::sync::Arc;

use ctxloom_ports::{Base, Put};
use file_system::Fs;
use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn shaped() -> Shaped {
    Shaped {
        lands: Lands::Content,
        steps: vec![
            Step::Replace {
                path: "config.yaml".to_string(),
                bytes: b"SECRET-PLUM".to_vec(),
                executable: false,
                base_oid: content_id(b"old"),
            },
            Step::Trash {
                path: "a.md".to_string(),
                bases: vec![Base {
                    path: "a.md".to_string(),
                    oid: content_id(b"a"),
                }],
            },
            Step::Create {
                path: "b".to_string(),
                files: vec![Put {
                    path: "x.md".to_string(),
                    bytes: b"SECRET-PLUM".to_vec(),
                    executable: false,
                }],
            },
        ],
    }
}

#[test]
fn test_an_intent_is_kept_and_read_back_and_holds_no_text() {
    let dir = TestDir::new("change-intent-keep");
    let tree = dir.path().join(".ctxloom");
    let intent = Intent::of("one", &tree, Lands::Content, &shaped());

    intent.keep(fs().as_ref()).unwrap();

    let kept = fs()
        .read(&tree.join("state/intents/one.json"))
        .map(|b| String::from_utf8(b).unwrap())
        .unwrap();
    assert!(!kept.contains("SECRET-PLUM"), "{kept}");
    let back = Intent::pending(fs().as_ref(), &tree).unwrap().found;
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].id, "one");
    assert_eq!(back[0].touches, intent.touches);
    assert_eq!(back[0].steps[1], intent.steps[1]);

    back[0].drop_it(fs().as_ref());
    assert_eq!(Intent::pending(fs().as_ref(), &tree).unwrap().found, vec![]);
}

#[test]
fn test_an_intent_that_cannot_be_read_is_dropped_and_names_nothing() {
    let dir = TestDir::new("change-intent-garbled");
    let tree = dir.path().join(".ctxloom");
    let path = tree.join("state/intents/bad.json");
    fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs().write_atomic(
        &path,
        b"{not json",
        file_system::Perms::Exact(os::Mode::FILE),
    )
    .unwrap();

    assert_eq!(Intent::pending(fs().as_ref(), &tree).unwrap().found, vec![]);
    assert!(!fs().exists(&path).unwrap());
}

#[test]
fn test_a_link_in_state_is_refused_before_anything_is_looked_at_or_removed() {
    // A cloned project's `state/intents` that is a link to her own folder: nothing there is read as an intent and nothing is removed.
    for linked in ["state", "state/intents"] {
        let dir = TestDir::new("change-intent-link");
        let tree = dir.path().join(".ctxloom");
        let hers = dir.path().join("hers");
        fs().create_dir_all(&hers.join("intents"), os::Mode::DIR)
            .unwrap();
        for name in ["thesis.txt", "intents/key.json"] {
            fs().write_atomic(
                &hers.join(name),
                b"hers",
                file_system::Perms::Exact(os::Mode::FILE),
            )
            .unwrap();
        }
        let at = tree.join(linked);
        fs().create_dir_all(at.parent().unwrap(), os::Mode::DIR)
            .unwrap();
        let target = if linked == "state" {
            hers.clone()
        } else {
            hers.join("intents")
        };
        fs().symlink_dir(&target, &at).unwrap();

        let refused = Intent::pending(fs().as_ref(), &tree);

        assert!(refused.is_err(), "{linked}");
        assert!(fs().exists(&hers.join("thesis.txt")).unwrap(), "{linked}");
        assert!(
            fs().exists(&hers.join("intents/key.json")).unwrap(),
            "{linked}"
        );
    }
}

#[test]
fn test_an_entry_that_is_not_an_intent_of_ours_is_left_and_said() {
    let dir = TestDir::new("change-intent-stray");
    let tree = dir.path().join(".ctxloom");
    let put = |name: &str| {
        let path = tree.join("state/intents").join(name);
        fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
            .unwrap();
        fs().write_atomic(
            &path,
            b"{not json",
            file_system::Perms::Exact(os::Mode::FILE),
        )
        .unwrap();
    };
    put("notes.txt");
    put("thesis");
    let outside = dir.path().join("hers.json");
    fs().write_atomic(&outside, b"hers", file_system::Perms::Exact(os::Mode::FILE))
        .unwrap();
    fs().symlink_dir(&outside, &(tree.join("state/intents/link.json")))
        .unwrap();

    let pending = Intent::pending(fs().as_ref(), &tree).unwrap();

    assert_eq!(pending.found, vec![]);
    let mut left = pending.left.clone();
    left.sort();
    assert_eq!(left, vec!["link.json", "notes.txt", "thesis"]);
    assert!(fs().exists(&tree.join("state/intents/notes.txt")).unwrap());
    assert!(fs().exists(&tree.join("state/intents/thesis")).unwrap());
    assert!(fs().exists(&outside).unwrap());
}

#[test]
fn test_an_intent_is_not_kept_through_a_link_in_state() {
    let dir = TestDir::new("change-intent-keep-link");
    let tree = dir.path().join(".ctxloom");
    let hers = dir.path().join("hers");
    fs().create_dir_all(&hers, os::Mode::DIR).unwrap();
    fs().create_dir_all(&tree.join("state"), os::Mode::DIR)
        .unwrap();
    fs().symlink_dir(&hers, &(tree.join("state/intents")))
        .unwrap();

    let kept = Intent::of("one", &tree, Lands::Content, &shaped()).keep(fs().as_ref());

    assert!(kept.is_err());
    assert!(!fs().exists(&hers.join("one.json")).unwrap());
}
