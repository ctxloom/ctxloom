//! The mount plan over a fake host tree: the project, the layers' mounts, the
//! overlays, the masks of the ctxloom home, the anchors and the ensure list.

use coded_diagnostic::Diagnostic;

use super::*;
use crate::tree_fake_test_support::FakeTree;
use crate::{
    Access, Chosen, DroppedMap, Ensure, GitLayer, HomeView, ImplicitMount, LayerAt, LayerMounts,
    Mask, MaskShape, MountKind, MountLayer, Origin, PlanInput, PlanRefusal, PlannedMount,
    ProjectMaps, RunShape, SensitiveSet, UserMap,
};

const PATTERNS: [&str; 3] = ["/cache", "/state", "*.lock"];
const HOME: &str = "/h/.ctxloom";

fn sensitive() -> SensitiveSet {
    SensitiveSet {
        files: [
            "ctxloom.db",
            "ctxloom.db-wal",
            "ctxloom.db-shm",
            "config.yaml",
        ]
        .iter()
        .map(|n| format!("{HOME}/{n}"))
        .collect(),
        dirs: ["keys", "daemon"]
            .iter()
            .map(|n| format!("{HOME}/{n}"))
            .collect(),
    }
}

/// The ctxloom home with every sensitive entry present.
fn home_tree(tree: FakeTree) -> FakeTree {
    let mut tree = tree
        .dir(&format!("{HOME}/keys"))
        .dir(&format!("{HOME}/daemon"));
    for file in [
        "ctxloom.db",
        "ctxloom.db-wal",
        "ctxloom.db-shm",
        "config.yaml",
    ] {
        tree = tree.file(&format!("{HOME}/{file}"), "x");
    }
    tree
}

/// A project with a git directory and its private state.
fn project_tree(tree: FakeTree, root: &str) -> FakeTree {
    tree.dir(&format!("{root}/.git/hooks"))
        .dir(&format!("{root}/.ctxloom/cache"))
        .dir(&format!("{root}/.ctxloom/state"))
        .file(&format!("{root}/.ctxloom/project"), "calm-otter")
        .file(&format!("{root}/.ctxloom/config.yaml"), "x")
}

fn map(host: &str, to: Option<&str>, access: Access, home: HomeView) -> UserMap {
    UserMap::chosen_in_home_layer(host.to_string(), to.map(str::to_string), access, home)
}

fn ro(host: &str) -> UserMap {
    map(host, None, Access::Ro, HomeView::Masked)
}

fn rw(host: &str) -> UserMap {
    map(host, None, Access::Rw, HomeView::Masked)
}

fn implicit_of(run: RunShape) -> Vec<ImplicitMount> {
    match run {
        RunShape::Project { project } => vec![ImplicitMount {
            host: project.to_string(),
            access: Access::Rw,
        }],
        RunShape::Worktree { checkout, live } => vec![
            ImplicitMount {
                host: checkout.to_string(),
                access: Access::Rw,
            },
            ImplicitMount {
                host: live.to_string(),
                access: Access::Ro,
            },
        ],
    }
}

fn plan_in(tree: &FakeTree, run: RunShape, maps: Vec<UserMap>) -> Result<MountPlan, PlanRefusal> {
    plan_with(tree, run, maps, &PATTERNS)
}

fn plan_with(
    tree: &FakeTree,
    run: RunShape,
    maps: Vec<UserMap>,
    patterns: &[&str],
) -> Result<MountPlan, PlanRefusal> {
    let implicit = implicit_of(run);
    let layers = LayerMounts::ask(
        &[&GitLayer as &dyn MountLayer],
        &LayerAt {
            implicit: &implicit,
        },
        tree,
    )?;
    let chosen = Chosen {
        maps: ProjectMaps::of(maps),
        layers,
    };
    let set = sensitive();
    plan(
        &PlanInput {
            run,
            chosen: &chosen,
            private_state: patterns,
            sensitive: &set,
            home: HOME,
        },
        tree,
    )
}

fn project_plan(tree: &FakeTree, project: &str, maps: Vec<UserMap>) -> MountPlan {
    plan_in(tree, RunShape::Project { project }, maps).expect("the plan")
}

fn dsts(plan: &MountPlan, kind: MountKind) -> Vec<&str> {
    plan.mounts
        .iter()
        .filter(|m| m.kind == kind)
        .map(|m| m.dst.as_str())
        .collect()
}

fn at<'a>(plan: &'a MountPlan, dst: &str) -> &'a PlannedMount {
    plan.mounts
        .iter()
        .find(|m| m.dst == dst)
        .unwrap_or_else(|| panic!("no mount at {dst}: {:?}", plan.mounts))
}

fn masked(plan: &MountPlan) -> Vec<&str> {
    let mut all: Vec<&str> = plan.masks.iter().map(|m| m.dst.as_str()).collect();
    all.sort();
    all
}

fn every_sensitive_entry() -> Vec<String> {
    let mut all: Vec<String> = sensitive()
        .files
        .into_iter()
        .chain(sensitive().dirs)
        .collect();
    all.sort();
    all
}

// ---- the project and its private state -------------------------------

/// Landlock design 8A: a session's directory is in the ctxloom home, so the
/// planner has no session step and no pattern it skips: "/sessions", were it
/// listed, is private state like any other entry of `.ctxloom`.
#[test]
fn a_sessions_pattern_is_private_state_like_any_other() {
    let tree = project_tree(FakeTree::new(), "/w/p").dir("/w/p/.ctxloom/sessions");
    let patterns = ["/cache", "/sessions"];
    let plan = plan_with(
        &tree,
        RunShape::Project { project: "/w/p" },
        Vec::new(),
        &patterns,
    )
    .expect("the plan");
    assert_eq!(
        at(&plan, "/w/p/.ctxloom/sessions").kind,
        MountKind::PrivateState
    );
}

/// With no maps the plan mounts the project writable and its private state, and
/// nothing is masked, ensured or dropped.
#[test]
fn no_maps_means_the_project_alone() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![]);
    let all: Vec<&str> = plan.mounts.iter().map(|m| m.dst.as_str()).collect();
    assert_eq!(
        all,
        [
            "/w/p",
            "/w/p/.ctxloom",
            "/w/p/.ctxloom/cache",
            "/w/p/.ctxloom/project",
            "/w/p/.ctxloom/state",
            "/w/p/.git/hooks",
        ]
    );
    let project = at(&plan, "/w/p");
    assert_eq!(
        (project.kind, project.access, project.origin),
        (MountKind::Project, Access::Rw, Origin::Project)
    );
    assert!(plan.masks.is_empty() && plan.ensure.is_empty() && plan.dropped.is_empty());
}

/// Private state and git hooks are re-mounted read-only over their own host
/// paths, so the contained child cannot rewrite them.
#[test]
fn private_state_and_hooks_are_read_only_over_their_own_host_path() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![]);
    for dst in ["/w/p/.ctxloom/cache", "/w/p/.ctxloom/state"] {
        let m = at(&plan, dst);
        assert_eq!(
            (m.kind, m.access, m.src.as_str()),
            (MountKind::PrivateState, Access::Ro, dst)
        );
    }
    let hooks = at(&plan, "/w/p/.git/hooks");
    assert_eq!((hooks.kind, hooks.access), (MountKind::Hooks, Access::Ro));
}

/// The project's committed marker is bound read-only over itself, as a file of its own: a contained
/// session cannot change the project's id, and only `ctxloom project remint` outside the container
/// does.
#[test]
fn the_projects_marker_is_a_read_only_file_mount_over_its_own_host_path() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![]);
    let marker = at(&plan, "/w/p/.ctxloom/project");
    assert_eq!(
        (marker.kind, marker.access, marker.src.as_str()),
        (MountKind::Marker, Access::Ro, "/w/p/.ctxloom/project")
    );
    // Layered after the project's own (read-write) mount, which it overlays.
    let order: Vec<&str> = plan.mounts.iter().map(|m| m.dst.as_str()).collect();
    let (project, marker) = (
        order.iter().position(|d| *d == "/w/p"),
        order.iter().position(|d| *d == "/w/p/.ctxloom/project"),
    );
    assert!(project < marker, "{order:?}");
}

/// In a worktree run the marker is overlaid read-only at the checkout's image, after the checkout's
/// own read-write mount, and at the live project's.
#[test]
fn a_worktree_runs_marker_is_read_only_in_the_checkout_after_its_mount() {
    let checkout = "/h/.ctxloom/worktrees/x/agent";
    let tree = project_tree(FakeTree::new(), "/p").dir(checkout);
    let tree = tree.file(&format!("{checkout}/.ctxloom/project"), "calm-otter");
    let plan = plan_in(
        &tree,
        RunShape::Worktree {
            checkout,
            live: "/p",
        },
        vec![],
    )
    .unwrap();
    let marker = at(&plan, &format!("{checkout}/.ctxloom/project"));
    assert_eq!(
        (marker.kind, marker.access),
        (MountKind::Marker, Access::Ro)
    );
    let order: Vec<&str> = plan.mounts.iter().map(|m| m.dst.as_str()).collect();
    let after = |dst: &str| order.iter().position(|d| *d == dst).unwrap();
    assert!(after(checkout) < after(&format!("{checkout}/.ctxloom/project")));
}

/// A checkout with no marker yet (a fresh project, before the first mint) gets no marker mount and
/// nothing to ensure: the marker is written, never made as an empty file for a container to fill.
#[test]
fn an_absent_marker_is_neither_mounted_nor_ensured() {
    let tree = FakeTree::new().dir("/w/p/.git/hooks").dir("/w/p/.ctxloom");
    let plan = project_plan(&tree, "/w/p", vec![]);
    assert!(dsts(&plan, MountKind::Marker).is_empty());
    assert!(
        plan.ensure
            .iter()
            .all(|e| !matches!(e, Ensure::Leaf { name, .. } if name == "project")),
        "{:?}",
        plan.ensure
    );
}

/// A glob pattern such as `*.lock` makes a matching file private state, while a
/// file no pattern names is left alone.
#[test]
fn a_lock_file_under_the_ctxloom_directory_is_read_only_and_a_config_file_is_not_touched() {
    let tree = project_tree(FakeTree::new(), "/w/p").file("/w/p/.ctxloom/x.lock", "");
    let plan = project_plan(&tree, "/w/p", vec![]);
    assert_eq!(
        at(&plan, "/w/p/.ctxloom/x.lock").kind,
        MountKind::PrivateState
    );
    assert!(plan
        .mounts
        .iter()
        .all(|m| m.dst != "/w/p/.ctxloom/config.yaml"));
}

/// A project with no `.ctxloom` directory gets no private-state entries and
/// nothing to ensure.
#[test]
fn a_project_without_a_ctxloom_directory_gets_no_entries_and_nothing_is_ensured() {
    let tree = FakeTree::new().dir("/w/p/.git/hooks");
    let plan = project_plan(&tree, "/w/p", vec![]);
    assert!(dsts(&plan, MountKind::PrivateState).is_empty());
    assert!(plan.ensure.is_empty());
}

/// An absent protected leaf under a writable mount is listed for ensure and
/// planned over its host path, so the child cannot create it itself.
#[test]
fn an_absent_protected_leaf_under_a_writable_mount_is_listed_for_ensure_and_planned_as_a_host_path()
{
    let tree = FakeTree::new().dir("/w/p/.git").dir("/w/p/.ctxloom");
    let plan = project_plan(&tree, "/w/p", vec![]);
    assert_eq!(
        plan.ensure,
        [
            Ensure::Leaf {
                parent: "/w/p/.ctxloom".into(),
                name: "cache".into()
            },
            Ensure::Leaf {
                parent: "/w/p/.ctxloom".into(),
                name: "state".into()
            },
            Ensure::Leaf {
                parent: "/w/p/.git".into(),
                name: "hooks".into()
            },
        ]
    );
    let cache = at(&plan, "/w/p/.ctxloom/cache");
    assert_eq!(
        (cache.kind, cache.src.as_str()),
        (MountKind::PrivateState, "/w/p/.ctxloom/cache")
    );
    assert!(plan.mounts.iter().all(|m| m.dst != "/w/p/.ctxloom/project"));
}

/// Under a read-only mount an absent protected path needs no overlay and
/// nothing is ensured, since the child cannot create it there.
#[test]
fn an_absent_protected_path_under_a_read_only_mount_is_not_covered() {
    let tree = FakeTree::new()
        .dir("/p/.git/hooks")
        .dir("/p/.ctxloom")
        .dir("/h/.ctxloom/worktrees/x/agent");
    let plan = plan_in(
        &tree,
        RunShape::Worktree {
            checkout: "/h/.ctxloom/worktrees/x/agent",
            live: "/p",
        },
        vec![],
    )
    .unwrap();
    assert!(plan.mounts.iter().all(|m| m.dst != "/p/.ctxloom/cache"));
    assert!(plan.ensure.is_empty(), "{:?}", plan.ensure);
}

/// A checkout lacking a `.ctxloom` directory gets no private-state entries of
/// its own.
#[test]
fn a_checkout_without_a_ctxloom_directory_gets_no_private_state_entries() {
    let tree = project_tree(FakeTree::new(), "/p").dir("/h/.ctxloom/worktrees/x/agent");
    let plan = plan_in(
        &tree,
        RunShape::Worktree {
            checkout: "/h/.ctxloom/worktrees/x/agent",
            live: "/p",
        },
        vec![],
    )
    .unwrap();
    assert!(plan
        .mounts
        .iter()
        .all(|m| !m.dst.starts_with("/h/.ctxloom/worktrees") || m.kind == MountKind::Checkout));
}

/// An existing entry under the read-only live project is overlaid read-only,
/// and an ancestor already in a read-only mount needs no anchor.
#[test]
fn an_existing_entry_under_a_read_only_live_project_is_overlaid_and_there_is_no_anchor() {
    let tree = project_tree(FakeTree::new(), "/p").dir("/h/.ctxloom/worktrees/x/agent");
    let plan = plan_in(
        &tree,
        RunShape::Worktree {
            checkout: "/h/.ctxloom/worktrees/x/agent",
            live: "/p",
        },
        vec![],
    )
    .unwrap();
    assert_eq!(at(&plan, "/p").kind, MountKind::LiveProject);
    assert_eq!(at(&plan, "/p").access, Access::Ro);
    assert_eq!(at(&plan, "/p/.ctxloom/cache").access, Access::Ro);
    assert!(
        dsts(&plan, MountKind::Anchor).is_empty(),
        "an ancestor in a read-only mount needs none"
    );
}

/// A `.ctxloom` that is a symlink is refused, so a link cannot redirect the
/// protected overlays.
#[test]
fn a_symlinked_ctxloom_entry_in_the_project_is_refused() {
    let tree = FakeTree::new().dir("/w/p/.git/hooks").link("/w/p/.ctxloom");
    let err = plan_in(&tree, RunShape::Project { project: "/w/p" }, vec![]).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-path-symlink");
}

/// A hooks directory that is a symlink is refused.
#[test]
fn a_symlinked_hooks_dir_is_refused() {
    let tree = FakeTree::new().dir("/w/p/.git").link("/w/p/.git/hooks");
    let err = plan_in(&tree, RunShape::Project { project: "/w/p" }, vec![]).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-protected-path-symlink");
}

// ---- layers -----------------------------------------------------------

fn plan_with_secret(tree: &FakeTree, host: &str) -> Result<MountPlan, PlanRefusal> {
    let run = RunShape::Project { project: "/w/p" };
    let implicit = implicit_of(run);
    let layers = LayerMounts::ask(
        &[&crate::SecretFilesLayer::of(vec![(
            "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
            host.to_string(),
        )]) as &dyn MountLayer],
        &LayerAt {
            implicit: &implicit,
        },
        tree,
    )?;
    let chosen = Chosen {
        maps: ProjectMaps::of(vec![]),
        layers,
    };
    let set = sensitive();
    plan(
        &PlanInput {
            run,
            chosen: &chosen,
            private_state: &PATTERNS,
            sensitive: &set,
            home: HOME,
        },
        tree,
    )
}

/// A secret file mounts read-only at `/run/secrets/<NAME>`, not at its host
/// path.
#[test]
fn a_secret_file_is_planned_read_only_at_run_secrets_not_at_its_host_path() {
    let tree = home_tree(project_tree(FakeTree::new(), "/w/p")).file("/h/.config/secrets/t", "x");
    let plan = plan_with_secret(&tree, "/h/.config/secrets/t").expect("the plan");
    let mount = at(&plan, "/run/secrets/CLAUDE_CODE_OAUTH_TOKEN");
    assert_eq!(
        (mount.kind, mount.access, mount.src.as_str()),
        (MountKind::Layer, Access::Ro, "/h/.config/secrets/t")
    );
}

/// A secret file source lying inside the ctxloom home's sensitive entries is
/// refused.
#[test]
fn a_secret_file_inside_the_ctxloom_homes_sensitive_entries_is_refused() {
    let tree = home_tree(project_tree(FakeTree::new(), "/w/p"));
    let refused = plan_with_secret(&tree, &format!("{HOME}/config.yaml")).unwrap_err();
    assert!(
        matches!(refused, PlanRefusal::SourceInsideProtected { .. }),
        "{refused:?}"
    );
}

fn linked_worktree_tree() -> FakeTree {
    project_tree(FakeTree::new(), "/w/lp")
        .file("/w/lp/.git", "gitdir: /r/.git/worktrees/lp\n")
        .file("/r/.git/worktrees/lp/commondir", "../..\n")
        .dir("/r/.git/hooks")
}

/// A project whose `.git` is a file gets its common git directory mounted
/// writable by the git layer.
#[test]
fn a_gitfile_project_gets_its_common_git_dir_from_the_git_layer() {
    let plan = project_plan(&linked_worktree_tree(), "/w/lp", vec![]);
    let layer = at(&plan, "/r/.git");
    assert_eq!(
        (layer.kind, layer.access, layer.src.as_str(), layer.origin),
        (
            MountKind::Layer,
            Access::Rw,
            "/r/.git",
            Origin::Layer(crate::GitLayer.name())
        )
    );
}

/// The hooks of a layer-mounted git directory are read-only and one overlay
/// serves both git entries.
#[test]
fn the_layer_mounts_hooks_are_read_only_and_one_overlay_serves_both_git_entries() {
    let plan = project_plan(&linked_worktree_tree(), "/w/lp", vec![]);
    assert_eq!(dsts(&plan, MountKind::Hooks), ["/r/.git/hooks"]);
    assert_eq!(at(&plan, "/r/.git/hooks").access, Access::Ro);
}

/// Hooks absent in a layer-mounted git directory are listed for ensure and
/// planned as hooks mounts.
#[test]
fn the_layer_mounts_hooks_are_ensured_when_absent() {
    let tree = FakeTree::new()
        .file("/w/lp/.git", "gitdir: /r/.git/worktrees/lp\n")
        .file("/r/.git/worktrees/lp/commondir", "../..\n");
    let plan = project_plan(&tree, "/w/lp", vec![]);
    assert!(plan.ensure.contains(&Ensure::Leaf {
        parent: "/r/.git".into(),
        name: "hooks".into()
    }));
    assert_eq!(at(&plan, "/r/.git/hooks").kind, MountKind::Hooks);
}

/// In a worktree run the live project's git directory is writable inside the
/// read-only live project, with its hooks read-only.
#[test]
fn the_worktree_runs_live_git_dir_is_rw_inside_the_read_only_live_project() {
    let tree = project_tree(FakeTree::new(), "/p")
        .file(
            "/h/.ctxloom/worktrees/x/agent/.git",
            "gitdir: /p/.git/worktrees/agent\n",
        )
        .file("/p/.git/worktrees/agent/commondir", "../..\n");
    let plan = plan_in(
        &tree,
        RunShape::Worktree {
            checkout: "/h/.ctxloom/worktrees/x/agent",
            live: "/p",
        },
        vec![],
    )
    .unwrap();
    assert_eq!(at(&plan, "/p").access, Access::Ro);
    let git = at(&plan, "/p/.git");
    assert_eq!((git.kind, git.access), (MountKind::Layer, Access::Rw));
    assert_eq!(at(&plan, "/p/.git/hooks").access, Access::Ro);
}

/// A project with a plain `.git` directory needs no layer mount.
#[test]
fn a_git_directory_project_declares_no_layer_mount() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    assert!(dsts(&project_plan(&tree, "/w/p", vec![]), MountKind::Layer).is_empty());
}

/// A layer source that lies inside a protected path is refused.
#[test]
fn a_layer_source_inside_a_protected_path_is_refused() {
    // The checkout's gitdir lies in the live project's private state: outside
    // the rw checkout, so the git layer declares it.
    let tree = project_tree(FakeTree::new(), "/p")
        .file(
            "/h/.ctxloom/worktrees/x/agent/.git",
            "gitdir: /p/.ctxloom/cache/r.git\n",
        )
        .dir("/p/.ctxloom/cache/r.git");
    let err = plan_in(
        &tree,
        RunShape::Worktree {
            checkout: "/h/.ctxloom/worktrees/x/agent",
            live: "/p",
        },
        vec![],
    )
    .unwrap_err();
    assert_eq!(err.code(), "isolation-ports-source-inside-protected");
}

/// A map aimed at a layer's destination is dropped and announced with the layer
/// as its holder; the layer's writable mount stays.
#[test]
fn a_map_at_a_layer_destination_is_dropped_and_announced_with_holder_layer_git() {
    let tree = linked_worktree_tree();
    let plan = project_plan(&tree, "/w/lp", vec![ro("/r/.git")]);
    assert_eq!(
        plan.dropped,
        [DroppedMap {
            map: 0,
            holder: "layer:git".into(),
            why: plan.dropped[0].why.clone()
        }]
    );
    assert_eq!(at(&plan, "/r/.git").kind, MountKind::Layer);
    assert_eq!(at(&plan, "/r/.git").access, Access::Rw);
}

/// A read-only map above a layer source leaves the layer source writable,
/// listed after its ancestor.
#[test]
fn a_ro_map_containing_a_layer_source_leaves_it_rw() {
    let plan = project_plan(&linked_worktree_tree(), "/w/lp", vec![ro("/r")]);
    assert_eq!(at(&plan, "/r").access, Access::Ro);
    assert_eq!(at(&plan, "/r/.git").access, Access::Rw);
    let order: Vec<&str> = plan.mounts.iter().map(|m| m.dst.as_str()).collect();
    let pos = |d: &str| order.iter().position(|x| *x == d).unwrap();
    assert!(pos("/r") < pos("/r/.git"));
}

/// A map inside a layer source is kept as a mapped mount.
#[test]
fn a_map_inside_a_layer_source_stands() {
    let tree = linked_worktree_tree().dir("/r/.git/refs");
    let plan = project_plan(&tree, "/w/lp", vec![ro("/r/.git/refs")]);
    assert_eq!(at(&plan, "/r/.git/refs").kind, MountKind::Mapped);
}

// ---- maps -------------------------------------------------------------

/// An identity map of the project adds no second mount and is announced as
/// dropped, with the project as holder.
#[test]
fn an_identity_map_of_the_project_adds_no_second_mount_and_is_announced() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![ro("/w/p")]);
    assert_eq!(dsts(&plan, MountKind::Mapped), Vec::<&str>::new());
    assert_eq!(plan.dropped.len(), 1);
    assert_eq!(plan.dropped[0].holder, "project");
}

/// A read-only map above the project leaves the project itself writable.
#[test]
fn a_ro_map_containing_the_project_leaves_the_project_rw() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![ro("/w")]);
    assert_eq!(at(&plan, "/w").access, Access::Ro);
    assert_eq!(at(&plan, "/w/p").access, Access::Rw);
}

/// A map source that does not exist is refused, never created.
#[test]
fn a_missing_map_source_is_refused_and_not_created() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let err = plan_in(
        &tree,
        RunShape::Project { project: "/w/p" },
        vec![ro("/nope")],
    )
    .unwrap_err();
    assert_eq!(err.code(), "isolation-ports-map-source-missing");
}

/// A map source that is a file, not a directory, is refused.
#[test]
fn a_file_map_source_is_refused() {
    let tree = project_tree(FakeTree::new(), "/w/p").file("/f.txt", "x");
    let err = plan_in(
        &tree,
        RunShape::Project { project: "/w/p" },
        vec![ro("/f.txt")],
    )
    .unwrap_err();
    assert_eq!(err.code(), "isolation-ports-map-source-not-directory");
}

/// Two maps with the same target are refused as a duplicate.
#[test]
fn two_maps_sharing_a_target_are_refused() {
    let tree = project_tree(FakeTree::new(), "/w/p").dir("/a").dir("/b");
    let maps = vec![
        map("/a", Some("/data"), Access::Ro, HomeView::Masked),
        map("/b", Some("/data"), Access::Ro, HomeView::Masked),
    ];
    let err = plan_in(&tree, RunShape::Project { project: "/w/p" }, maps).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-map-target-duplicate");
}

/// A non-identity map may not take a reserved destination such as the project's
/// `.ctxloom` as its target.
#[test]
fn a_non_identity_map_target_equal_to_an_anchor_destination_is_refused() {
    let tree = project_tree(FakeTree::new(), "/w/p").dir("/a");
    let maps = vec![map(
        "/a",
        Some("/w/p/.ctxloom"),
        Access::Ro,
        HomeView::Masked,
    )];
    let err = plan_in(&tree, RunShape::Project { project: "/w/p" }, maps).unwrap_err();
    assert_eq!(err.code(), "isolation-ports-map-target-reserved");
}

/// A non-identity target may not lie under a reserved destination nor contain
/// one: equal is only the nearest way to meet it.
#[test]
fn a_non_identity_map_target_under_or_over_a_reserved_destination_is_refused() {
    for target in ["/w/p/inside", "/w"] {
        let tree = project_tree(FakeTree::new(), "/w/p").dir("/a");
        let maps = vec![map("/a", Some(target), Access::Ro, HomeView::Masked)];
        let err = plan_in(&tree, RunShape::Project { project: "/w/p" }, maps).unwrap_err();
        assert_eq!(
            err.code(),
            "isolation-ports-map-target-reserved",
            "{target}"
        );
    }
}

/// A map whose source is inside a protected path is refused.
#[test]
fn a_map_source_inside_a_protected_path_is_refused() {
    let tree = project_tree(FakeTree::new(), "/w/p").dir("/w/p/.ctxloom/cache/repos");
    let err = plan_in(
        &tree,
        RunShape::Project { project: "/w/p" },
        vec![rw("/w/p/.ctxloom/cache/repos")],
    )
    .unwrap_err();
    assert_eq!(err.code(), "isolation-ports-source-inside-protected");
}

/// A map that merely contains a protected path is allowed, and the protected
/// path gets its read-only overlay.
#[test]
fn a_map_containing_a_protected_path_is_not_refused_and_gets_the_overlay() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![rw("/w")]);
    assert_eq!(at(&plan, "/w/p/.ctxloom/cache").access, Access::Ro);
}

/// A non-identity map of the project carries the private-state and hooks
/// overlays at its own target.
#[test]
fn a_non_identity_map_of_the_project_gets_the_private_state_overlays_at_its_own_target() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let maps = vec![map("/w/p", Some("/mnt/p"), Access::Rw, HomeView::Masked)];
    let plan = project_plan(&tree, "/w/p", maps);
    let m = at(&plan, "/mnt/p/.ctxloom/cache");
    assert_eq!(
        (m.src.as_str(), m.access),
        ("/w/p/.ctxloom/cache", Access::Ro)
    );
    assert_eq!(at(&plan, "/mnt/p/.git/hooks").kind, MountKind::Hooks);
}

/// Mounts are ordered so each ancestor destination comes before its
/// descendants, so a later mount is not hidden by an earlier one.
#[test]
fn every_ancestor_destination_is_listed_before_its_descendants() {
    let tree = linked_worktree_tree().dir("/r/.git/refs");
    let plan = project_plan(&tree, "/w/lp", vec![ro("/r"), ro("/r/.git/refs")]);
    for (i, m) in plan.mounts.iter().enumerate() {
        for later in &plan.mounts[..i] {
            assert!(
                !std::path::Path::new(&later.dst).starts_with(&m.dst) || later.dst == m.dst,
                "{} listed before its ancestor {}",
                later.dst,
                m.dst
            );
        }
    }
}

/// No two planned mounts share a destination.
#[test]
fn no_two_planned_mounts_share_a_destination() {
    let tree = linked_worktree_tree();
    let plan = project_plan(&tree, "/w/lp", vec![ro("/r"), ro("/w")]);
    let mut seen = std::collections::BTreeSet::new();
    for m in &plan.mounts {
        assert!(seen.insert(m.dst.clone()), "{} twice", m.dst);
    }
}

// ---- the masks of the ctxloom home -----------------------------------

/// Any mount that covers the ctxloom home, by project, map of the home's parent
/// or map of the home, masks every sensitive entry, read-only or writable.
#[test]
fn a_mount_covering_the_ctxloom_home_masks_the_sensitive_set() {
    // The project at ~, a map of ~, a map of the ctxloom home: each ro and rw.
    let at_home = home_tree(project_tree(FakeTree::new(), "/h"));
    let elsewhere = home_tree(project_tree(FakeTree::new(), "/w/p"));
    assert_eq!(
        masked(&project_plan(&at_home, "/h", vec![])),
        every_sensitive_entry()
    );
    for access in [Access::Ro, Access::Rw] {
        for host in ["/h", HOME] {
            let plan = project_plan(
                &elsewhere,
                "/w/p",
                vec![map(host, None, access, HomeView::Masked)],
            );
            assert_eq!(masked(&plan), every_sensitive_entry(), "{host} {access:?}");
        }
    }
}

/// A mask is shaped as a file or a directory to match the entry it hides.
#[test]
fn a_mask_is_a_file_or_a_directory_as_the_entry_is() {
    let tree = home_tree(project_tree(FakeTree::new(), "/h"));
    let plan = project_plan(&tree, "/h", vec![]);
    let shape = |dst: &str| plan.masks.iter().find(|m| m.dst == dst).map(|m| m.shape);
    assert_eq!(shape(&format!("{HOME}/keys")), Some(MaskShape::Dir));
    assert_eq!(shape(&format!("{HOME}/ctxloom.db")), Some(MaskShape::File));
}

/// The daemon discovery file is hidden by masking its whole directory, not the
/// file by name.
#[test]
fn the_discovery_file_is_masked_through_its_directory() {
    let tree = home_tree(project_tree(FakeTree::new(), "/h"))
        .file(&format!("{HOME}/daemon/daemon.discovery"), "t");
    let plan = project_plan(&tree, "/h", vec![]);
    assert!(plan.masks.contains(&Mask {
        dst: format!("{HOME}/daemon"),
        shape: MaskShape::Dir
    }));
    assert!(plan
        .masks
        .iter()
        .all(|m| !m.dst.contains("daemon.discovery")));
}

/// A map of only a subdirectory of the home exposes just that and needs no
/// mask.
#[test]
fn a_map_naming_only_a_subdirectory_of_the_home_exposes_only_that() {
    let tree = home_tree(project_tree(FakeTree::new(), "/w/p")).dir("/h/docs");
    let plan = project_plan(&tree, "/w/p", vec![ro("/h/docs")]);
    assert!(plan.masks.is_empty());
}

/// A project elsewhere with no home map gets no home mount and no mask.
#[test]
fn no_map_for_the_home_adds_no_home_mount_and_no_mask_to_a_project_elsewhere() {
    let tree = home_tree(project_tree(FakeTree::new(), "/w/p"));
    let plan = project_plan(&tree, "/w/p", vec![]);
    assert!(plan.masks.is_empty());
    assert!(plan.mounts.iter().all(|m| !m.dst.starts_with("/h")));
}

/// A sensitive entry that does not exist is not masked and nothing is created
/// for it.
#[test]
fn an_absent_sensitive_entry_is_not_masked_and_nothing_is_created_for_it() {
    let tree = FakeTree::new()
        .dir("/w/p/.git/hooks")
        .dir(&format!("{HOME}/keys"))
        .file(&format!("{HOME}/ctxloom.db"), "x");
    let plan = project_plan(&tree, "/w/p", vec![ro("/h")]);
    assert_eq!(
        masked(&plan),
        [format!("{HOME}/ctxloom.db"), format!("{HOME}/keys")]
    );
}

/// A map saying `as-is` shows the ctxloom home unmasked.
#[test]
fn a_map_saying_as_is_shows_the_ctxloom_home_unmasked() {
    let tree = home_tree(project_tree(FakeTree::new(), "/w/p"));
    let plan = project_plan(
        &tree,
        "/w/p",
        vec![map("/h", None, Access::Ro, HomeView::AsIs)],
    );
    assert!(plan.masks.is_empty());
}

/// An `as-is` word applies only under its own map's target; the project's view
/// of the home stays masked.
#[test]
fn as_is_reaches_only_images_under_that_map() {
    // The project at ~ stays masked beside a non-identity as-is map of ~.
    let tree = home_tree(project_tree(FakeTree::new(), "/h"));
    let maps = vec![map("/h", Some("/mnt/h"), Access::Ro, HomeView::AsIs)];
    let plan = project_plan(&tree, "/h", maps);
    assert!(plan.masks.iter().any(|m| m.dst == format!("{HOME}/keys")));
    assert!(plan.masks.iter().all(|m| !m.dst.starts_with("/mnt/h")));
}

/// When an identity map is dropped, its `as-is` word goes with it and the home
/// stays masked.
#[test]
fn an_identity_map_of_a_project_at_home_drops_its_as_is_word_with_it() {
    let tree = home_tree(project_tree(FakeTree::new(), "/h"));
    let plan = project_plan(
        &tree,
        "/h",
        vec![map("/h", None, Access::Rw, HomeView::AsIs)],
    );
    assert_eq!(masked(&plan), every_sensitive_entry());
    assert_eq!(plan.dropped.len(), 1);
}

/// A map inside the keys directory is refused unless it explicitly says `as-
/// is`.
#[test]
fn a_map_inside_keys_is_refused_unless_it_says_as_is() {
    let tree = home_tree(project_tree(FakeTree::new(), "/w/p")).dir(&format!("{HOME}/keys/abc"));
    let inside = format!("{HOME}/keys/abc");
    let err = plan_in(
        &tree,
        RunShape::Project { project: "/w/p" },
        vec![ro(&inside)],
    )
    .unwrap_err();
    assert_eq!(err.code(), "isolation-ports-source-inside-protected");
    let plan = project_plan(
        &tree,
        "/w/p",
        vec![map(&inside, None, Access::Ro, HomeView::AsIs)],
    );
    assert_eq!(at(&plan, &inside).kind, MountKind::Mapped);
}

// ---- the anchors ------------------------------------------------------

/// A `.ctxloom` directory inside a writable mount is anchored writable at its
/// own path, hiding nothing.
#[test]
fn the_ctxloom_directory_inside_a_writable_mount_is_anchored_and_hides_nothing() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![]);
    let anchor = at(&plan, "/w/p/.ctxloom");
    assert_eq!(
        (
            anchor.kind,
            anchor.access,
            anchor.src.as_str(),
            anchor.origin
        ),
        (
            MountKind::Anchor,
            Access::Rw,
            "/w/p/.ctxloom",
            Origin::Ctxloom
        )
    );
}

/// Nothing under `.git` gets an anchor.
#[test]
fn nothing_in_git_is_anchored() {
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![]);
    assert!(dsts(&plan, MountKind::Anchor)
        .iter()
        .all(|d| !d.contains(".git")));
}

/// A writable map of the home anchors each directory between it and the
/// project, plus the ctxloom home.
#[test]
fn a_rw_map_of_the_home_anchors_every_directory_between_it_and_the_project() {
    let tree = home_tree(project_tree(FakeTree::new(), "/h/work/p"));
    let plan = project_plan(&tree, "/h/work/p", vec![rw("/h")]);
    let mut anchors = dsts(&plan, MountKind::Anchor);
    anchors.sort();
    assert_eq!(anchors, ["/h/.ctxloom", "/h/work", "/h/work/p/.ctxloom"]);
}

/// A read-only map of the home needs no anchor for the ctxloom home, only for
/// the project's `.ctxloom`.
#[test]
fn a_ro_map_of_the_home_needs_no_anchor_for_the_ctxloom_home() {
    let tree = home_tree(project_tree(FakeTree::new(), "/h/work/p"));
    let plan = project_plan(&tree, "/h/work/p", vec![ro("/h")]);
    let mut anchors = dsts(&plan, MountKind::Anchor);
    anchors.sort();
    assert_eq!(anchors, ["/h/work/p/.ctxloom"]);
}

/// The ctxloom home is anchored when a writable holder covers it.
#[test]
fn the_ctxloom_home_is_anchored_under_a_writable_holder() {
    let tree = home_tree(project_tree(FakeTree::new(), "/h"));
    let plan = project_plan(&tree, "/h", vec![]);
    assert_eq!(dsts(&plan, MountKind::Anchor), ["/h/.ctxloom"]);
}

/// Anchors are computed after dropped identity maps are removed, so a dropped
/// map above the project anchors nothing.
#[test]
fn an_anchor_is_computed_on_the_deduped_list() {
    // A dropped identity map above the project anchors nothing.
    let tree = project_tree(FakeTree::new(), "/w/p");
    let plan = project_plan(&tree, "/w/p", vec![rw("/w/p")]);
    assert_eq!(dsts(&plan, MountKind::Anchor), ["/w/p/.ctxloom"]);
}

// ---- the planner writes nothing --------------------------------------

/// Planning only lists what to ensure and never writes to the host.
#[test]
fn the_planner_writes_nothing_to_the_host() {
    // FakeTree panics on ensure_dir and ensure_marker; every test above
    // reaches the plan through it, and an ensure list is only a list.
    let tree = FakeTree::new().dir("/w/p/.git").dir("/w/p/.ctxloom");
    let plan = project_plan(&tree, "/w/p", vec![]);
    assert!(!plan.ensure.is_empty());
}
