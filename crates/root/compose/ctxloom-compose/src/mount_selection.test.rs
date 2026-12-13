//! The selection of a run's mounts: the private-state patterns, the
//! sensitive set and the layer list reach the planner from here and nowhere
//! else.

use std::path::Path;
use std::sync::Arc;

use isolation_ports::{
    Access, FakeTree, MountKind, OnCreate, Origin, ProjectMaps, RunShape, UserMap,
};
use library::write::scaffold::PRIVATE_STATE_PATTERNS;

use super::{MountSelection, SensitiveNames};

const HOME: &str = "/h/.ctxloom";

fn selection(tree: FakeTree, store_file: &str, keys_dir: &str) -> (Arc<FakeTree>, MountSelection) {
    let tree = Arc::new(tree);
    let selection = MountSelection::new(
        Path::new(HOME),
        SensitiveNames {
            store_file,
            keys_dir,
        },
        tree.clone(),
    );
    (tree, selection)
}

fn project(tree: FakeTree, root: &str) -> FakeTree {
    tree.dir(&format!("{root}/.git/hooks"))
        .dir(&format!("{root}/.ctxloom"))
}

/// Every private-state pattern the library scaffolds becomes a read-only private-state mount, so the planner and the scaffold cannot drift apart.
#[test]
fn the_private_state_list_reaches_the_mount_table_from_compose() {
    let mut tree = project(FakeTree::new(), "/w/p");
    for pattern in PRIVATE_STATE_PATTERNS {
        tree = match pattern.strip_prefix('/') {
            Some("project-id") => tree.file("/w/p/.ctxloom/project", "calm-otter"),
            Some(name) => tree.dir(&format!("/w/p/.ctxloom/{name}")),
            None => tree.file("/w/p/.ctxloom/x.lock", ""),
        };
    }
    let (_, selection) = selection(tree, "ctxloom.db", "keys");
    let planned = selection
        .check(
            RunShape::Project { project: "/w/p" },
            ProjectMaps::empty(),
            None,
            &[],
        )
        .expect("plan");
    for pattern in PRIVATE_STATE_PATTERNS {
        let name = pattern.strip_prefix('/').unwrap_or("x.lock");
        let dst = format!("/w/p/.ctxloom/{name}");
        let found = planned.plan.mounts.iter().find(|m| m.dst == dst);
        let found = found.unwrap_or_else(|| panic!("{pattern} was not planned"));
        assert_eq!(
            (found.kind, found.access),
            (MountKind::PrivateState, Access::Ro)
        );
    }
}

/// The masked set is built from the store file and keys directory compose is given plus the home library's config and secrets, the migration's backup of the originals (every inline secret) and the daemon's entries, and the sensitive set includes the keys directory.
#[test]
fn the_mask_set_is_built_from_the_owners_constants_in_compose() {
    let tree = project(FakeTree::new(), "/h")
        .file(&format!("{HOME}/renamed.db"), "x")
        .file(&format!("{HOME}/renamed.db-wal"), "x")
        .file(&format!("{HOME}/renamed.db-shm"), "x")
        .file(&format!("{HOME}/library/config.yaml"), "x")
        .dir(&format!("{HOME}/library/secrets"))
        .dir(&format!("{HOME}/library-pre-migrate"))
        .file(&format!("{HOME}/ctxloom.db"), "x")
        .dir(&format!("{HOME}/seals"))
        .dir(&format!("{HOME}/keys"))
        .dir(&format!("{HOME}/daemon"));
    let (_, selection) = selection(tree, "renamed.db", "seals");
    let planned = selection
        .check(
            RunShape::Project { project: "/h" },
            ProjectMaps::empty(),
            None,
            &[],
        )
        .expect("plan");
    let mut masked: Vec<&str> = planned.plan.masks.iter().map(|m| m.dst.as_str()).collect();
    masked.sort();
    assert_eq!(
        masked,
        [
            format!("{HOME}/daemon"),
            format!("{HOME}/library/config.yaml"),
            format!("{HOME}/library-pre-migrate"),
            format!("{HOME}/library/secrets"),
            format!("{HOME}/renamed.db"),
            format!("{HOME}/renamed.db-shm"),
            format!("{HOME}/renamed.db-wal"),
            format!("{HOME}/seals"),
        ]
    );
    assert!(planned
        .protected
        .sensitive
        .contains(&format!("{HOME}/seals")));
}

/// A project whose `.git` is a gitfile gets its common git directory mounted read-write as a layer.
#[test]
fn the_layer_list_is_built_here_so_a_gitfile_project_gets_its_common_git_dir() {
    let tree = FakeTree::new()
        .file("/w/lp/.git", "gitdir: /r/.git/worktrees/lp\n")
        .file("/r/.git/worktrees/lp/commondir", "../..\n")
        .dir("/r/.git/hooks")
        .dir("/w/lp/.ctxloom");
    let (_, selection) = selection(tree, "ctxloom.db", "keys");
    let planned = selection
        .check(
            RunShape::Project { project: "/w/lp" },
            ProjectMaps::empty(),
            None,
            &[],
        )
        .expect("plan");
    let layer = planned
        .plan
        .mounts
        .iter()
        .find(|m| m.dst == "/r/.git")
        .expect("layer mount");
    assert_eq!((layer.kind, layer.access), (MountKind::Layer, Access::Rw));
    assert!(matches!(layer.origin, Origin::Layer(_)));
    assert_eq!(planned.chosen.layers.iter().count(), 1);
}

/// User maps passed in are carried into the chosen set and mounted as mapped mounts.
#[test]
fn the_maps_given_are_the_maps_chosen() {
    let tree = project(FakeTree::new(), "/w/p").dir("/data");
    let (_, selection) = selection(tree, "ctxloom.db", "keys");
    let map = UserMap::chosen_in_home_layer(
        "/data".to_string(),
        None,
        Access::Ro,
        isolation_ports::HomeView::Masked,
    );
    let planned = selection
        .check(
            RunShape::Project { project: "/w/p" },
            ProjectMaps::of(vec![map]),
            None,
            &[],
        )
        .expect("plan");
    assert_eq!(planned.chosen.maps.iter().count(), 1);
    assert!(planned
        .plan
        .mounts
        .iter()
        .any(|m| m.kind == MountKind::Mapped && m.dst == "/data"));
}

/// A check is a dry run that creates nothing; prepare creates the missing leaves and plans again with nothing left to ensure.
#[test]
fn check_writes_nothing_and_prepare_makes_the_leaves_and_plans_again() {
    let tree = project(FakeTree::new(), "/w/p").writable(OnCreate::Make);
    let (tree, selection) = selection(tree, "ctxloom.db", "keys");
    let run = RunShape::Project { project: "/w/p" };
    let checked = selection
        .check(run, ProjectMaps::empty(), None, &[])
        .expect("check");
    assert!(!checked.plan.ensure.is_empty());
    assert!(tree.made().is_empty(), "a dry run writes nothing");
    let prepared = selection
        .prepare(run, ProjectMaps::empty(), None, &[])
        .expect("prepare");
    assert!(prepared.plan.ensure.is_empty());
    assert_eq!(tree.made().len(), checked.plan.ensure.len());
    assert!(prepared.protected.ensure.is_empty());
}

/// A plan refusal, such as a map whose source is missing, is returned with its stable code.
#[test]
fn a_refusal_of_the_plan_is_returned_coded() {
    let tree = project(FakeTree::new(), "/w/p");
    let (_, selection) = selection(tree, "ctxloom.db", "keys");
    let map = UserMap::chosen_in_home_layer(
        "/nope".to_string(),
        None,
        Access::Ro,
        isolation_ports::HomeView::Masked,
    );
    let err = selection
        .check(
            RunShape::Project { project: "/w/p" },
            ProjectMaps::of(vec![map]),
            None,
            &[],
        )
        .expect_err("refused");
    assert_eq!(err.code(), "isolation-ports-map-source-missing");
}

use coded_diagnostic::Diagnostic as _;

const SESSION_HOME: &str = "/h/.ctxloom/projects/calm-otter/sessions/kid/home";

/// A contained child's prepared home is mounted alone, read-write at its identity path; nothing above it in the ctxloom home is, and the home's sensitive entries stay out.
#[test]
fn a_session_home_is_mounted_alone_and_nothing_above_it() {
    let tree = project(FakeTree::new(), "/w/p").dir(SESSION_HOME);
    let (_, selection) = selection(tree, "ctxloom.db", "keys");
    let planned = selection
        .check(
            RunShape::Project { project: "/w/p" },
            ProjectMaps::empty(),
            Some(Path::new(SESSION_HOME)),
            &[],
        )
        .expect("plan");
    let homed: Vec<_> = planned
        .plan
        .mounts
        .iter()
        .filter(|m| m.src.starts_with(HOME))
        .collect();
    assert_eq!(homed.len(), 1, "{homed:?}");
    assert_eq!(
        (
            homed[0].src.as_str(),
            homed[0].dst.as_str(),
            homed[0].access
        ),
        (SESSION_HOME, SESSION_HOME, Access::Rw)
    );
}

/// A session home that no longer exists refuses the plan rather than mounting nothing.
#[test]
fn a_session_home_that_is_gone_refuses_the_plan() {
    let tree = project(FakeTree::new(), "/w/p");
    let (_, selection) = selection(tree, "ctxloom.db", "keys");
    let err = selection
        .check(
            RunShape::Project { project: "/w/p" },
            ProjectMaps::empty(),
            Some(Path::new(SESSION_HOME)),
            &[],
        )
        .expect_err("refused");
    assert_eq!(err.code(), "isolation-ports-session-home-unavailable");
}
