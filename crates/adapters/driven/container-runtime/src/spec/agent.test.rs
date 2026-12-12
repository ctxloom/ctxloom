//! The agent's spec: a mount plan rendered to the engine's argv, and the
//! proofs `validate` makes on that argv. Every plan here is the planner's own
//! output over a fake host tree; a violation is a plan edited by hand.

use std::path::PathBuf;

use coded_diagnostic::Diagnostic;
use isolation_ports::{
    plan, Access, Chosen, FakeTree, GitLayer, HomeView, ImplicitMount, LayerAt, LayerMounts, Mask,
    MaskShape, MountKind as Kind, MountLayer, MountPlan, PlanInput, PlannedMount, ProjectMaps,
    Protected, RunShape, SensitiveSet, UserMap,
};

use super::*;
use crate::spec::{Flavour, Violation, Why};

const HOME: &str = "/h/.ctxloom";
const PATTERNS: [&str; 4] = ["/cache", "/project-id", "/state", "*.lock"];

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

fn tree(project: &str) -> FakeTree {
    let mut tree = FakeTree::new()
        .dir(&format!("{project}/.git/hooks"))
        .dir(&format!("{project}/.ctxloom/cache"))
        .dir(&format!("{project}/.ctxloom/state"))
        .file(&format!("{project}/.ctxloom/project"), "calm-otter")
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

fn map(host: &str, access: Access, home: HomeView) -> UserMap {
    UserMap::chosen_in_home_layer(host.to_string(), None, access, home)
}

/// The planner's plan and the choices it was made from.
fn planned(tree: &FakeTree, project: &str, maps: Vec<UserMap>) -> (MountPlan, Chosen) {
    let implicit = vec![ImplicitMount {
        host: project.to_string(),
        access: Access::Rw,
    }];
    let layers = LayerMounts::ask(
        &[&GitLayer as &dyn MountLayer],
        &LayerAt {
            implicit: &implicit,
        },
        tree,
    )
    .expect("layers");
    let chosen = Chosen {
        maps: ProjectMaps::of(maps),
        layers,
    };
    let set = sensitive();
    let mounts = plan(
        &PlanInput {
            run: RunShape::Project { project },
            chosen: &chosen,
            private_state: &PATTERNS,
            sensitive: &set,
            home: HOME,
        },
        tree,
    )
    .expect("plan");
    (mounts, chosen)
}

fn agent_of(cli: Cli, plan: MountPlan) -> Result<ContainerSpec, SpecRefusal> {
    ContainerSpec::agent(AgentSpec {
        cli,
        ownership: Ownership::Rootless,
        user: Ids {
            uid: 1000,
            gid: 1000,
        },
        selinux_enforcing: false,
        name: "ctxloom-amber-owl".to_string(),
        run: "run1".to_string(),
        session: "sess1".to_string(),
        home: HOME.to_string(),
        image: "ctxloom-agent:latest".to_string(),
        workdir: "/w/p".to_string(),
        program: "/ctxloom".to_string(),
        args: vec![],
        env: vec!["HOME".to_string()],
        literal_env: vec![],
        plan,
        cover: Some(PathBuf::from(format!("{HOME}/daemon/cover"))),
        interactive: true,
        tty: false,
        network: Network::default(),
        daemon_ports: vec![],
    })
}

fn agent(cli: Cli, plan: &MountPlan) -> ContainerSpec {
    agent_of(cli, plan.clone()).expect("a spec")
}

fn check(cli: Cli, plan: &MountPlan, chosen: &Chosen) -> Result<(), Violation> {
    agent(cli, plan).validate(chosen, &Protected::of_plan(plan, HOME))
}

fn why(result: Result<(), Violation>) -> Why {
    result.expect_err("refused").why
}

fn argv(cli: Cli, plan: &MountPlan) -> String {
    agent(cli, plan).argv(Flavour::Linux).as_slice().join(" ")
}

fn without(plan: &MountPlan, dst: &str) -> MountPlan {
    let mut edited = plan.clone();
    edited.mounts.retain(|m| m.dst != dst);
    edited
}

fn mount_at<'a>(plan: &'a mut MountPlan, dst: &str) -> &'a mut PlannedMount {
    plan.mounts
        .iter_mut()
        .find(|m| m.dst == dst)
        .expect("mount")
}

// ---- rendering ---------------------------------------------------------

fn planned_with_secret(host: &str) -> (MountPlan, Chosen) {
    let tree = tree("/w/p").file(host, "fake");
    let implicit = vec![ImplicitMount {
        host: "/w/p".to_string(),
        access: Access::Rw,
    }];
    let layers = LayerMounts::ask(
        &[&isolation_ports::SecretFilesLayer::of(vec![(
            "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
            host.to_string(),
        )]) as &dyn MountLayer],
        &LayerAt {
            implicit: &implicit,
        },
        &tree,
    )
    .expect("layers");
    let chosen = Chosen {
        maps: ProjectMaps::of(vec![]),
        layers,
    };
    let set = sensitive();
    let mounts = plan(
        &PlanInput {
            run: RunShape::Project { project: "/w/p" },
            chosen: &chosen,
            private_state: &PATTERNS,
            sensitive: &set,
            home: HOME,
        },
        &tree,
    )
    .expect("plan");
    (mounts, chosen)
}

/// The project's committed marker renders as a read-only bind of the file over itself, listed
/// after the read-write project mount it overlays, and validates on both clis (R-sandbox-marker:
/// only `ctxloom project remint`, outside the container, changes it).
#[test]
fn the_projects_marker_renders_as_a_read_only_bind_after_the_project_mount() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let marker = "--mount type=bind,src=/w/p/.ctxloom/project,dst=/w/p/.ctxloom/project,ro";
    for cli in [Cli::Podman, Cli::Docker] {
        let text = argv(cli, &plan);
        let project = text
            .find("--mount type=bind,src=/w/p,dst=/w/p ")
            .unwrap_or_else(|| panic!("the project's mount: {text}"));
        let at = text
            .find(marker)
            .unwrap_or_else(|| panic!("the marker's read-only bind: {text}"));
        assert!(project < at, "layered after the project's: {text}");
        assert_eq!(check(cli, &plan, &chosen), Ok(()), "{cli:?}");
    }
}

/// A secret file layer renders as a read-only bind at /run/secrets/NAME without exposing its
/// contents, validates on both clis, and is refused if shown anywhere else.
#[test]
fn a_secret_file_renders_as_a_read_only_bind_at_run_secrets_and_validates() {
    let (plan, chosen) = planned_with_secret("/s/token");
    for cli in [Cli::Podman, Cli::Docker] {
        let text = argv(cli, &plan);
        assert!(
            text.contains(
                "--mount type=bind,src=/s/token,dst=/run/secrets/CLAUDE_CODE_OAUTH_TOKEN,ro"
            ),
            "{text}"
        );
        assert!(!text.contains("fake"), "{text}");
        assert_eq!(check(cli, &plan, &chosen), Ok(()), "{cli:?}");
    }
    // a secret mount shown anywhere but where its layer declared is refused
    let mut moved = plan.clone();
    mount_at(&mut moved, "/run/secrets/CLAUDE_CODE_OAUTH_TOKEN").dst = "/etc/token".to_string();
    assert_eq!(
        why(check(Cli::Podman, &moved, &chosen)),
        Why::MountNotChosen
    );
}

/// A planned project renders its project mount writable and its protected paths read-only,
/// and validates on both podman and docker.
#[test]
fn a_plan_renders_every_mount_ro_where_planned_and_validates_on_both_clis() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    for cli in [Cli::Podman, Cli::Docker] {
        let text = argv(cli, &plan);
        assert!(
            text.contains("--mount type=bind,src=/w/p,dst=/w/p -"),
            "{text}"
        );
        assert!(
            text.contains("--mount type=bind,src=/w/p/.ctxloom/cache,dst=/w/p/.ctxloom/cache,ro"),
            "{text}"
        );
        assert_eq!(check(cli, &plan, &chosen), Ok(()), "{cli:?}");
    }
}

/// Env variables are rendered by name only, with interactive and the image and program at the
/// end.
#[test]
fn the_env_names_are_rendered_without_values_and_the_create_flags_follow() {
    let (plan, _) = planned(&tree("/w/p"), "/w/p", vec![]);
    let text = argv(Cli::Podman, &plan);
    assert!(text.contains(" -e HOME "), "{text}");
    assert!(text.contains(" -i "), "{text}");
    assert!(text.ends_with("ctxloom-agent:latest /ctxloom"), "{text}");
}

/// Podman renders all masks as one colon-joined mask option over the container paths, with no
/// tmpfs.
#[test]
fn podman_renders_one_mask_option_with_the_container_paths() {
    let (plan, chosen) = planned(&tree("/h"), "/h", vec![]);
    let text = argv(Cli::Podman, &plan);
    let list: Vec<String> = plan.masks.iter().map(|m| m.dst.clone()).collect();
    assert_eq!(text.matches("--security-opt mask=").count(), 1, "{text}");
    assert!(
        text.contains(&format!("--security-opt mask={}", list.join(":"))),
        "{text}"
    );
    assert!(!text.contains("type=tmpfs"));
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
}

/// Docker has no mask option, so a masked file is covered by a read-only bind of the cover
/// file and a masked directory by a read-only tmpfs.
#[test]
fn docker_renders_a_cover_file_bind_for_a_file_and_a_readonly_tmpfs_for_a_directory() {
    let (plan, chosen) = planned(&tree("/h"), "/h", vec![]);
    let text = argv(Cli::Docker, &plan);
    assert!(!text.contains("mask="), "{text}");
    assert!(
        text.contains(&format!(
            "--mount type=bind,src={HOME}/daemon/cover,dst={HOME}/ctxloom.db,ro"
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!("--mount type=tmpfs,dst={HOME}/keys,readonly")),
        "{text}"
    );
    assert_eq!(check(Cli::Docker, &plan, &chosen), Ok(()));
}

/// The daemon discovery file is hidden by masking its directory, and its name never appears
/// in the argv.
#[test]
fn the_discovery_file_is_masked_through_its_directory_on_both_clis() {
    let (plan, _) = planned(&tree("/h"), "/h", vec![]);
    for cli in [Cli::Podman, Cli::Docker] {
        let text = argv(cli, &plan);
        assert!(text.contains(&format!("{HOME}/daemon")), "{text}");
        assert!(!text.contains("daemon.discovery"), "{text}");
    }
}

/// A mask path containing a colon cannot be rendered in podman's colon-joined option and is
/// refused there, while docker accepts it.
#[test]
fn a_mask_path_with_a_colon_is_refused_on_podman() {
    let (mut plan, _) = planned(&tree("/w/p"), "/w/p", vec![]);
    plan.masks.push(Mask {
        dst: "/odd:path".to_string(),
        shape: MaskShape::Dir,
    });
    let err = agent_of(Cli::Podman, plan.clone()).expect_err("unrenderable");
    assert_eq!(err.code(), "container-runtime-mask-path-unrenderable");
    assert!(agent_of(Cli::Docker, plan).is_ok());
}

/// Masking a file on docker without a cover file to bind over it is refused as cover-missing.
#[test]
fn a_file_mask_on_docker_without_a_cover_file_is_refused() {
    let (plan, _) = planned(&tree("/h"), "/h", vec![]);
    let spec = ContainerSpec::agent(AgentSpec {
        cover: None,
        ..agent_fields(Cli::Docker, plan)
    });
    assert_eq!(
        spec.expect_err("no cover").code(),
        "container-runtime-mask-cover-missing"
    );
}

fn agent_fields(cli: Cli, plan: MountPlan) -> AgentSpec {
    AgentSpec {
        cli,
        ownership: Ownership::Rootless,
        user: Ids {
            uid: 1000,
            gid: 1000,
        },
        selinux_enforcing: false,
        name: "n".to_string(),
        run: "r".to_string(),
        session: "s".to_string(),
        home: HOME.to_string(),
        image: "i".to_string(),
        workdir: "/w/p".to_string(),
        program: "/p".to_string(),
        args: vec![],
        env: vec![],
        literal_env: vec![],
        plan,
        cover: None,
        interactive: false,
        tty: false,
        network: Network::default(),
        daemon_ports: vec![],
    }
}

/// A path variable such as HOME may be given a literal value, rendered as NAME=value, and
/// validates.
#[test]
fn a_path_variable_is_rendered_as_a_literal_and_judged_allowed() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let spec = ContainerSpec::agent(AgentSpec {
        literal_env: vec![("HOME".to_string(), "/w/p/.h".to_string())],
        ..agent_fields(Cli::Podman, plan)
    })
    .expect("a path variable");
    let argv = spec.argv(Flavour::Linux);
    assert!(argv
        .as_slice()
        .windows(2)
        .any(|w| w == ["-e", "HOME=/w/p/.h"]));
    assert_eq!(spec.validate(&chosen, &Protected::empty()), Ok(()));
}

/// A literal value for a name that is not a path variable is refused, and the secret does not
/// appear in the error.
#[test]
fn a_literal_for_a_name_that_is_no_path_variable_is_refused() {
    let (plan, _) = planned(&tree("/w/p"), "/w/p", vec![]);
    let refused = ContainerSpec::agent(AgentSpec {
        literal_env: vec![("OPENAI_API_KEY".to_string(), "sk-secret".to_string())],
        ..agent_fields(Cli::Podman, plan)
    })
    .expect_err("a credential is never a literal");
    assert_eq!(refused.code(), "container-runtime-literal-env-not-allowed");
    assert!(!format!("{refused:?}{refused}").contains("sk-secret"));
}

/// Validation refuses an argv in which a credential is passed as NAME=value, without echoing
/// the value.
#[test]
fn a_credential_rendered_as_name_equals_value_is_refused_by_validate() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let spec = ContainerSpec::agent(agent_fields(Cli::Podman, plan)).expect("spec");
    let mut argv = spec.argv(Flavour::Linux).as_slice().to_vec();
    argv.splice(
        1..1,
        ["-e".to_string(), "OPENAI_API_KEY=sk-secret".to_string()],
    );
    let found = spec
        .validate_argv(&argv, &chosen, &Protected::empty())
        .expect_err("refused");
    assert_eq!(found.why, Why::EnvCarriesValue);
    assert!(!found.to_string().contains("sk-secret"));
}

// ---- the proofs ---------------------------------------------------------

/// A mount source that is not in canonical form (doubled or trailing slashes) is refused.
#[test]
fn a_src_that_is_not_canonical_is_refused() {
    let (mut plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    mount_at(&mut plan, "/w/p").src = "/w//p/".to_string();
    assert_eq!(
        why(check(Cli::Podman, &plan, &chosen)),
        Why::SourceNotCanonical
    );
}

/// A mount that no user map or layer declaration chose is refused as not chosen, so the plan
/// cannot add mounts the user did not ask for.
#[test]
fn a_mapped_mount_without_a_user_map_is_refused_and_a_layer_mount_without_a_declaration_is_refused()
{
    let t = tree("/w/lp")
        .dir("/data")
        .file("/w/lp/.git", "gitdir: /r/.git\n")
        .dir("/r/.git/hooks");
    let (plan, chosen) = planned(
        &t,
        "/w/lp",
        vec![map("/data", Access::Ro, HomeView::Masked)],
    );
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
    let no_maps = Chosen {
        maps: ProjectMaps::empty(),
        layers: chosen.layers.clone(),
    };
    assert_eq!(
        why(check(Cli::Podman, &plan, &no_maps)),
        Why::MountNotChosen
    );
    let no_layers = Chosen {
        maps: chosen.maps.clone(),
        layers: LayerMounts::empty(),
    };
    assert_eq!(
        why(check(Cli::Podman, &plan, &no_layers)),
        Why::MountNotChosen
    );
}

/// A protected path under a mount that has no overlay is refused as overlay-missing, naming
/// the path.
#[test]
fn a_rendered_argv_missing_an_overlay_for_a_protected_path_under_a_mount_is_refused() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let edited = without(&plan, "/w/p/.ctxloom/state");
    let spec = agent(Cli::Podman, &edited);
    let found = spec
        .validate(&chosen, &Protected::of_plan(&plan, HOME))
        .expect_err("missing overlay");
    assert_eq!(
        (found.why, found.token.as_str()),
        (Why::OverlayMissing, "/w/p/.ctxloom/state")
    );
}

/// An overlay of a protected path mounted writable instead of read-only is refused.
#[test]
fn an_overlay_with_the_wrong_mode_is_refused() {
    let (mut plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    mount_at(&mut plan, "/w/p/.ctxloom/cache").access = Access::Rw;
    assert_eq!(why(check(Cli::Podman, &plan, &chosen)), Why::OverlayMode);
}

/// An overlay at a path that does not exist on the host is refused.
#[test]
fn an_overlay_at_an_absent_path_is_refused() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let mut protected = Protected::of_plan(&plan, HOME);
    protected.overlays.retain(|h| h != "/w/p/.ctxloom/state");
    protected.absent.push("/w/p/.ctxloom/state".to_string());
    let found = agent(Cli::Podman, &plan)
        .validate(&chosen, &protected)
        .expect_err("refused");
    assert_eq!(found.why, Why::OverlayAtAbsent);
}

/// When a mount covers the ctxloom home, a missing mask over a sensitive path such as keys is
/// refused, either as differing from the plan's masks or as missing.
#[test]
fn a_rendered_argv_missing_a_mask_under_a_mount_covering_the_ctxloom_home_is_refused() {
    let (mut plan, chosen) = planned(&tree("/h"), "/h", vec![]);
    let protected = Protected::of_plan(&plan, HOME);
    plan.masks.retain(|m| !m.dst.ends_with("/keys"));
    let found = agent(Cli::Podman, &plan)
        .validate(&chosen, &protected)
        .expect_err("refused");
    assert_eq!(found.why, Why::MaskNotThePlans);
    let mut protected = protected;
    protected.masks = plan.masks.clone();
    let found = agent(Cli::Podman, &plan)
        .validate(&chosen, &protected)
        .expect_err("refused");
    assert_eq!(
        (found.why, found.token.as_str()),
        (Why::MaskMissing, "/h/.ctxloom/keys")
    );
}

/// A mask laid over another mount's destination is refused.
#[test]
fn a_mask_over_another_mounts_destination_is_refused() {
    let (mut plan, chosen) = planned(&tree("/h"), "/h", vec![]);
    plan.masks.push(Mask {
        dst: "/h/.ctxloom/cache".to_string(),
        shape: MaskShape::Dir,
    });
    let found = agent(Cli::Podman, &plan)
        .validate(&chosen, &Protected::of_plan(&plan, HOME))
        .expect_err("refused");
    assert_eq!(found.why, Why::MaskOverMount);
}

/// A map that shows the home as-is needs no mask, and the plan validates without one.
#[test]
fn a_map_saying_as_is_needs_no_mask_under_it() {
    let (plan, chosen) = planned(
        &tree("/w/p"),
        "/w/p",
        vec![map("/h", Access::Ro, HomeView::AsIs)],
    );
    assert!(plan.masks.is_empty());
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
}

/// A missing anchor mount for an ancestor of a protective mount is refused, naming the
/// ancestor.
#[test]
fn a_rendered_argv_missing_an_anchor_for_an_ancestor_of_a_protective_mount_is_refused() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let edited = without(&plan, "/w/p/.ctxloom");
    let found = agent(Cli::Podman, &edited)
        .validate(&chosen, &Protected::of_plan(&plan, HOME))
        .expect_err("refused");
    assert_eq!(
        (found.why, found.token.as_str()),
        (Why::AnchorMissing, "/w/p/.ctxloom")
    );
}

/// A writable map over the home plans and validates on both clis, and removing an
/// intermediate anchor is refused.
#[test]
fn a_rw_home_map_plans_and_then_validates() {
    let t = tree("/h/work/p");
    let (plan, chosen) = planned(
        &t,
        "/h/work/p",
        vec![map("/h", Access::Rw, HomeView::Masked)],
    );
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
    assert_eq!(check(Cli::Docker, &plan, &chosen), Ok(()));
    let edited = without(&plan, "/h/work");
    let found = agent(Cli::Podman, &edited)
        .validate(&chosen, &Protected::of_plan(&plan, HOME))
        .expect_err("refused");
    assert_eq!(
        (found.why, found.token.as_str()),
        (Why::AnchorMissing, "/h/work")
    );
}

/// A mount that protects nothing under a writable map needs no anchors above it.
#[test]
fn a_non_protective_mount_under_a_rw_map_needs_no_anchor() {
    let t = tree("/w/lp")
        .file("/w/lp/.git", "gitdir: /r/x/y.git\n")
        .dir("/r/x/y.git/hooks");
    let (plan, chosen) = planned(&t, "/w/lp", vec![map("/r", Access::Rw, HomeView::Masked)]);
    assert!(plan
        .mounts
        .iter()
        .any(|m| m.kind == Kind::Layer && m.dst == "/r/x/y.git"));
    assert!(plan.mounts.iter().all(|m| m.dst != "/r/x"));
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
}

/// Two mounts at one destination in the rendered argv are refused.
#[test]
fn a_rendered_argv_with_two_mounts_at_one_destination_is_refused() {
    let (mut plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let again = plan.mounts[1].clone();
    plan.mounts.push(again);
    assert_eq!(
        why(check(Cli::Podman, &plan, &chosen)),
        Why::DestinationTwice
    );
}

/// A mount listed before its ancestor is refused, since the later ancestor would hide it.
#[test]
fn a_rendered_argv_listing_a_descendant_before_its_ancestor_is_refused() {
    let (mut plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    plan.mounts.reverse();
    let found = why(check(Cli::Podman, &plan, &chosen));
    assert_eq!(found, Why::AncestorAfterDescendant);
}

/// An overlay or anchor whose source is not derived from its enclosing mount's source is
/// refused.
#[test]
fn a_rendered_argv_with_an_overlay_or_anchor_source_not_derived_from_its_mount_is_refused() {
    let (mut plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    mount_at(&mut plan, "/w/p/.ctxloom/cache").src = "/w/other/cache".to_string();
    assert_eq!(
        why(check(Cli::Podman, &plan, &chosen)),
        Why::SourceNotDerived
    );
    let (mut plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    mount_at(&mut plan, "/w/p/.ctxloom").src = "/elsewhere".to_string();
    assert_eq!(
        why(check(Cli::Podman, &plan, &chosen)),
        Why::SourceNotDerived
    );
}

/// Overlay sources under a map that remaps host to a different target derive from that map
/// and validate.
#[test]
fn a_session_directory_style_overlay_under_a_non_identity_map_derives_from_that_map() {
    let t = tree("/w/p");
    let moved = UserMap::chosen_in_home_layer(
        "/w/p".to_string(),
        Some("/mnt/p".to_string()),
        Access::Rw,
        HomeView::Masked,
    );
    let (plan, chosen) = planned(&t, "/w/p", vec![moved]);
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
}

/// A protected path that does not exist and is shown by no mount needs no overlay; only a
/// mount at that path would be refused.
#[test]
fn a_protected_path_that_is_absent_and_shown_by_no_mount_is_no_refusal() {
    let (plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let edited = without(&plan, "/w/p/.ctxloom/state");
    let mut protected = Protected::of_plan(&plan, HOME);
    protected.overlays.retain(|h| h != "/w/p/.ctxloom/state");
    protected.absent.push("/w/p/.ctxloom/state".to_string());
    assert_eq!(
        agent(Cli::Podman, &edited).validate(&chosen, &protected),
        Ok(())
    );
}

/// A masked map over the home is refused when a mask is missing, since otherwise the ctxloom
/// home shows through it.
#[test]
fn a_masked_map_over_the_home_is_refused_when_its_mask_is_missing() {
    let t = tree("/h/work/p");
    let (mut plan, chosen) = planned(
        &t,
        "/h/work/p",
        vec![map("/h", Access::Rw, HomeView::Masked)],
    );
    let mut protected = Protected::of_plan(&plan, HOME);
    plan.masks.retain(|m| !m.dst.ends_with("/keys"));
    protected.masks = plan.masks.clone();
    let found = agent(Cli::Podman, &plan)
        .validate(&chosen, &protected)
        .expect_err("refused");
    assert_eq!(
        (found.why, found.token.as_str()),
        (Why::MaskMissing, "/h/.ctxloom/keys")
    );
}

/// A project mount under a writable map needs each of its ancestors anchored, however many
/// anchors the plan already lists above it.
#[test]
fn a_project_under_a_rw_map_is_protective_and_needs_its_ancestors_anchored() {
    let bare = FakeTree::new().dir("/r/a/b/p/.git/hooks");
    let (plan, chosen) = planned(
        &bare,
        "/r/a/b/p",
        vec![map("/r", Access::Rw, HomeView::Masked)],
    );
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
    let edited = without(&plan, "/r/a/b");
    let found = agent(Cli::Podman, &edited)
        .validate(&chosen, &Protected::of_plan(&plan, HOME))
        .expect_err("refused");
    assert_eq!(
        (found.why, found.token.as_str()),
        (Why::AnchorMissing, "/r/a/b")
    );
}

/// A checkout mounted under a project that has no user map above it is not protective and
/// needs no anchor.
#[test]
fn a_checkout_under_a_project_and_no_map_needs_no_anchor() {
    let (mut plan, chosen) = planned(&tree("/w/p"), "/w/p", vec![]);
    let mut nested = mount_at(&mut plan, "/w/p").clone();
    nested.kind = Kind::Checkout;
    nested.src = "/w/p/sub/co".to_string();
    nested.dst = "/w/p/sub/co".to_string();
    plan.mounts.push(nested);
    assert_eq!(check(Cli::Podman, &plan, &chosen), Ok(()));
}
