//! The daemon's hosted one-shots over its real core.

#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#[test]
fn the_core_serves_the_catalog_of_its_domains() {
    use run_application::Core;
    use std::sync::Arc;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let fs = Arc::new(file_system::Rooted::temp().unwrap());
    let core = runtime.block_on(async {
        let store = ctxloom_store_sqlite::Stores::new(fs, "/home/u")
            .open()
            .await
            .unwrap();
        crate::InProcessCore::start(store).await
    });
    assert!(
        Core::catalog(&core)
            .domains()
            .any(|d| d == sessions::SESSION_DOMAIN),
        "the sessions domain is registered"
    );
    // Closed, not dropped (ruling 131), as a run's end closes it.
    runtime.block_on(core.close()).unwrap();
}
// Owner, 2026-11-19: every run's launcher waits for a turn on a parked
// blocking thread, never an async worker (`equipped`, which `runs_over`
// builds each launcher through).
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#[test]
fn every_runs_launcher_parks_its_turns() {
    use std::sync::Arc;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let dir = ctxloom_compose::fixtures::root();
    let fs = ctxloom_compose::fixtures::fs();
    let core = runtime.block_on(async {
        let store = ctxloom_store_sqlite::Stores::new(Arc::clone(&fs), dir.root().join("home"))
            .open()
            .await
            .unwrap();
        crate::InProcessCore::start(store).await
    });
    let bare = run_launcher::Launcher::new(
        core.edge(),
        host_launcher::HostLauncher::default(),
        session_files::SessionDirs::new(Arc::clone(&fs), dir.root().to_path_buf()),
        Vec::new(),
        "daemon:1".to_string(),
        Arc::new(run_ports::TestSealing),
        run_ports::Limits::new(std::time::Duration::from_secs(1)),
    );
    assert!(!bare.parks_turns(), "a new launcher parks nothing");
    let workspaces = Arc::new(worktree_git::GitWorkspaces::new(
        Arc::clone(&fs),
        dir.root().to_path_buf(),
        None,
        Arc::new(::process_env::EnvSnapshot::of(Vec::<(&str, &str)>::new())),
    ));
    let equipped = ctxloom_compose::oneshot::equipped(bare, (workspaces, "linux"));
    assert!(equipped.parks_turns());
    drop(equipped);
    runtime.block_on(core.close()).unwrap();
}

// A titler that could not be hosted, or ended without an answer, records its
// failure on the session it was for; a person's run, or an answered titler,
// records none.
#[test]
fn a_failed_titler_records_the_failure_its_error_codes() {
    use run_application::{Answer, Done, OneShot, RunError};

    let titler = OneShot {
        titling: Some(runs::TitlePurpose {
            session: "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a".to_string(),
            project_id: "calm-otter".to_string(),
            retitle: "q1".to_string(),
        }),
        ..OneShot::default()
    };
    let failed: Done<Answer> = Done {
        result: Err(RunError::EmptyAnswer),
        notices: Vec::new(),
    };
    let fact = super::title_failure(&titler, &failed).expect("a failed titler records");
    assert_eq!(fact.fact.reason, "run-application-empty-answer");
    assert_eq!(fact.fact.retitle, "q1");
    assert!(super::title_failure(&OneShot::default(), &failed).is_none());
    let answered: Done<Answer> = Done {
        result: Ok(Answer {
            harp: "h".to_string(),
            session: "s".to_string(),
            engine: "e".to_string(),
            answer: "A title".to_string(),
        }),
        notices: Vec::new(),
    };
    assert!(super::title_failure(&titler, &answered).is_none());
}
