//! What is recorded once more with only the later end (SESSION-START-001) is heard by the fold and by `Alarms` alone: the start-maker,
//! `runner-processes`, `ToRun`, `ToWorker` and the worker list do nothing with it and call nothing. Each test sets the event once more
//! beside the event as it is first recorded, which they all do something with.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use angzarr_embedded::v1::{Cover, EventMeta, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use session::domain::{RunnerLost, StartMade, StartWanted};
use session_app::domain::{
    PolicyContext, ReactorContext, RunnerProcesses as _, StartMaker as _, ToRun as _, ToWorker as _,
};
use session_app::{Admission, Making, Refused, RunnerStart, Runners, StartMaking};
use words_v2::domain::{Kind, Launch, Opening, Place, Setup, StartWhy, Waits};

const RUN: &str = "brisk-copper-moth.1.1";

fn opening() -> Opening {
    Opening {
        name: "brisk-copper-moth.1".to_owned(),
        worker: "brisk-copper-moth".to_owned(),
        kind: Kind::Child,
        role: "worker".to_owned(),
        orchestrator: "amber-quiet-heron".to_owned(),
        orchestrator_in_container: false,
        project: "/work".to_owned(),
        directory: "/work/wt".to_owned(),
        own_directory: true,
        branch: "b".to_owned(),
    }
}

fn wanted(again: bool) -> StartWanted {
    StartWanted {
        again,
        run: RUN.to_owned(),
        why: StartWhy::First,
        opening: opening(),
        setup: Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: Timestamp::constant(100, 0),
        for_message: false,
    }
}

fn made(again: bool) -> StartMade {
    let mut made = StartMade::default_for_test(again);
    made.launch.opening = opening();
    made
}

trait ForTest {
    fn default_for_test(again: bool) -> Self;
}

impl ForTest for StartMade {
    fn default_for_test(again: bool) -> Self {
        StartMade {
            again,
            launch: Launch {
                run: RUN.to_owned(),
                why: StartWhy::First,
                conversation: String::new(),
                request: String::new(),
                guidance: vec![],
                commands: vec![],
                skills: vec![],
                hooks: vec![],
                denied: vec![],
                servers: vec![],
                program: "claude".to_owned(),
                model: String::new(),
                effort: String::new(),
                permissions: String::new(),
                resumes_cut_turn: false,
                program_titles: false,
                model_for_titles: false,
                place: Place::default(),
                waits: Waits::default(),
                missing: vec![],
                ways: vec![],
                titled: false,
                trusted: false,
                library_home: String::new(),
                leave_out: vec![],
                project_gave: vec![],
                opening: opening(),
            },
            until: Timestamp::constant(100, 0),
        }
    }
}

fn policy_context() -> PolicyContext {
    PolicyContext::of(
        EventRef {
            stream: Some(Cover::default()),
            sequence: Some(Sequence { sequence: 1 }),
        },
        EventMeta::default(),
    )
}

fn reactor_context() -> ReactorContext {
    ReactorContext::new(policy_context(), Uuid::default())
}

/// A host that counts what it is asked.
#[derive(Default)]
struct Asked(Mutex<Vec<String>>);

impl Runners for Asked {
    fn start(&self, s: &RunnerStart, _: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("start {} {}", s.run, s.settles));
        Ok(())
    }

    fn end(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(false)
    }
}

struct NoKeys;

impl session_app::TakesBack for NoKeys {
    fn make(&self, _: &str, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn runner_gone(&self, _: &str) {}
    fn settler_gone(&self, _: &str) {}
    fn take_back(&self, _: &str) {}
    fn take_back_session(&self, _: &str) {}
}

fn processes(host: &Arc<Asked>) -> session_app::default_runner_processes::DefaultRunnerProcesses {
    session_app::default_runner_processes::DefaultRunnerProcesses {
        keys: Some(session_app::RunKeys::new(
            Arc::new(NoKeys),
            Arc::clone(host) as Arc<dyn Runners>,
        )),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn runner_processes_starts_no_second_runner_for_a_start_made_once_more() {
    let host = Arc::new(Asked::default());
    let reactor = processes(&host);
    let sent = reactor
        .start_made(&made(true), &reactor_context())
        .await
        .expect("handled");
    assert!(sent.is_empty());
    assert!(host.0.lock().unwrap().is_empty(), "no call: {:?}", host.0);
    let _ = reactor
        .start_made(&made(false), &reactor_context())
        .await
        .expect("handled");
    assert_eq!(host.0.lock().unwrap().len(), 1, "the first records one");
}

#[tokio::test(flavor = "multi_thread")]
async fn runner_processes_starts_no_second_settling_runner_for_a_loss_recorded_once_more() {
    let host = Arc::new(Asked::default());
    let reactor = processes(&host);
    let lost = |again| RunnerLost {
        run: RUN.to_owned(),
        until: Timestamp::constant(100, 0),
        again,
    };
    let sent = reactor
        .runner_lost(&lost(true), &reactor_context())
        .await
        .expect("handled");
    assert!(sent.is_empty());
    assert!(host.0.lock().unwrap().is_empty(), "no call: {:?}", host.0);
    let _ = reactor
        .runner_lost(&lost(false), &reactor_context())
        .await
        .expect("handled");
    assert_eq!(host.0.lock().unwrap().len(), 1);
}

#[derive(Default)]
struct Counting(AtomicUsize);

impl Making for Counting {
    fn admit(&self, _: &StartWanted) -> Result<Admission, Refused> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(Refused::Other {
            detail: "counted".to_owned(),
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_start_maker_reads_nothing_for_a_start_wanted_once_more() {
    let counting = Arc::new(Counting::default());
    let maker = session_app::default_start_maker::DefaultStartMaker {
        making: StartMaking::new(Arc::clone(&counting) as Arc<dyn Making>),
    };
    let sent = maker
        .start_wanted(&wanted(true), &reactor_context())
        .await
        .expect("handled");
    assert!(sent.is_empty());
    assert_eq!(counting.0.load(Ordering::SeqCst), 0, "nothing was read");
    let _ = maker
        .start_wanted(&wanted(false), &reactor_context())
        .await
        .expect("handled");
    assert_eq!(counting.0.load(Ordering::SeqCst), 1);
}

#[test]
fn to_run_and_to_worker_send_nothing_for_a_start_made_once_more() {
    let run = session_app::default_to_run::DefaultToRun;
    assert!(run
        .start_made(&made(true), &policy_context())
        .expect("handled")
        .is_empty());
    assert!(!run
        .start_made(&made(false), &policy_context())
        .expect("handled")
        .is_empty());
    let worker = session_app::default_to_worker::DefaultToWorker;
    assert!(worker
        .start_made(&made(true), &policy_context())
        .expect("handled")
        .is_empty());
    assert!(!worker
        .start_made(&made(false), &policy_context())
        .expect("handled")
        .is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_worker_list_does_nothing_with_what_is_recorded_once_more() {
    use session_views::domain::{ProjectionContext, WorkerList as _};
    let mut list = session_views::default_worker_list::DefaultWorkerList::default();
    let context = ProjectionContext::new(Cover::default(), 1, Timestamp::constant(1, 0));
    // The list has no views here: what it does anything with is a fault, and what it leaves alone is none.
    assert!(list.start_made(&made(true), &context).await.is_ok());
    assert!(list.start_made(&made(false), &context).await.is_err());
    let lost = |again| RunnerLost {
        run: RUN.to_owned(),
        until: Timestamp::constant(100, 0),
        again,
    };
    assert!(list.runner_lost(&lost(true), &context).await.is_ok());
    assert!(list.runner_lost(&lost(false), &context).await.is_err());
}
