//! The daemon's hosted one-shots over its real core.

/// The daemon's in-process core serves a catalog that includes the sessions domain, and closes
/// cleanly as a run's end closes it (ruling 131).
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
            .aggregates()
            .any(|d| d == sessions::SESSION_DOMAIN),
        "the sessions domain is registered"
    );
    // Closed, not dropped (ruling 131), as a run's end closes it.
    runtime.block_on(core.close()).unwrap();
}
/// Every run's launcher, once equipped, waits for a turn on a parked blocking thread and never on
/// an async worker, while a bare launcher parks nothing (owner ruling 2026-11-19).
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
        session_files::SessionDirs::new(Arc::clone(&fs), dir.root().join("home"), "calm-otter"),
        Vec::new(),
        "daemon:1".to_string(),
        Arc::new(run_ports::TestSealing),
        run_ports::Limits::new(std::time::Duration::from_secs(1)),
    );
    assert!(!bare.parks_turns(), "a new launcher parks nothing");
    let workspaces = Arc::new(worktree_git::GitWorkspaces::new(
        Arc::clone(&fs),
        dir.root().join("home"),
        "calm-otter",
        None,
        Arc::new(::process_env::EnvSnapshot::of(Vec::<(&str, &str)>::new())),
    ));
    let equipped = ctxloom_compose::oneshot::equipped(bare, (workspaces, "linux"));
    assert!(equipped.parks_turns());
    drop(equipped);
    runtime.block_on(core.close()).unwrap();
}

fn titler() -> run_control::OneShot {
    run_control::OneShot {
        titling: Some(runs::TitlePurpose {
            session: "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a".to_string(),
            project_id: "calm-otter".to_string(),
            retitle: "q1".to_string(),
            attempt: 2,
            inputs: "agent=small".to_string(),
        }),
        ..run_control::OneShot::default()
    }
}

fn ended(error: run_application::RunError) -> run_application::Done<run_control::Answer> {
    run_application::Done {
        result: Err(error),
        notices: Vec::new(),
    }
}

/// A titler that could not be hosted or ended without an answer records its failure on its session
/// as the attempt it was; a person's run or an answered titler records none.
#[test]
fn a_failed_titler_records_the_failure_its_error_codes() {
    use run_application::{Done, RunError};
    use run_control::{Answer, OneShot};

    let failed = ended(RunError::EmptyAnswer);
    let fact = super::title_failure(&titler(), &failed).expect("a failed titler records");
    assert_eq!(fact.fact.reason, "run-application-empty-answer");
    assert_eq!(fact.fact.retitle, "q1");
    assert_eq!(
        (fact.fact.attempt, fact.fact.inputs.as_str()),
        (2, "agent=small")
    );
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
    assert!(super::title_failure(&titler(), &answered).is_none());
}

/// A titler failure's kind comes from the error's variant, never its text: a refused launch or bad
/// id needs a change, an end without an answer is retryable, and a stop the daemon caused is no
/// failure.
#[test]
fn a_titlers_failure_kind_is_taken_from_the_variant_of_its_error() {
    use run_application::RunError;
    use sessions::TitleFailureKind::{NeedsChange, Retryable};

    let kind = |error| super::title_failure(&titler(), &ended(error)).map(|f| f.fact.kind);
    let refused = RunError::Refused(runs::RunRejection::LaunchRefused {
        refusals: Vec::new(),
        fatal_findings: 0,
        findings: Vec::new(),
    });
    assert_eq!(kind(refused), Some(NeedsChange));
    assert_eq!(
        kind(RunError::IdInvalid(sessions::IdInvalid {
            id: "not a uuid".to_string()
        })),
        Some(NeedsChange),
        "an id that is no UUID is no UUID on the next try either"
    );
    assert_eq!(kind(RunError::EmptyAnswer), Some(Retryable));
    assert_eq!(
        kind(RunError::NotStarted {
            detail: "slow".to_string()
        }),
        Some(Retryable)
    );
    assert_eq!(
        kind(RunError::Stopped {
            signal: "SIGTERM".to_string(),
            status: 15
        }),
        None,
        "a stop is no failure of the titler"
    );
}
