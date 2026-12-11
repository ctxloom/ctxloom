//! The `container` verbs' composition: the registered companions' tooling
//! (only a registered companion is run), the engines asked about, and the
//! runtime the engine is found on.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use client_args::Flags;
use isolation_ports::Companions;
use process_env::EnvSnapshot;

use isolation_ports::Backends;

use super::{ConfiguredEngines, RegisteredCompanions};
use crate::fixtures::{fs, mkdirs, put_mode, root, runs_scripts};

const LOADOUT: &str =
    "#!/bin/sh\ncase \"$1\" in\n  loadout) printf 'init:\\n  tooling: \"acme-tools\"\\n';;\nesac\n";

/// A home and a `bin` directory holding the companions `names`, on the PATH
/// of the environment the companions run in.
fn registered(names: &[&str], register: &[&str]) -> (file_system::Rooted, RegisteredCompanions) {
    let temp = root();
    let dir: PathBuf = temp.root().to_path_buf();
    let (home, work, bin) = (dir.join("home"), dir.join("work"), dir.join("bin"));
    for d in [&home, &work, &bin] {
        mkdirs(d);
    }
    for name in names {
        fixture_program::install_program(
            &*fs(),
            &bin.join(format!("ctxloom-companion-{name}")),
            LOADOUT,
        )
        .unwrap();
    }
    let base = crate::fixtures::host_snapshot();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = Arc::new(EnvSnapshot::from_parts(
        base.flavor(),
        Ok(work),
        base.temp_dir().to_path_buf(),
        vec![
            (crate::fixtures::home_var().into(), home.into_os_string()),
            ("PATH".into(), path.into()),
        ],
    ));
    let wiring = crate::Wiring::new(env).unwrap();
    let library = Rc::new(crate::library_build::build(&wiring).unwrap());
    for name in register {
        library
            .companion_add(&Flags::default(), name)
            .result
            .unwrap();
    }
    let companions = RegisteredCompanions {
        library,
        flags: Flags::default(),
    };
    (temp, companions)
}

/// A registered companion is asked for its tooling and the declaration is carried through with its source.
#[test]
fn a_registered_companion_declares_its_tooling() {
    if !runs_scripts() {
        return;
    }
    let (_temp, companions) = registered(&["acme"], &["acme"]);
    let tooling = companions.tooling().unwrap();
    assert_eq!(tooling.len(), 1);
    assert_eq!(tooling[0].source, "acme");
    assert_eq!(tooling[0].content, "acme-tools");
}

/// A disabled companion is not asked, so it declares nothing.
#[test]
fn a_disabled_companion_declares_nothing() {
    if !runs_scripts() {
        return;
    }
    let (_temp, companions) = registered(&["acme"], &["acme"]);
    companions
        .library
        .companion_set_state(
            &Flags::default(),
            "acme",
            library_application::CompanionState::Disabled,
        )
        .result
        .unwrap();
    assert!(companions.tooling().unwrap().is_empty());
}

/// A companion on the PATH that nobody registered is never run, so it declares nothing.
#[test]
fn a_companion_nobody_registered_declares_nothing() {
    if !runs_scripts() {
        return;
    }
    let (_temp, companions) = registered(&["acme"], &[]);
    assert!(companions.tooling().unwrap().is_empty());
}

/// Engines over a home and a project of the test's own, whose config is
/// `config` when given.
fn engines_of(names: &[&str], config: Option<&str>) -> (file_system::Rooted, ConfiguredEngines) {
    let temp = root();
    let dir: PathBuf = temp.root().to_path_buf();
    let (home, work) = (dir.join("home"), dir.join("work"));
    mkdirs(&home);
    mkdirs(work.join(".ctxloom"));
    if let Some(config) = config {
        put_mode(work.join(".ctxloom/config.yaml"), config, 0o644);
    }
    let base = crate::fixtures::host_snapshot();
    let env = Arc::new(EnvSnapshot::from_parts(
        base.flavor(),
        Ok(work),
        base.temp_dir().to_path_buf(),
        vec![(crate::fixtures::home_var().into(), home.into_os_string())],
    ));
    let wiring = crate::Wiring::new(env).unwrap();
    let library = Rc::new(crate::library_build::build(&wiring).unwrap());
    let engines = ConfiguredEngines {
        names: names.iter().map(ToString::to_string).collect(),
        library,
        flags: Flags::default(),
    };
    (temp, engines)
}

/// With no configured default agent, a bare command means the first engine listed.
#[test]
fn with_no_configured_default_a_bare_command_means_the_first_engine() {
    let (_temp, engines) = engines_of(&["claude", "mock"], None);
    assert_eq!(engines.default_backend().as_deref(), Some("claude"));
}

/// With no engines there is no default.
#[test]
fn with_no_engines_there_is_no_default() {
    let (_temp, engines) = engines_of(&[], None);
    assert_eq!(engines.default_backend(), None);
}

/// The configured default agent's engine is what a bare command means, but only when it is one of the engines available; otherwise it is passed over for the first.
#[test]
fn the_configured_default_is_the_one_a_bare_command_means_when_it_is_an_engine() {
    let config = "schema_version: 9\nagents:\n  default:\n    engine: mock\n    profiles: [p]\ndefault_agent: default\n";
    let (_temp, engines) = engines_of(&["claude", "mock"], Some(config));
    assert_eq!(engines.default_backend().as_deref(), Some("mock"));
    let (_temp, other) = engines_of(&["claude"], Some(config));
    assert_eq!(
        other.default_backend().as_deref(),
        Some("claude"),
        "a default that is no engine here is passed over"
    );
}

/// On a host whose PATH holds no container runtime, prune declines (48) under the use case's own code and check still answers, naming no runtime.
#[test]
fn on_a_host_with_no_runtime_prune_declines_and_check_reports_none() {
    use cli_support::{Exit, ExitClass};
    use coded_diagnostic::Diagnostic;

    let (_temp, engines) = engines_of(&["claude", "mock"], None);
    let (_temp2, companions) = registered(&[], &[]);
    let temp = root();
    let work = temp.root().to_path_buf();
    let base = crate::fixtures::host_snapshot();
    let env = Arc::new(EnvSnapshot::from_parts(
        base.flavor(),
        Ok(work),
        base.temp_dir().to_path_buf(),
        vec![("PATH".into(), "/nonexistent-for-the-test".into())],
    ));
    let containers = ctxloom_compose::containers::on_host(
        fs(),
        env,
        engines,
        companions,
        content_fs::UserFilesFs::new(fs()),
        ctxloom_compose::containers::ImageSettings::default(),
        temp.root(),
    );
    let refused = containers
        .prune(None, false, None, &mut |_| {})
        .unwrap_err();
    assert_eq!(refused.exit(), Exit::REFUSED);
    assert_eq!(refused.code(), "container-application-no-prune-runtime");
    let report = containers.check(Some("mock")).unwrap();
    assert_eq!(report.backend, "mock");
    assert_eq!(report.runtime, "none");
    assert!(!report.reachable);
}

/// An environment over a ctxloom project holding `files`, in a home of its own.
fn project_env(files: &[(&str, &str)]) -> (file_system::Rooted, Arc<EnvSnapshot>) {
    let temp = root();
    let dir: PathBuf = temp.root().to_path_buf();
    let (home, work) = (dir.join("home"), dir.join("work"));
    mkdirs(&home);
    mkdirs(work.join(".ctxloom"));
    for (rel, text) in files {
        mkdirs(work.join(rel).parent().unwrap());
        put_mode(work.join(rel), text, 0o644);
    }
    let base = crate::fixtures::host_snapshot();
    let env = Arc::new(EnvSnapshot::from_parts(
        base.flavor(),
        Ok(work),
        base.temp_dir().to_path_buf(),
        vec![(crate::fixtures::home_var().into(), home.into_os_string())],
    ));
    (temp, env)
}

/// A project's detected devcontainer is carried into the image settings, and is skipped when there is no project.
#[test]
fn a_projects_devcontainer_is_carried_to_the_image_choice() {
    let (_temp, env) = project_env(&[(
        ".devcontainer/devcontainer.json",
        r#"{"build": {"dockerfile": "Dockerfile"}}"#,
    )]);
    let wiring = crate::Wiring::new(env).unwrap();
    let library = crate::library_build::build(&wiring).unwrap();
    let project = wiring.ctxloom_project();
    let found = super::image_settings(
        &*wiring.fs(),
        &library,
        &Flags::default(),
        project.as_deref(),
    )
    .unwrap()
    .devcontainer
    .expect("detected");
    assert!(found.containerfile.ends_with(".devcontainer/Dockerfile"));
    let skipped = super::image_settings(&*wiring.fs(), &library, &Flags::default(), None).unwrap();
    assert_eq!(skipped.devcontainer, None);
}

/// An ambiguous devcontainer refuses only the container commands, not every command.
#[test]
fn an_ambiguous_devcontainer_refuses_the_container_commands_only() {
    use coded_diagnostic::Diagnostic;
    let (_temp, env) = project_env(&[
        (".devcontainer/a/devcontainer.json", "{}"),
        (".devcontainer/b/devcontainer.json", "{}"),
    ]);
    let wiring = crate::Wiring::new(Arc::clone(&env)).unwrap();
    let refused = super::for_project(&wiring, &env, &Flags::default(), true)
        .err()
        .expect("refused");
    assert_eq!(refused.code(), "ctxloom-compose-devcontainer-ambiguous");
    assert!(super::for_project(&wiring, &env, &Flags::default(), false).is_ok());
}

/// The container engine is found on the environment it is given to run under, not the wiring's (the caller's), since the daemon runs the verbs on its own.
#[test]
fn the_engine_is_found_on_the_runtime_environment_not_the_projects() {
    if !runs_scripts() {
        return;
    }
    let (_temp, env) = project_env(&[]);
    let bin = root();
    fixture_program::install_program(&*fs(), &bin.root().join("podman"), "#!/bin/sh\nexit 0\n")
        .unwrap();
    let base = crate::fixtures::host_snapshot();
    let runtime = Arc::new(EnvSnapshot::from_parts(
        base.flavor(),
        Ok(bin.root().to_path_buf()),
        base.temp_dir().to_path_buf(),
        vec![("PATH".into(), bin.root().as_os_str().to_owned())],
    ));
    let wiring = crate::Wiring::new(env).unwrap();
    let report = super::for_project(&wiring, &runtime, &Flags::default(), false)
        .unwrap()
        .check(Some("mock"))
        .unwrap();
    assert_eq!(report.runtime, "podman", "{report:?}");
}
