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
    let back = Intent::pending(fs().as_ref(), &tree);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].id, "one");
    assert_eq!(back[0].touches, intent.touches);
    assert_eq!(back[0].steps[1], intent.steps[1]);

    back[0].drop_it(fs().as_ref());
    assert_eq!(Intent::pending(fs().as_ref(), &tree), vec![]);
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

    assert_eq!(Intent::pending(fs().as_ref(), &tree), vec![]);
    assert!(!fs().exists(&path).unwrap());
}
