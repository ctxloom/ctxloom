//! The daemon names the store's file and the seal keys' directory to the
//! planner, so a container never sees either.

use std::path::Path;
use std::sync::Arc;

use isolation_ports::{FakeTree, ProjectMaps, RunShape};

use super::mount_selection;

const HOME: &str = "/h/.ctxloom";

/// The planner masks the store's database file and the seal keys directory under their owners'
/// names, so a container never sees either.
#[test]
fn the_stores_file_and_the_seal_keys_directory_are_masked_by_their_owners_names() {
    let tree = FakeTree::new()
        .dir("/h/.git/hooks")
        .dir("/h/.ctxloom")
        .file(&format!("{HOME}/{}", ctxloom_store_sqlite::FILE_NAME), "x")
        .dir(&format!("{HOME}/{}", ctxloom_sealing::KEYS_DIR));
    let planned = mount_selection(Path::new(HOME), Arc::new(tree))
        .check(
            RunShape::Project { project: "/h" },
            ProjectMaps::empty(),
            None,
            &[],
        )
        .expect("plan");
    let masked: Vec<&str> = planned.plan.masks.iter().map(|m| m.dst.as_str()).collect();
    assert!(
        masked.contains(&format!("{HOME}/ctxloom.db").as_str()),
        "{masked:?}"
    );
    assert!(
        masked.contains(&format!("{HOME}/keys").as_str()),
        "{masked:?}"
    );
}

/// A container child on a machine with no container engine is refused with the no-engine reason and
/// started nowhere.
#[test]
fn a_container_child_on_a_machine_with_no_engine_is_refused_and_started_nowhere() {
    use ctxloom_compose::container_launcher::errmsg;
    use run_ports::{Launch, LaunchKind, RunnerLauncher, Stdio, TurnCommand};

    let rooted = file_system::Rooted::temp().expect("a root");
    let empty = rooted.root().display().to_string();
    let fs: Arc<dyn file_system::Fs> = Arc::new(rooted);
    let env = Arc::new(process_env::EnvSnapshot::of([("PATH", empty.as_str())]));
    let launcher = super::container_launcher((Path::new(HOME), Path::new(HOME)), &fs, &env, 0);
    let launch = Launch::new(
        LaunchKind::Child,
        "opencode",
        Stdio::Acp,
        TurnCommand {
            program: "/bin/true".to_string(),
            args: vec![],
            env: Default::default(),
            stdin: Vec::new(),
            cwd: Some("/w/p".to_string()),
        },
    );
    let refused = launcher.start_child(&launch).unwrap_err();
    assert_eq!(refused.detail, errmsg::NO_ENGINE);
}

/// With no container engine there is no container to remove for a lost run, so the release answers
/// "nothing".
#[test]
fn a_machine_with_no_engine_has_no_container_to_remove_for_a_lost_run() {
    use isolation_ports::ContainerReleased;

    let rooted = file_system::Rooted::temp().expect("a root");
    let empty = rooted.root().display().to_string();
    let fs: Arc<dyn file_system::Fs> = Arc::new(rooted);
    let env = Arc::new(process_env::EnvSnapshot::of([("PATH", empty.as_str())]));
    let released = super::container_releases(Path::new(HOME), &fs, &env).release("run1");
    assert_eq!(released, ContainerReleased::Nothing);
}
