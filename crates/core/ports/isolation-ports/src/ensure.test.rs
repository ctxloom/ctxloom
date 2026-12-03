//! The ensure step: the launcher makes ONE level of each absent protected
//! directory the plan listed, as the daemon's user, and the plan made again
//! afterwards has nothing left to make.

use coded_diagnostic::Diagnostic;

use super::*;
use crate::tree_fake_test_support::{FakeTree, OnCreate};
use crate::{
    Access, Chosen, Ensure, LayerMounts, MountPlan, PlanInput, ProjectMaps, RunShape, SensitiveSet,
};

const PATTERNS: [&str; 5] = ["/cache", "/sessions", "/project-id", "/state", "*.lock"];

fn leaf(parent: &str, name: &str) -> MountPlan {
    MountPlan {
        ensure: vec![Ensure::Leaf {
            parent: parent.to_string(),
            name: name.to_string(),
        }],
        ..MountPlan::default()
    }
}

fn plan_project(tree: &FakeTree) -> Result<MountPlan, crate::PlanRefusal> {
    let chosen = Chosen {
        maps: ProjectMaps::empty(),
        layers: LayerMounts::empty(),
    };
    let sensitive = SensitiveSet::default();
    crate::plan(
        &PlanInput {
            run: RunShape::Project { project: "/w/p" },
            chosen: &chosen,
            private_state: &PATTERNS,
            sensitive: &sensitive,
            home: "/h/.ctxloom",
        },
        tree,
    )
}

#[test]
fn the_ensure_step_makes_one_level_and_never_a_parent() {
    let tree = FakeTree::new()
        .dir("/w/p/.ctxloom")
        .writable(OnCreate::Make);
    ensure_leaves(&tree, &leaf("/w/p/.ctxloom", "cache")).expect("ensured");
    assert_eq!(
        tree.made(),
        [std::path::PathBuf::from("/w/p/.ctxloom/cache")]
    );
    assert_eq!(
        tree.kind(std::path::Path::new("/w/p/.ctxloom/cache")),
        Ok(Some(crate::TreeKind::Dir))
    );
}

#[test]
fn a_leaf_whose_parent_is_absent_is_refused_and_nothing_is_made() {
    let tree = FakeTree::new().writable(OnCreate::Make);
    let err = ensure_leaves(&tree, &leaf("/w/p/.ctxloom", "cache")).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-leaf-not-directory");
    assert!(tree.made().is_empty());
}

#[test]
fn the_ensure_step_refuses_a_link_at_the_leaf_before_the_create() {
    let tree = FakeTree::new()
        .link("/w/p/.ctxloom/cache")
        .writable(OnCreate::Make);
    let err = ensure_leaves(&tree, &leaf("/w/p/.ctxloom", "cache")).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-leaf-not-directory");
    assert!(tree.made().is_empty());
}

#[test]
fn the_ensure_step_refuses_a_link_that_appears_at_the_leaf_after_the_create() {
    let tree = FakeTree::new()
        .dir("/w/p/.ctxloom")
        .writable(OnCreate::PlantLink);
    let err = ensure_leaves(&tree, &leaf("/w/p/.ctxloom", "cache")).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-leaf-not-directory");
}

#[test]
fn the_ensure_step_refuses_a_parent_that_is_a_link() {
    let tree = FakeTree::new()
        .link("/w/p/.ctxloom")
        .writable(OnCreate::Make);
    let err = ensure_leaves(&tree, &leaf("/w/p/.ctxloom", "cache")).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-leaf-not-directory");
}

#[test]
fn the_ensure_step_accepts_an_existing_real_directory_and_makes_nothing() {
    let tree = FakeTree::new()
        .dir("/w/p/.ctxloom/cache")
        .writable(OnCreate::Make);
    ensure_leaves(&tree, &leaf("/w/p/.ctxloom", "cache")).expect("nothing to make");
    assert!(tree.made().is_empty());
}

#[test]
fn a_failed_create_is_the_coded_create_failure_with_the_path_and_the_error() {
    let tree = FakeTree::new()
        .dir("/w/p/.ctxloom")
        .writable(OnCreate::Fail);
    let err = ensure_leaves(&tree, &leaf("/w/p/.ctxloom", "cache")).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-leaf-create-failed");
    let args = err.args();
    assert!(args.iter().any(|(k, _)| *k == "path"));
    assert!(args.iter().any(|(k, _)| *k == "error"));
}

#[test]
fn the_second_plan_after_ensure_has_an_empty_ensure_list() {
    let tree = FakeTree::new()
        .dir("/w/p/.git")
        .dir("/w/p/.ctxloom")
        .writable(OnCreate::Make);
    let first = plan_project(&tree).expect("first plan");
    assert_eq!(first.ensure.len(), 3, "cache, state, hooks");
    let second = ensure_and_replan(&tree, &first, &mut || plan_project(&tree)).expect("settled");
    assert!(second.ensure.is_empty());
    let cache = second
        .mounts
        .iter()
        .find(|m| m.dst == "/w/p/.ctxloom/cache")
        .expect("cache overlay");
    assert_eq!(cache.access, Access::Ro);
    assert_eq!(tree.made().len(), 3);
}

#[test]
fn a_non_empty_second_ensure_list_refuses_the_launch() {
    let tree = FakeTree::new()
        .dir("/w/p/.ctxloom")
        .writable(OnCreate::Make);
    let err = ensure_and_replan(&tree, &leaf("/w/p/.ctxloom", "cache"), &mut || {
        Ok(leaf("/w/p/.ctxloom", "cache"))
    })
    .unwrap_err();
    assert_eq!(err.code(), "isolation-ports-ensure-did-not-settle");
}

#[test]
fn a_plan_with_nothing_to_ensure_writes_nothing_and_is_returned_as_planned() {
    let tree = FakeTree::new()
        .dir("/w/p/.git/hooks")
        .writable(OnCreate::Make);
    let first = plan_project(&tree).expect("plan");
    let second = ensure_and_replan(&tree, &first, &mut || plan_project(&tree)).expect("settled");
    assert_eq!(second, first);
    assert!(tree.made().is_empty());
}
