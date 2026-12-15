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

// INTERIM (owner ruling Q2): a distill run's answer is written by the effect that hosts
// the run, once the run has ended with it.
mod distilling {
    use std::sync::{Arc, Mutex};

    use run_application::RunError;
    use run_control::{Answer, DistillDue, OneShot};

    type Done<T> = run_control::Done<T, RunError>;

    use super::super::{write_distillation, HostedDistilling, Said};

    /// A write that keeps what it was asked.
    #[derive(Default)]
    struct Kept(Mutex<Vec<DistillDue>>);

    /// What the slot binds: the keeper, shared with the test.
    struct Binding(Arc<Kept>);

    impl daemon_application::Distilling for Binding {
        fn write(&self, due: DistillDue) -> run_ports::BoxFuture<'_, Result<(), String>> {
            Box::pin(async move {
                self.0 .0.lock().unwrap().push(due);
                Ok(())
            })
        }
    }

    /// The slot, what its write kept, and the write's owner (the launcher's
    /// part): the slot holds it weakly.
    fn bound() -> (
        HostedDistilling,
        Arc<Kept>,
        Arc<dyn daemon_application::Distilling>,
        Lines,
    ) {
        let kept = Arc::new(Kept::default());
        let (slot, lines) = unbound();
        let owner: Arc<dyn daemon_application::Distilling> = Arc::new(Binding(Arc::clone(&kept)));
        slot.set(&owner);
        (slot, kept, owner, lines)
    }

    /// What the daemon's log was told.
    type Lines = Arc<Mutex<Vec<String>>>;

    /// A slot with no write bound, and the lines it says.
    fn unbound() -> (HostedDistilling, Lines) {
        let lines = Lines::default();
        let said: Said = {
            let lines = Arc::clone(&lines);
            Arc::new(move |line: &str| lines.lock().unwrap().push(line.to_string()))
        };
        (HostedDistilling::new(said), lines)
    }

    fn asked(distill: bool) -> OneShot {
        OneShot {
            distill: distill.then(|| runs::DistillPurpose {
                reference: "demo#fragments/x".to_string(),
                ..Default::default()
            }),
            ..OneShot::default()
        }
    }

    fn answered(text: &str) -> Done<Answer> {
        Done {
            result: Ok(Answer {
                harp: "h".to_string(),
                session: "s-1".to_string(),
                engine: "claude-code".to_string(),
                answer: text.to_string(),
            }),
            notices: Vec::new(),
        }
    }

    /// A distill run that ended with an answer has it written, once, as the run's own: its id,
    /// its session, its purpose and its answer.
    #[tokio::test]
    async fn a_distill_runs_answer_is_written_as_the_run_it_was() {
        let (slot, kept, _owner, lines) = bound();
        write_distillation(
            &slot,
            &asked(true),
            Some("r-1".to_string()),
            &answered("SHORT"),
        )
        .await;
        let kept = kept.0.lock().unwrap();
        let [due] = kept.as_slice() else {
            panic!("one write: {kept:?}");
        };
        assert_eq!(due.run, "r-1");
        assert_eq!(due.session, "s-1");
        assert_eq!(due.answer, "SHORT");
        assert_eq!(due.purpose.reference, "demo#fragments/x");
        assert!(
            lines.lock().unwrap().is_empty(),
            "a write that worked says nothing"
        );
    }

    /// A run that is no distill's writes nothing and says nothing: it was no distill's to write.
    #[tokio::test]
    async fn a_run_that_is_no_distill_writes_nothing_and_says_nothing() {
        let (slot, kept, _owner, lines) = bound();
        write_distillation(&slot, &asked(false), Some("r".to_string()), &answered("A")).await;
        assert!(kept.0.lock().unwrap().is_empty());
        assert!(lines.lock().unwrap().is_empty());
    }

    /// A distill run placed as no run, and one that ended with no answer, write nothing and SAY
    /// so: the answer they were to write is not lost in silence.
    #[tokio::test]
    async fn a_distill_that_was_not_placed_or_has_no_answer_says_it_wrote_nothing() {
        let (slot, kept, _owner, lines) = bound();
        write_distillation(&slot, &asked(true), None, &answered("A")).await;
        let failed = Done {
            result: Err(RunError::NotStarted {
                detail: "no".to_string(),
            }),
            notices: Vec::new(),
        };
        write_distillation(&slot, &asked(true), Some("r".to_string()), &failed).await;
        assert!(kept.0.lock().unwrap().is_empty());
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("not placed"), "{}", lines[0]);
        assert!(lines[1].contains("without an answer"), "{}", lines[1]);
        assert!(lines[1].contains('r'), "it names the run: {}", lines[1]);
    }

    /// The slot holds the write weakly: once its owner is gone nothing is bound, so the write the
    /// daemon's API makes is not kept alive by the one-shots the API holds (a cycle that left the
    /// store held at the daemon's exit).
    #[tokio::test]
    async fn a_write_whose_owner_is_gone_writes_nothing() {
        let (slot, kept, owner, _lines) = bound();
        drop(owner);
        write_distillation(&slot, &asked(true), Some("r".to_string()), &answered("A")).await;
        assert!(kept.0.lock().unwrap().is_empty());
    }

    /// A daemon that bound no write (or whose write's owner is gone) writes nothing and says so,
    /// naming the run whose answer was not written.
    #[tokio::test]
    async fn a_daemon_with_no_write_bound_says_the_answer_was_not_written() {
        let (slot, lines) = unbound();
        write_distillation(&slot, &asked(true), Some("r-9".to_string()), &answered("A")).await;
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("r-9"), "{}", lines[0]);
        assert!(lines[0].contains("not bound"), "{}", lines[0]);
    }

    /// A write that fails is said, not dropped.
    #[tokio::test]
    async fn a_write_that_fails_is_said() {
        struct Failing;
        impl daemon_application::Distilling for Failing {
            fn write(&self, _: DistillDue) -> run_ports::BoxFuture<'_, Result<(), String>> {
                Box::pin(async { Err("the library refused".to_string()) })
            }
        }
        let (slot, lines) = unbound();
        let owner: Arc<dyn daemon_application::Distilling> = Arc::new(Failing);
        slot.set(&owner);
        write_distillation(&slot, &asked(true), Some("r-9".to_string()), &answered("A")).await;
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("the library refused"), "{}", lines[0]);
    }
}
