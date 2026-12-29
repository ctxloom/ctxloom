//! A change made in a tree by the real operations of `content-fs`, on a real folder: whole or not at all, at every moment that a kill
//! can find it at, and never over a file that changed since it was read.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use content_fs::TreeOperations;
use ctxloom_ports::{Base, Operations, Put};
use file_system::{Fs, Perms};
use test_dir::TestDir;

use super::*;
use crate::change::intent::{settle, Intent};
use crate::change::shape::{content_id, Lands, Shaped, Step};

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn put(path: &Path, text: &str) {
    let fs = fs();
    fs.create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs.write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

fn read(path: &Path) -> Option<String> {
    fs().read(path)
        .ok()
        .map(|bytes| String::from_utf8(bytes).unwrap())
}

const RULES: &str = "content/bundles/v2/house/fragments/rules.md";
const RULES_DISTILLED: &str = "content/bundles/v2/house/fragments/rules.distilled.md";

/// A tree with a bundle that has one fragment and its distilled form.
struct Rig {
    _dir: TestDir,
    tree: PathBuf,
    ops: TreeOperations,
    fs: Arc<dyn Fs>,
}

fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let tree = dir.path().join(".ctxloom");
    put(&tree.join(RULES), "RULES-OLD\n");
    put(&tree.join(RULES_DISTILLED), "DISTILLED-OLD\n");
    Rig {
        _dir: dir,
        tree,
        ops: TreeOperations::new(fs()),
        fs: fs(),
    }
}

impl Rig {
    fn making<'a>(&'a self, id: &'a str, moments: &'a dyn Moments) -> Making<'a> {
        Making {
            ops: &self.ops,
            fs: self.fs.as_ref(),
            tree: &self.tree,
            request_id: id,
            moments,
            through: None,
        }
    }

    fn id_of(&self, rel: &str) -> String {
        content_id(&fs().read(&self.tree.join(rel)).unwrap())
    }

    /// The change that rewrites the fragment, planned on what is there now.
    fn rewrite(&self, text: &str) -> Shaped {
        Shaped {
            lands: Lands::Content,
            steps: vec![Step::Replace {
                path: RULES.to_string(),
                bytes: text.as_bytes().to_vec(),
                executable: false,
                base_oid: self.id_of(RULES),
            }],
        }
    }

    /// The change that takes the fragment and its distilled form away, planned on what is there now.
    fn remove_both(&self) -> Shaped {
        let trash = |rel: &str| Step::Trash {
            path: rel.to_string(),
            bases: vec![Base {
                path: rel.to_string(),
                oid: self.id_of(rel),
            }],
        };
        Shaped {
            lands: Lands::Content,
            steps: vec![trash(RULES), trash(RULES_DISTILLED)],
        }
    }

    /// The change that makes a new bundle of two files.
    fn new_bundle(&self) -> Shaped {
        let file = |path: &str, text: &str| Put {
            path: path.to_string(),
            bytes: text.as_bytes().to_vec(),
            executable: false,
        };
        Shaped {
            lands: Lands::Content,
            steps: vec![Step::Create {
                path: "content/bundles/v2/new".to_string(),
                files: vec![
                    file("bundle.yaml", "schema_version: 4\n"),
                    file("fragments/a.md", "A\n"),
                ],
            }],
        }
    }

    /// The change that puts a new bundle in the place of the old one: the old taken away, then the new made.
    fn replace_bundle(&self) -> Shaped {
        let base = |rel: &str| Base {
            path: rel.to_string(),
            oid: self.id_of(rel),
        };
        Shaped {
            lands: Lands::Content,
            steps: vec![
                Step::Trash {
                    path: "content/bundles/v2/house".to_string(),
                    bases: vec![base(RULES), base(RULES_DISTILLED)],
                },
                Step::Create {
                    path: "content/bundles/v2/house".to_string(),
                    files: vec![Put {
                        path: "fragments/rules.md".to_string(),
                        bytes: b"RULES-BRAND-NEW\n".to_vec(),
                        executable: false,
                    }],
                },
            ],
        }
    }

    fn read(&self, rel: &str) -> Option<String> {
        read(&self.tree.join(rel))
    }

    fn trash_left(&self, id: &str) -> bool {
        self.fs
            .exists(&self.tree.join("state/trash").join(id))
            .unwrap()
    }

    /// The change made under the tree's lock, with a kill at `moment` (none: not killed); whether it was killed.
    fn make_killed(&self, shaped: &Shaped, id: &str, moment: Option<Moment>) -> bool {
        Intent::of(id, &self.tree, shaped.lands, shaped)
            .keep(self.fs.as_ref())
            .unwrap();
        let killer = Killer(moment);
        let hold = self.ops.hold(self.tree.to_str().unwrap()).unwrap();
        let outcome = catch_unwind(AssertUnwindSafe(|| self.making(id, &killer).make(shaped)));
        drop(hold);
        outcome.is_err()
    }

    /// The next use: the intents that a kill left, settled under the lock.
    fn next_use(&self) -> Vec<(Intent, crate::change::intent::Settled)> {
        let hold = self.ops.hold(self.tree.to_str().unwrap()).unwrap();
        let settled = Intent::pending(self.fs.as_ref(), &self.tree)
            .unwrap()
            .found
            .into_iter()
            .map(|intent| {
                let settled = settle(&self.making(&intent.id, &Quiet), &intent).unwrap();
                intent.drop_it(self.fs.as_ref());
                (intent, settled)
            })
            .collect();
        drop(hold);
        settled
    }
}

/// A test's kill: it ends the change where it is told to, as a process that is killed does, by unwinding past everything that would
/// have come next.
struct Killer(Option<Moment>);

impl Moments for Killer {
    fn at(&self, moment: Moment) {
        assert!(self.0 != Some(moment), "killed at {moment:?}");
    }
}

#[test]
fn test_a_change_is_made_whole_and_its_files_are_named_with_their_ids() {
    let rig = rig("change-apply-whole");
    let shaped = rig.rewrite("RULES-NEW\n");
    let before = rig.id_of(RULES);

    let touched = rig.making("one", &Quiet).make(&shaped).unwrap();

    assert_eq!(rig.read(RULES).as_deref(), Some("RULES-NEW\n"));
    assert_eq!(touched.len(), 1);
    assert_eq!(touched[0].file, RULES);
    assert_eq!(touched[0].before, before);
    assert_eq!(touched[0].after, content_id(b"RULES-NEW\n"));
}

#[test]
fn test_a_file_changed_since_it_was_read_is_not_written_over() {
    let rig = rig("change-apply-stale");
    let shaped = rig.rewrite("HERS\n");
    put(&rig.tree.join(RULES), "THEIRS\n");

    let refused = rig.making("one", &Quiet).make(&shaped).unwrap_err();

    assert_eq!(
        refused,
        ChangeError::Stale {
            path: RULES.to_string()
        }
    );
    assert_eq!(rig.read(RULES).as_deref(), Some("THEIRS\n"));
}

#[test]
fn test_a_second_file_that_changed_leaves_the_first_where_it_was() {
    let rig = rig("change-apply-stale-second");
    let shaped = rig.remove_both();
    put(&rig.tree.join(RULES_DISTILLED), "THEIRS\n");

    let refused = rig.making("one", &Quiet).make(&shaped).unwrap_err();

    assert_eq!(
        refused,
        ChangeError::Stale {
            path: RULES_DISTILLED.to_string()
        }
    );
    assert_eq!(rig.read(RULES).as_deref(), Some("RULES-OLD\n"));
    assert_eq!(rig.read(RULES_DISTILLED).as_deref(), Some("THEIRS\n"));
}

#[test]
fn test_a_killed_rewrite_leaves_the_file_as_it_was_or_as_the_change_makes_it() {
    // Killed with the new file built and not renamed in: the old one, whole. Killed after the rename: the new one, whole.
    for (moment, text, made) in [
        (Moment::Staged, "RULES-OLD\n", false),
        (Moment::Made(0), "RULES-NEW\n", true),
        (Moment::Stepped, "RULES-NEW\n", true),
    ] {
        let rig = rig("change-apply-kill-rewrite");
        let shaped = rig.rewrite("RULES-NEW\n");

        let killed = rig.make_killed(&shaped, "one", Some(moment));

        assert!(killed, "{moment:?}");
        assert_eq!(rig.read(RULES).as_deref(), Some(text), "{moment:?}");
        let settled = rig.next_use();
        assert_eq!(settled.len(), 1, "{moment:?}");
        assert_eq!(settled[0].1.made, made, "{moment:?}");
        assert_eq!(rig.read(RULES).as_deref(), Some(text), "{moment:?}");
        assert!(
            !rig.fs.exists(&rig.tree.join("state/staging/one")).unwrap(),
            "{moment:?}: nothing staged is left"
        );
        assert_eq!(rig.next_use(), vec![], "{moment:?}: settled once");
    }
}

#[test]
fn test_a_killed_removal_of_two_files_is_made_good_at_the_next_use() {
    // Not begun: both stay. Begun, in any moment: both go, and no trash is left.
    for (moment, gone) in [
        (Moment::Trashed, true),
        (Moment::Made(0), true),
        (Moment::Made(1), true),
        (Moment::Stepped, true),
    ] {
        let rig = rig("change-apply-kill-sequence");
        let shaped = rig.remove_both();

        assert!(rig.make_killed(&shaped, "one", Some(moment)), "{moment:?}");
        let settled = rig.next_use();

        assert_eq!(settled.len(), 1, "{moment:?}");
        assert_eq!(settled[0].1.made, gone, "{moment:?}");
        assert_eq!(rig.read(RULES), None, "{moment:?}");
        assert_eq!(rig.read(RULES_DISTILLED), None, "{moment:?}");
        assert!(!rig.trash_left("one"), "{moment:?}: no trash is left");
    }
}

#[test]
fn test_a_removal_that_was_not_begun_is_not_made_by_the_next_use() {
    let rig = rig("change-apply-kill-before");
    let shaped = rig.remove_both();
    Intent::of("one", &rig.tree, shaped.lands, &shaped)
        .keep(rig.fs.as_ref())
        .unwrap();

    let settled = rig.next_use();

    assert_eq!(settled.len(), 1);
    assert!(!settled[0].1.made);
    assert_eq!(rig.read(RULES).as_deref(), Some("RULES-OLD\n"));
    assert_eq!(
        rig.read(RULES_DISTILLED).as_deref(),
        Some("DISTILLED-OLD\n")
    );
}

#[test]
fn test_a_killed_new_bundle_is_there_whole_or_not_at_all() {
    for (moment, there) in [
        (Moment::Staged, false),
        (Moment::Made(0), true),
        (Moment::Stepped, true),
    ] {
        let rig = rig("change-apply-kill-create");
        let shaped = rig.new_bundle();

        assert!(rig.make_killed(&shaped, "one", Some(moment)), "{moment:?}");
        let settled = rig.next_use();

        assert_eq!(settled[0].1.made, there, "{moment:?}");
        assert_eq!(
            rig.read("content/bundles/v2/new/bundle.yaml").is_some(),
            there,
            "{moment:?}"
        );
        assert_eq!(
            rig.read("content/bundles/v2/new/fragments/a.md").is_some(),
            there,
            "{moment:?}"
        );
    }
}

#[test]
fn test_a_new_bundle_is_not_made_over_one_that_appeared_meanwhile() {
    let rig = rig("change-apply-exists");
    let shaped = rig.new_bundle();
    put(
        &rig.tree.join("content/bundles/v2/new/bundle.yaml"),
        "THEIRS\n",
    );

    let refused = rig.making("one", &Quiet).make(&shaped).unwrap_err();

    assert_eq!(
        refused,
        ChangeError::Exists {
            path: "content/bundles/v2/new".to_string()
        }
    );
    assert_eq!(
        rig.read("content/bundles/v2/new/bundle.yaml").as_deref(),
        Some("THEIRS\n")
    );
}

#[test]
fn test_a_bundle_replaced_and_killed_anywhere_is_the_old_one_or_the_new_one_whole_never_none() {
    // The old is taken into the slot and the new is made in its place: a kill between them must not lose both.
    for (moment, new_one) in [
        (Moment::Trashed, false),
        (Moment::Made(0), false),
        (Moment::Staged, false),
        (Moment::Made(1), true),
        (Moment::Stepped, true),
    ] {
        let rig = rig("change-apply-kill-replace");
        let shaped = rig.replace_bundle();

        assert!(rig.make_killed(&shaped, "one", Some(moment)), "{moment:?}");
        let settled = rig.next_use();

        assert_eq!(settled.len(), 1, "{moment:?}");
        assert_eq!(settled[0].1.made, new_one, "{moment:?}");
        let rules = rig.read(RULES);
        match new_one {
            true => {
                assert_eq!(rules.as_deref(), Some("RULES-BRAND-NEW\n"), "{moment:?}");
                assert_eq!(rig.read(RULES_DISTILLED), None, "{moment:?}");
            }
            false => {
                assert_eq!(rules.as_deref(), Some("RULES-OLD\n"), "{moment:?}");
                assert_eq!(
                    rig.read(RULES_DISTILLED).as_deref(),
                    Some("DISTILLED-OLD\n"),
                    "{moment:?}"
                );
            }
        }
        assert!(!rig.trash_left("one"), "{moment:?}: no trash is left");
        assert_eq!(rig.next_use(), vec![], "{moment:?}: settled once");
    }
}

#[test]
fn test_a_replace_that_fails_after_the_old_was_taken_puts_the_old_back() {
    // A name that the file layer refuses once the old one is already in the slot: no kill, and the old one is still there whole.
    let rig = rig("change-apply-fail-replace");
    let mut shaped = rig.replace_bundle();
    if let Step::Create { files, .. } = &mut shaped.steps[1] {
        files[0].path = "../outside".to_string();
    }

    let failed = rig.making("one", &Quiet).make(&shaped);

    assert!(failed.is_err());
    assert_eq!(rig.read(RULES).as_deref(), Some("RULES-OLD\n"));
    assert_eq!(
        rig.read(RULES_DISTILLED).as_deref(),
        Some("DISTILLED-OLD\n")
    );
    assert!(!rig.trash_left("one"), "no trash is left");
}

#[test]
fn test_what_was_changed_by_hand_after_a_kill_is_not_taken_away_by_the_next_use() {
    // Cut after the first trash; the second file is edited before the next use: it is not the file the plan read, and it stays.
    let rig = rig("change-apply-kill-edited");
    let shaped = rig.remove_both();

    assert!(rig.make_killed(&shaped, "one", Some(Moment::Trashed)));
    put(&rig.tree.join(RULES_DISTILLED), "EDITED-BY-HAND\n");
    let settled = rig.next_use();

    assert_eq!(settled.len(), 1);
    assert!(!settled[0].1.made);
    assert_eq!(
        rig.read(RULES_DISTILLED).as_deref(),
        Some("EDITED-BY-HAND\n")
    );
}
