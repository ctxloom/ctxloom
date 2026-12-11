//! The git layer: a project whose `.git` is a file brings in its common git
//! directory, rw, at its identity target. A refusal is never a half mount.

use coded_diagnostic::Diagnostic;

use super::*;
use crate::tree_fake_test_support::FakeTree;
use crate::{Access, ImplicitMount, LayerAt};

fn implicit(host: &str, access: Access) -> ImplicitMount {
    ImplicitMount {
        host: host.to_string(),
        access,
    }
}

fn declared(tree: &FakeTree, implicit: &[ImplicitMount]) -> Result<Vec<LayerMount>, LayerRefusal> {
    GitLayer.mounts(&LayerAt { implicit }, tree)
}

/// A project with a plain `.git` directory declares no layer mount.
#[test]
fn a_git_directory_project_declares_nothing() {
    let tree = FakeTree::new().dir("/w/proj/.git");
    assert_eq!(
        declared(&tree, &[implicit("/w/proj", Access::Rw)]),
        Ok(vec![])
    );
}

/// A project that is not a repository declares nothing.
#[test]
fn a_project_that_is_not_a_repository_declares_nothing() {
    let tree = FakeTree::new().dir("/w/proj");
    assert_eq!(
        declared(&tree, &[implicit("/w/proj", Access::Rw)]),
        Ok(vec![])
    );
}

/// A linked worktree's gitfile resolves through `commondir` to the main
/// repository's `.git`, declared writable with the project named as the reason.
#[test]
fn a_gitfile_project_gets_its_common_git_dir_from_the_git_layer_linked_worktree() {
    let tree = FakeTree::new()
        .file("/w/proj/.git", "gitdir: /r/main/.git/worktrees/proj\n")
        .file("/r/main/.git/worktrees/proj/commondir", "../..\n");
    let got = declared(&tree, &[implicit("/w/proj", Access::Rw)]).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].layer().as_str(), "git");
    assert_eq!(got[0].host(), "/r/main/.git");
    assert_eq!(got[0].access(), Access::Rw);
    assert!(got[0].why().contains("/w/proj"), "{}", got[0].why());
}

/// A submodule's relative gitfile resolves to its directory under the
/// superproject's `.git/modules`.
#[test]
fn a_gitfile_project_gets_its_common_git_dir_from_the_git_layer_submodule() {
    let tree = FakeTree::new()
        .file("/s/super/sub/.git", "gitdir: ../.git/modules/sub\n")
        .dir("/s/super/.git/modules/sub");
    let got = declared(&tree, &[implicit("/s/super/sub", Access::Rw)]).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].host(), "/s/super/.git/modules/sub");
}

/// A project with a separate git directory declares that directory.
#[test]
fn a_gitfile_project_gets_its_common_git_dir_from_the_git_layer_separate_git_dir() {
    let tree = FakeTree::new()
        .file("/w/proj/.git", "gitdir: /elsewhere/proj.git\n")
        .dir("/elsewhere/proj.git");
    let got = declared(&tree, &[implicit("/w/proj", Access::Rw)]).unwrap();
    assert_eq!(got[0].host(), "/elsewhere/proj.git");
}

/// In a worktree run the live project's git directory is declared writable even
/// inside the read-only live project.
#[test]
fn the_worktree_runs_live_git_dir_is_declared_rw_inside_the_read_only_live_project() {
    let tree = FakeTree::new()
        .file("/h/wt/agent/.git", "gitdir: /p/.git/worktrees/agent\n")
        .file("/p/.git/worktrees/agent/commondir", "../..\n")
        .dir("/p/.git");
    let got = declared(
        &tree,
        &[
            implicit("/h/wt/agent", Access::Rw),
            implicit("/p", Access::Ro),
        ],
    )
    .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].host(), "/p/.git");
    assert_eq!(got[0].access(), Access::Rw);
}

/// No layer mount is declared for a git directory an implicit writable mount
/// already covers.
#[test]
fn a_declaration_an_implicit_mount_already_gives_rw_is_not_made() {
    let tree = FakeTree::new()
        .file("/r/work/.git", "gitdir: /r/.git/worktrees/work\n")
        .file("/r/.git/worktrees/work/commondir", "../..\n");
    let got = declared(
        &tree,
        &[implicit("/r/work", Access::Rw), implicit("/r", Access::Rw)],
    )
    .unwrap();
    assert_eq!(got, vec![]);
}

/// One common git directory reached from two mounts is declared once.
#[test]
fn one_common_dir_reached_from_two_implicit_mounts_is_declared_once() {
    let tree = FakeTree::new()
        .file("/a/.git", "gitdir: /c/.git/worktrees/a\n")
        .file("/b/.git", "gitdir: /c/.git/worktrees/b\n")
        .file("/c/.git/worktrees/a/commondir", "../..\n")
        .file("/c/.git/worktrees/b/commondir", "../..\n");
    let got = declared(
        &tree,
        &[implicit("/a", Access::Rw), implicit("/b", Access::Rw)],
    )
    .unwrap();
    assert_eq!(got.len(), 1);
}

/// A gitfile that points to nothing resolvable is refused as unresolved, naming
/// the project and path.
#[test]
fn an_unresolvable_gitfile_is_refused_git_dir_unresolved() {
    let tree = FakeTree::new().file("/w/proj/.git", "gitdir: /gone/.git/worktrees/proj\n");
    let err = declared(&tree, &[implicit("/w/proj", Access::Rw)]).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-git-dir-unresolved");
    let args = err.args();
    assert!(args.iter().any(|(k, _)| *k == "project"));
    assert!(args.iter().any(|(k, _)| *k == "path"));
}

/// A `commondir` that points nowhere is refused as unresolved.
#[test]
fn a_commondir_that_does_not_resolve_is_refused_git_dir_unresolved() {
    let tree = FakeTree::new()
        .file("/w/proj/.git", "gitdir: /r/.git/worktrees/proj\n")
        .file("/r/.git/worktrees/proj/commondir", "../../../nowhere\n");
    let err = declared(&tree, &[implicit("/w/proj", Access::Rw)]).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-git-dir-unresolved");
}

/// A `.git` file that has no `gitdir:` line is refused as unresolved.
#[test]
fn a_gitfile_that_names_no_gitdir_is_refused_git_dir_unresolved() {
    let tree = FakeTree::new().file("/w/proj/.git", "this is not a gitfile\n");
    let err = declared(&tree, &[implicit("/w/proj", Access::Rw)]).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-git-dir-unresolved");
}

/// A symlink as the `.git` entry is refused, never followed.
#[test]
fn a_link_on_the_gitfile_path_is_refused_not_followed() {
    let tree = FakeTree::new().link("/w/proj/.git");
    let err = declared(&tree, &[implicit("/w/proj", Access::Rw)]).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-path-symlink");
}

/// A symlink on the gitdir path is refused, never followed.
#[test]
fn a_link_on_the_gitdir_path_is_refused_not_followed() {
    let tree = FakeTree::new()
        .file("/w/proj/.git", "gitdir: /r/.git/worktrees/proj\n")
        .link("/r/.git")
        .file("/r/.git/worktrees/proj/commondir", "../..\n");
    let err = declared(&tree, &[implicit("/w/proj", Access::Rw)]).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-path-symlink");
}

/// A `..` that has nothing before it to cancel is part of where the path
/// points, never dropped: the gitdir `../../g` of the relative source `proj`
/// is `../g`, and the refusal says so (a relative path is no mount source, so
/// it is refused either way, but not as the different path `g`).
#[test]
fn a_gitdir_that_climbs_above_a_relative_source_is_refused_as_the_path_it_names() {
    let tree = FakeTree::new().file("proj/.git", "gitdir: ../../g\n");
    let refused = declared(&tree, &[implicit("proj", Access::Rw)]).unwrap_err();
    assert_eq!(
        refused,
        LayerRefusal::GitDirUnresolved {
            project: "proj".to_string(),
            path: "../g".to_string(),
        }
    );
}
