//! The footprint's check, forced on each refusal: what a run's library
//! commands may and may not do, whatever its runner sends.

use library_tree::{
    CreateDirectory, LibraryCommand, MovePath, PurgeSlot, PurgeTrash, ReplaceFile, RunSequence,
    Step, TrashPath,
};
use runs::{Footprint, GrantAccess, GrantOp, TreeGrant};

use super::{judge, normalised, Denied};

const OWN: &str = "projects/calm-otter/checkouts/amber-owl/library";
const HOME: &str = "users/me/library";

fn write_grant(tree: &str, paths: &[&str], ops: &[GrantOp]) -> TreeGrant {
    TreeGrant {
        tree: tree.to_string(),
        paths: paths.iter().map(ToString::to_string).collect(),
        access: GrantAccess::Write,
        ops: ops.to_vec(),
        etag_required: false,
        max_changes: 0,
        origin: "default".to_string(),
    }
}

fn read_grant(tree: &str) -> TreeGrant {
    TreeGrant {
        access: GrantAccess::Read,
        ops: Vec::new(),
        ..write_grant(tree, &["content/"], &[])
    }
}

/// A run with its own checkout writable under `content/` and the home library read-only.
fn footprint() -> Footprint {
    Footprint {
        trees: vec![
            write_grant(
                OWN,
                &["content/", "config.yaml"],
                &[
                    GrantOp::ReplaceFile,
                    GrantOp::CreateDirectory,
                    GrantOp::TrashPath,
                    GrantOp::MovePath,
                ],
            ),
            read_grant(HOME),
        ],
        ..Footprint::default()
    }
}

fn replace(tree: &str, path: &str, base: &str) -> LibraryCommand {
    ReplaceFile {
        name: tree.to_string(),
        path: path.to_string(),
        base_oid: base.to_string(),
        new_oid: "new".to_string(),
        ..ReplaceFile::default()
    }
    .into()
}

fn create(tree: &str, path: &str) -> LibraryCommand {
    CreateDirectory {
        name: tree.to_string(),
        path: path.to_string(),
        ..CreateDirectory::default()
    }
    .into()
}

fn trash(tree: &str, path: &str) -> LibraryCommand {
    TrashPath {
        name: tree.to_string(),
        path: path.to_string(),
        ..TrashPath::default()
    }
    .into()
}

fn moved(tree: &str, from: &str, to: &str, to_tree: &str) -> LibraryCommand {
    MovePath {
        name: tree.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        to_tree: to_tree.to_string(),
        ..MovePath::default()
    }
    .into()
}

fn sequence(tree: &str, steps: Vec<Step>) -> LibraryCommand {
    RunSequence {
        name: tree.to_string(),
        steps,
        ..RunSequence::default()
    }
    .into()
}

fn replace_step(tree: &str, path: &str) -> Step {
    Step {
        replace: Some(ReplaceFile {
            name: tree.to_string(),
            path: path.to_string(),
            base_oid: "b".to_string(),
            ..ReplaceFile::default()
        }),
        ..Step::default()
    }
}

/// A plain relative path is its own normal form, and what is not plain has none.
#[test]
fn test_normalised_accepts_plain_relative_paths_and_nothing_else() {
    assert_eq!(normalised("content/a.md").as_deref(), Some("content/a.md"));
    assert_eq!(normalised("content/dir/").as_deref(), Some("content/dir/"));
    for bad in [
        "",
        "/etc/passwd",
        "../x",
        "a/../b",
        "a/./b",
        "a//b",
        "a\\b",
        "a\0b",
        "./a",
        "..",
    ] {
        assert_eq!(normalised(bad), None, "{bad:?}");
    }
}

/// A replace, a create, a trash and a move inside the write grant's path set are allowed.
#[test]
fn test_commands_inside_the_path_set_and_op_list_are_allowed() {
    let fp = footprint();
    let f = Some(&fp);
    assert_eq!(judge(f, &replace(OWN, "content/x/y.md", "b")), Ok(()));
    assert_eq!(judge(f, &replace(OWN, "config.yaml", "b")), Ok(()));
    assert_eq!(judge(f, &create(OWN, "content/new")), Ok(()));
    assert_eq!(judge(f, &trash(OWN, "content/old.md")), Ok(()));
    assert_eq!(judge(f, &moved(OWN, "content/a", "content/b", "")), Ok(()));
    let steps = vec![
        replace_step(OWN, "content/a.md"),
        replace_step(OWN, "content/b.md"),
    ];
    assert_eq!(judge(f, &sequence(OWN, steps)), Ok(()));
}

/// A path outside the grant's set is refused, and `..` and absolute paths never reach the set.
#[test]
fn test_a_path_outside_the_set_or_not_plain_is_refused() {
    let fp = footprint();
    let f = Some(&fp);
    assert!(matches!(
        judge(f, &replace(OWN, "remotes.yaml", "b")),
        Err(Denied::PathOutside { .. })
    ));
    for escape in [
        "content/../remotes.yaml",
        "/content/a",
        "content//a",
        "content/./a",
    ] {
        assert!(
            matches!(
                judge(f, &replace(OWN, escape, "b")),
                Err(Denied::PathNotNormal { .. })
            ),
            "{escape}"
        );
    }
    // A file entry covers that file alone, not what is named like it.
    assert!(matches!(
        judge(f, &replace(OWN, "config.yaml.bak", "b")),
        Err(Denied::PathOutside { .. })
    ));
}

/// A tree the footprint does not name, and a read-only one, take no write.
#[test]
fn test_a_tree_not_granted_or_read_only_takes_no_write() {
    let fp = footprint();
    let f = Some(&fp);
    assert!(matches!(
        judge(
            f,
            &replace("projects/other/checkouts/x/library", "content/a", "b")
        ),
        Err(Denied::NoGrant { .. })
    ));
    assert!(matches!(
        judge(f, &replace(HOME, "content/a.md", "b")),
        Err(Denied::NoGrant { .. })
    ));
    assert!(matches!(
        judge(None, &replace(OWN, "content/a.md", "b")),
        Err(Denied::NoGrant { .. })
    ));
}

/// An operation the grant does not list is refused though the path is inside the set.
#[test]
fn test_an_operation_off_the_grants_list_is_refused() {
    let fp = Footprint {
        trees: vec![write_grant(OWN, &["content/"], &[GrantOp::ReplaceFile])],
        ..Footprint::default()
    };
    let f = Some(&fp);
    assert_eq!(judge(f, &replace(OWN, "content/a", "b")), Ok(()));
    assert!(matches!(
        judge(f, &trash(OWN, "content/a")),
        Err(Denied::OpNotGranted {
            op: GrantOp::TrashPath,
            ..
        })
    ));
    assert!(matches!(
        judge(f, &create(OWN, "content/d")),
        Err(Denied::OpNotGranted {
            op: GrantOp::CreateDirectory,
            ..
        })
    ));
}

/// A grant that requires the id a replace was planned on refuses one that carries none.
#[test]
fn test_a_replace_without_its_base_oid_is_refused_where_required() {
    let mut grant = write_grant(HOME, &["content/bundles/v2/d.md"], &[GrantOp::ReplaceFile]);
    grant.etag_required = true;
    let fp = Footprint {
        trees: vec![grant],
        ..Footprint::default()
    };
    let f = Some(&fp);
    assert!(matches!(
        judge(f, &replace(HOME, "content/bundles/v2/d.md", "")),
        Err(Denied::BaseOidRequired { .. })
    ));
    assert_eq!(
        judge(f, &replace(HOME, "content/bundles/v2/d.md", "b")),
        Ok(())
    );
}

/// One bad step refuses a whole sequence; another tool's file, a cross-tree move and a slot purge are no run's.
#[test]
fn test_what_no_run_may_send_is_refused() {
    let fp = footprint();
    let f = Some(&fp);
    let bad = vec![
        replace_step(OWN, "content/a.md"),
        replace_step(OWN, "remotes.yaml"),
    ];
    assert!(matches!(
        judge(f, &sequence(OWN, bad)),
        Err(Denied::PathOutside { .. })
    ));
    let foreign = ReplaceFile {
        name: OWN.to_string(),
        path: "other/tool.json".to_string(),
        base_oid: "b".to_string(),
        foreign: true,
        ..ReplaceFile::default()
    };
    assert_eq!(judge(f, &foreign.into()), Err(Denied::NotARunsCommand));
    assert_eq!(
        judge(
            f,
            &moved(
                OWN,
                "content/a",
                "content/b",
                "projects/x/checkouts/y/library"
            )
        ),
        Err(Denied::NotARunsCommand)
    );
    let purge = Step {
        purge: Some(PurgeSlot {
            request_id: "r".to_string(),
        }),
        ..Step::default()
    };
    assert_eq!(
        judge(f, &sequence(OWN, vec![purge])),
        Err(Denied::NotARunsCommand)
    );
    let sweep: LibraryCommand = PurgeTrash {
        name: OWN.to_string(),
        request_id: "r".to_string(),
        age_days: 9,
    }
    .into();
    assert_eq!(judge(f, &sweep), Err(Denied::NotARunsCommand));
}

/// A sequence with no step, and a step naming a tree other than its command's, judge as the escape they are.
#[test]
fn test_an_empty_sequence_and_a_step_in_another_tree_are_refused() {
    let fp = footprint();
    let f = Some(&fp);
    assert_eq!(
        judge(f, &sequence(OWN, Vec::new())),
        Err(Denied::NotARunsCommand)
    );
    let other = vec![replace_step(
        "projects/other/checkouts/x/library",
        "content/a",
    )];
    assert!(matches!(
        judge(f, &sequence(OWN, other)),
        Err(Denied::NoGrant { .. })
    ));
}
