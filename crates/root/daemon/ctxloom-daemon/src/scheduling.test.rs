//! The daemon's scheduler end to end in the wiring (step 8 U5a): the core
//! the daemon starts, over a real store under a temporary home, with the
//! scheduler's test-only consumer (`scheduler-fixture`: a dummy domain whose
//! deadline arms an alarm and whose close cancels it) registered beside
//! production's. A fake clock the test moves, a wake the test forces, and
//! nothing sleeps: every wait is for what the loop has done, bounded.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
use angzarr_embedded::{CommandBookExt as _, Payload as _, Registry, StreamRef, Timestamp};
use run_ports::Edge as _;
use scheduler::{stream_for, SchedulerEvent, Stream, SCHEDULER_DOMAIN};
use scheduler_fixture::{
    Close, DummyAggregate, DummyCommand, DummyEvent, SetDeadline, DUMMY_DOMAIN,
};
use scheduler_ports::FakeClock;

use super::{start, Say, Scheduler};
use crate::core_link::AlarmConsumer;
use crate::{InProcessCore, Projectors, SchedulerDues};

type Core = InProcessCore<SqliteStore>;

/// The dummy, as a domain that arms alarms registers itself.
fn dummy(registry: &mut Registry) {
    scheduler_fixture::register_dummy(registry, DummyAggregate::default)
        .expect("the dummy registers");
    scheduler_fixture_wiring::register(registry).expect("its arming and delivery register");
}

/// The dummy without its delivery: as a process that fired an alarm and
/// died before delivering it left the store.
fn dummy_undelivered(registry: &mut Registry) {
    scheduler_fixture::register_dummy(registry, DummyAggregate::default)
        .expect("the dummy registers");
    scheduler_fixture_wiring::register_arming(registry).expect("its arming registers");
}

const CONSUMERS: &[AlarmConsumer] = &[dummy];

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

/// A temporary home and a runtime of the daemon's kind.
fn home() -> (Arc<file_system::Rooted>, tokio::runtime::Runtime) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    (Arc::new(file_system::Rooted::temp().unwrap()), runtime)
}

/// The daemon's core over the home's store, every read model registered,
/// `consumers` the domains that arm alarms; and its due model.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
async fn core_over(
    fs: &Arc<file_system::Rooted>,
    consumers: &[AlarmConsumer],
) -> (Core, SchedulerDues) {
    let store = ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
        .open()
        .await
        .unwrap();
    let mut kept = Projectors::default();
    let core = InProcessCore::start_consuming(
        store,
        |store| {
            kept = Projectors::filled(store);
            kept.clone()
        },
        consumers,
    )
    .await;
    (
        core,
        kept.due.expect("the daemon's core folds the due alarms"),
    )
}

/// What the scheduler said.
fn log() -> (Arc<Mutex<Vec<String>>>, Say) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&lines);
    let say: Say = Arc::new(move |line: &str| kept.lock().unwrap().push(line.to_string()));
    (lines, say)
}

/// The scheduler over `core`, on `clock`, polling so seldom that only a
/// wake moves it.
fn scheduler(core: &Core, dues: SchedulerDues, clock: &Arc<FakeClock>, say: Say) -> Scheduler {
    start(
        core.share(),
        dues,
        Arc::clone(clock) as Arc<dyn scheduler_ports::Clock>,
        Duration::from_secs(3600),
        say,
    )
}

fn dummy_cover(n: u8) -> Cover {
    Cover {
        aggregate: DUMMY_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([n; 16])),
        edition: None,
    }
}

async fn send(core: &Core, n: u8, command: impl Into<DummyCommand>) {
    core.edge()
        .handle(CommandBook::command_of(dummy_cover(n), &command.into()))
        .await
        .unwrap_or_else(|failure| panic!("{failure:?}"));
}

async fn set_deadline(core: &Core, n: u8, seconds: i64) {
    send(
        core,
        n,
        SetDeadline {
            deadline: at(seconds),
        },
    )
    .await;
}

async fn pages(core: &Core, cover: &Cover) -> Vec<angzarr_embedded::Any> {
    let stream = StreamRef::try_from(cover).unwrap();
    angzarr_embedded::EventStore::read(core.store(), stream, 0, None)
        .await
        .unwrap()
        .pages
        .into_iter()
        .filter_map(|page| match page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(event)) => Some(event),
            _ => None,
        })
        .collect()
}

/// The instants dummy `n` recorded its deadline passed at.
async fn passed(core: &Core, n: u8) -> Vec<i64> {
    pages(core, &dummy_cover(n))
        .await
        .iter()
        .filter_map(|event| match DummyEvent::from_any(event).unwrap() {
            DummyEvent::DeadlinePassed(passed) => Some(passed.at.seconds),
            _ => None,
        })
        .collect()
}

/// How many alarms dummy `n`'s scheduler stream recorded fired.
async fn fired(core: &Core, n: u8) -> usize {
    let target = Stream {
        domain: DUMMY_DOMAIN.to_string(),
        root: vec![n; 16],
        edition: None,
    };
    let cover = Cover {
        aggregate: SCHEDULER_DOMAIN.to_string(),
        root: Some(stream_for(&target)),
        edition: None,
    };
    pages(core, &cover)
        .await
        .iter()
        .filter(|event| {
            matches!(
                SchedulerEvent::from_any(event),
                Ok(SchedulerEvent::AlarmFired(_))
            )
        })
        .count()
}

/// An alarm armed through the daemon's core is fired by its scheduler once the clock reaches it,
/// not before, and the target records it; the stopped scheduler lets the core go so the store
/// closes (step 8 U5a).
#[test]
fn an_armed_alarm_fires_at_its_instant_and_the_target_records_it() {
    let (fs, runtime) = home();
    runtime.block_on(async {
        let (core, dues) = core_over(&fs, CONSUMERS).await;
        let clock = Arc::new(FakeClock::at(1_000));
        let (said, say) = log();
        let mut scheduler = scheduler(&core, dues, &clock, say);
        set_deadline(&core, 1, 1_100).await;
        scheduler.ticked_at(at(1_000)).await;
        clock.set(at(1_099));
        scheduler.wake();
        scheduler.ticked_at(at(1_099)).await;
        assert_eq!(passed(&core, 1).await, Vec::<i64>::new(), "not yet");
        clock.set(at(1_100));
        scheduler.wake();
        scheduler.ticked_at(at(1_100)).await;
        assert_eq!(passed(&core, 1).await, vec![1_100]);
        assert_eq!(fired(&core, 1).await, 1);
        let target = Stream {
            domain: DUMMY_DOMAIN.to_string(),
            root: vec![1; 16],
            edition: None,
        };
        let line = format!("alarm fired: {} deadline", scheduler::stream_text(&target));
        assert!(
            said.lock().unwrap().contains(&line),
            "{:?}",
            said.lock().unwrap()
        );
        assert!(scheduler.stop(Duration::from_secs(10)).await, "it ended");
        core.close().await.expect("nothing else holds the store");
    });
}

/// An alarm armed in this process wakes the scheduler loop as it commits, so it fires with no poll
/// and no forced wake.
#[test]
fn an_alarm_armed_in_process_wakes_the_loop() {
    let (fs, runtime) = home();
    runtime.block_on(async {
        let (core, dues) = core_over(&fs, CONSUMERS).await;
        let clock = Arc::new(FakeClock::at(2_000));
        let (_said, say) = log();
        let mut scheduler = scheduler(&core, dues, &clock, say);
        scheduler.ticked_at(at(2_000)).await;
        set_deadline(&core, 1, 1_500).await;
        scheduler.fired(1).await;
        assert_eq!(passed(&core, 1).await, vec![1_500]);
        assert!(scheduler.stop(Duration::from_secs(10)).await);
        core.close().await.unwrap();
    });
}

/// A cancelled alarm never fires: the dummy's close cancels it through its policy and a tick past
/// its instant fires nothing.
#[test]
fn a_cancelled_alarm_never_fires() {
    let (fs, runtime) = home();
    runtime.block_on(async {
        let (core, dues) = core_over(&fs, CONSUMERS).await;
        let clock = Arc::new(FakeClock::at(1_000));
        let (said, say) = log();
        let mut scheduler = scheduler(&core, dues, &clock, say);
        set_deadline(&core, 1, 1_100).await;
        send(&core, 1, Close {}).await;
        clock.set(at(1_200));
        scheduler.wake();
        scheduler.ticked_at(at(1_200)).await;
        assert_eq!(passed(&core, 1).await, Vec::<i64>::new());
        assert_eq!(fired(&core, 1).await, 0);
        assert!(
            !said
                .lock()
                .unwrap()
                .iter()
                .any(|l| l.starts_with("alarm fired")),
            "{:?}",
            said.lock().unwrap()
        );
        assert!(scheduler.stop(Duration::from_secs(10)).await);
        core.close().await.unwrap();
    });
}

/// An alarm armed before a daemon was killed is rebuilt from the store by the next daemon's
/// scheduler and fires once, late, at the instant armed; a further daemon fires nothing more.
#[test]
fn an_alarm_armed_before_a_kill_fires_in_the_next_daemon() {
    let (fs, runtime) = home();
    runtime.block_on(async {
        let (core, dues) = core_over(&fs, CONSUMERS).await;
        let clock = Arc::new(FakeClock::at(1_000));
        let (_said, say) = log();
        let mut first = scheduler(&core, dues, &clock, say);
        set_deadline(&core, 1, 1_100).await;
        first.wake();
        first.ticked_at(at(1_000)).await;
        first.kill();
        drop(core);
        assert_eq!(fired_in_a_new_daemon(&fs, 1_200).await, vec![1_100]);
        // And once is all: another daemon fires nothing more.
        assert_eq!(fired_in_a_new_daemon(&fs, 1_300).await, vec![1_100]);
    });
}

/// A new daemon's core over `fs`'s store and its scheduler at `now`, ticked
/// once: what dummy 1 then holds passed.
async fn fired_in_a_new_daemon(fs: &Arc<file_system::Rooted>, now: i64) -> Vec<i64> {
    let (core, dues) = core_over(fs, CONSUMERS).await;
    let clock = Arc::new(FakeClock::at(now));
    let (_said, say) = log();
    let mut scheduler = scheduler(&core, dues, &clock, say);
    scheduler.ticked_at(at(now)).await;
    let passed = passed(&core, 1).await;
    assert!(scheduler.stop(Duration::from_secs(10)).await);
    core.close().await.unwrap();
    passed
}

/// An alarm fired but not delivered (the process died between the two, or the delivery policy was
/// not registered) is delivered by the next core's start, which hands each receiver what changed
/// since its restart cursor, before any scheduler runs.
#[test]
fn an_alarm_fired_and_not_delivered_is_delivered_at_the_next_start() {
    let (fs, runtime) = home();
    runtime.block_on(async {
        // A first daemon start: each receiver's restart cursor is saved at the feed's position, as
        // it is at the first start of any store. A receiver subscribed for the first time is
        // handed nothing of the history before it.
        let (first, dues) = core_over(&fs, CONSUMERS).await;
        drop(dues);
        first.close().await.unwrap();
        let (core, dues) = core_over(&fs, &[dummy_undelivered]).await;
        let clock = Arc::new(FakeClock::at(1_000));
        let (_said, say) = log();
        let mut scheduler = scheduler(&core, dues, &clock, say);
        set_deadline(&core, 1, 1_000).await;
        scheduler.wake();
        scheduler.fired(1).await;
        assert_eq!(passed(&core, 1).await, Vec::<i64>::new(), "not delivered");
        assert!(scheduler.stop(Duration::from_secs(10)).await);
        core.close().await.unwrap();
        let (core, dues) = core_over(&fs, CONSUMERS).await;
        drop(dues);
        assert_eq!(
            passed(&core, 1).await,
            vec![1_000],
            "the resume delivered it"
        );
        core.close().await.unwrap();
    });
}

/// A running scheduler holds the core, so the store does not close until it is stopped and the
/// daemon must stop it first.
#[test]
fn a_running_scheduler_holds_the_store_until_it_is_stopped() {
    let (fs, runtime) = home();
    runtime.block_on(async {
        let (core, dues) = core_over(&fs, CONSUMERS).await;
        let clock = Arc::new(FakeClock::at(1_000));
        let (_said, say) = log();
        let mut scheduler = scheduler(&core, dues, &clock, say);
        scheduler.ticked_at(at(1_000)).await;
        let unclosed = core.close().await;
        assert!(
            matches!(unclosed, Err(crate::Unclosed::StillHeld { .. })),
            "{unclosed:?}"
        );
        assert!(scheduler.stop(Duration::from_secs(10)).await);
    });
}

/// The production core registers the scheduler and the due model, so an alarm armed by hand is
/// folded inline, and the system clock reads the real now.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#[test]
fn the_production_core_registers_the_scheduler_and_the_system_clock_reads_now() {
    use scheduler_ports::Clock as _;
    let (fs, runtime) = home();
    runtime.block_on(async {
        let store = ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
            .open()
            .await
            .unwrap();
        let mut kept = Projectors::default();
        let core = InProcessCore::start_with(store, |store| {
            kept = Projectors::filled(store);
            kept.clone()
        })
        .await;
        let dues = kept.due.clone().unwrap();
        arm(&core, "a", 5).await;
        let due =
            scheduler_due::ReadsDue::read_due(&dues, |due| due.due_at_or_before(&at(5)).len())
                .await;
        assert_eq!(due, 1, "the kernel folded the arming inline");
        drop((dues, kept));
        core.close().await.unwrap();
    });
    let now = crate::SystemClock.now();
    let system = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert!(
        (now.seconds - system).abs() <= 1,
        "{now:?} against {system}"
    );
}

/// Arm `alarm_id` at `seconds` for dummy 7 on `core`, by hand.
async fn arm(core: &Core, alarm_id: &str, seconds: i64) {
    let target = Stream {
        domain: DUMMY_DOMAIN.to_string(),
        root: vec![7; 16],
        edition: None,
    };
    let cover = Cover {
        aggregate: SCHEDULER_DOMAIN.to_string(),
        root: Some(stream_for(&target)),
        edition: None,
    };
    let arm = scheduler::ArmAlarm {
        target,
        alarm_id: alarm_id.to_string(),
        at: at(seconds),
    };
    core.edge()
        .handle(CommandBook::command_of(
            cover,
            &scheduler::SchedulerCommand::from(arm),
        ))
        .await
        .unwrap_or_else(|failure| panic!("{failure:?}"));
}

/// When another process wrote the alarm stream first, the daemon's kernel reads the earlier pages
/// from the store, so the due model holds both alarms at once before any catch-up.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#[test]
fn an_arming_after_another_processs_reads_what_that_one_wrote() {
    let (fs, runtime) = home();
    runtime.block_on(async {
        let store = ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
            .open()
            .await
            .unwrap();
        let other = InProcessCore::start(store).await;
        let (core, dues) = core_over(&fs, CONSUMERS).await;
        arm(&other, "first", 5).await;
        arm(&core, "second", 6).await;
        let ids = scheduler_due::ReadsDue::read_due(&dues, |due| {
            due.due_at_or_before(&at(10))
                .into_iter()
                .map(|alarm| alarm.alarm_id)
                .collect::<Vec<_>>()
        })
        .await;
        assert_eq!(ids, vec!["first".to_string(), "second".to_string()]);
        drop(dues);
        other.close().await.unwrap();
        core.close().await.unwrap();
    });
}

/// The due model answers no resource message, since nothing asks for one.
#[test]
fn the_due_model_has_no_view() {
    use held_projection::Model as _;
    assert_eq!(super::DueFold::default().view(&Cover::default()), None);
}

// The approvals' expiry (step 8 U5, D11, D12): production's consumers, an
// ask recorded through the core, the scheduler on a fake clock.
mod approvals {
    use std::sync::Arc;
    use std::time::Duration;

    use angzarr_embedded::{Payload as _, StreamRef, Timestamp};
    use run_ports::Edge as _;
    use runs::RunEvent;
    use scheduler_ports::FakeClock;

    use super::{at, core_over, home, log, scheduler, Core};
    use crate::core_link::ALARM_CONSUMERS;
    use crate::run_asks_support::{answer_book, ask_book, enqueue_book, request_id, run_cover};

    /// The run enqueued on `core`, then ask `n` on it with `timeout_seconds`; when its time runs
    /// out.
    pub(super) async fn ask(core: &Core, n: u8, timeout_seconds: u32) -> Timestamp {
        for book in [
            run_ports::Book::Command(enqueue_book()),
            run_ports::Book::Command(ask_book(n, timeout_seconds)),
        ] {
            core.edge()
                .send(book)
                .await
                .unwrap_or_else(|failure| panic!("{failure:?}"));
        }
        let cover = run_cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        let book = angzarr_embedded::EventStore::read(core.store(), stream, 0, None)
            .await
            .unwrap();
        let asked = book
            .pages
            .iter()
            .find(|page| match &page.body {
                Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                    matches!(RunEvent::from_any(event), Ok(RunEvent::RunAsked(_)))
                }
                _ => false,
            })
            .expect("the ask is recorded");
        let recorded = asked.meta.as_ref().unwrap().recorded_at.unwrap();
        runs::ask_expiry_at(recorded, timeout_seconds)
    }

    pub(super) async fn answer(core: &Core, n: u8) {
        core.edge()
            .handle(answer_book(n))
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// How many times ask `n` recorded it expired.
    async fn expired(core: &Core, n: u8) -> usize {
        let cover = run_cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        angzarr_embedded::EventStore::read(core.store(), stream, 0, None)
            .await
            .unwrap()
            .pages
            .into_iter()
            .filter_map(|page| match page.body {
                Some(angzarr_embedded::v1::event_page::Body::Event(event)) => Some(event),
                _ => None,
            })
            .filter(|event| {
                matches!(
                    RunEvent::from_any(event),
                    Ok(RunEvent::RunAskSettled(runs::RunAskSettled {
                        outcome: runs::RunAskSettledOutcome::Expired(_),
                        request_id: id,
                    })) if id == request_id(n)
                )
            })
            .count()
    }

    /// An approval ask nobody answers is expired by its alarm at its time, once and not a moment
    /// before (step 8 U5, D11, D12).
    #[test]
    fn an_ask_nobody_answers_is_expired_by_its_alarm_at_its_time() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            let expires = ask(&core, 1, 300).await;
            let before = Timestamp {
                seconds: expires.seconds - 1,
                nanos: expires.nanos,
            };
            let clock = Arc::new(FakeClock::at(before.seconds));
            clock.set(before);
            let (said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(before).await;
            assert_eq!(expired(&core, 1).await, 0, "not yet");
            clock.set(expires);
            scheduler.wake();
            scheduler.fired(1).await;
            assert_eq!(expired(&core, 1).await, 1);
            assert!(
                said.lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.starts_with("alarm fired: ")
                        && line.contains("run-ask-expiry:")),
                "{:?}",
                said.lock().unwrap()
            );
            // Its time past again changes nothing.
            clock.set(at(expires.seconds + 60));
            scheduler.wake();
            scheduler.ticked_at(at(expires.seconds + 60)).await;
            assert_eq!(expired(&core, 1).await, 1);
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }

    /// An answered ask's alarm is cancelled, so its time passing expires nothing and no alarm
    /// fires.
    #[test]
    fn an_answered_ask_is_never_expired() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            let expires = ask(&core, 2, 300).await;
            answer(&core, 2).await;
            let clock = Arc::new(FakeClock::at(expires.seconds + 1));
            let (said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(at(expires.seconds + 1)).await;
            assert_eq!(expired(&core, 2).await, 0);
            assert!(
                !said
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.starts_with("alarm fired")),
                "{:?}",
                said.lock().unwrap()
            );
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }
}

// A run's lease: production's consumers, a run enqueued and leased through
// the core, the scheduler on a fake clock. The scheduler is no part of a
// lease's life.
mod leases {
    use std::sync::Arc;
    use std::time::Duration;

    use angzarr_embedded::v1::{CommandBook, Cover, FactOrigin, ReferenceBook};
    use angzarr_embedded::{
        Any, CommandBookExt as _, Payload as _, ReferenceBookExt as _, StreamRef, Timestamp,
    };
    use run_ports::Edge as _;
    use runs::{
        run_root, CredentialEvidence, EndCause, EnqueueRun, RecordLeaseTaken, RecordRunnerStarted,
        RunCommand, RunEvent, RunMode, RUN_DOMAIN,
    };
    use scheduler_ports::FakeClock;

    use super::{core_over, home, log, scheduler, Core};
    use crate::core_link::ALARM_CONSUMERS;

    const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";
    const HOLDER: &str = "frontend:4242";

    fn cover() -> Cover {
        Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(run_root(SESSION, 1)),
            edition: None,
        }
    }

    fn fact(
        fact: impl angzarr_embedded::markup::DomainMessage,
        external_id: &str,
    ) -> ReferenceBook {
        ReferenceBook::fact(
            cover(),
            Any::from_msg(&fact.to_wire()).unwrap(),
            FactOrigin {
                external_id: external_id.to_string(),
                description: String::new(),
            },
        )
    }

    async fn enqueue(core: &Core) {
        let command: RunCommand = EnqueueRun {
            face: None,
            session: SESSION.to_string(),
            incarnation: 1,
            mode: RunMode::Interactive,
            prompt_given: true,
            engine: "claude-code".to_string(),
            drivable_engines: vec!["claude-code".to_string()],
            credential: CredentialEvidence {
                file_only: false,
                builtin_variables: Vec::new(),
                accepted_variables: Vec::new(),
                accepted_set: false,
            },
            fatal_findings: 0,
            fatal: Vec::new(),
            untrusted_settings: Vec::new(),
            grant: None,
            spec: None,
            session_runtime: String::new(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            location: None,
        }
        .into();
        core.edge()
            .handle(CommandBook::command_of(cover(), &command))
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
        core.edge()
            .record(fact(
                RecordRunnerStarted {
                    runtime: "fake".to_string(),
                    workspace: "/w".to_string(),
                    pid: 7,
                },
                "started:r",
            ))
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    async fn send(core: &Core, book: impl Into<run_ports::Book>) {
        core.edge()
            .send(book.into())
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// The run's events, each with its recorded instant.
    async fn events(core: &Core) -> Vec<(RunEvent, Timestamp)> {
        let cover = cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        angzarr_embedded::EventStore::read(core.store(), stream, 0, None)
            .await
            .unwrap()
            .pages
            .into_iter()
            .filter_map(|page| {
                let at = page.meta.as_ref()?.recorded_at?;
                match page.body {
                    Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                        Some((RunEvent::from_any(&event).ok()?, at))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    async fn ended(core: &Core) -> Vec<(EndCause, String)> {
        events(core)
            .await
            .into_iter()
            .filter_map(|(event, _)| match event {
                RunEvent::RunEnded(ended) => Some((ended.cause, ended.detail)),
                _ => None,
            })
            .collect()
    }

    /// When the lease taken at `taken` (an event's recorded instant) runs out.
    fn runs_out(taken: Timestamp, ttl: u32) -> Timestamp {
        runs::lease_expires(taken, ttl)
    }

    fn at(t: Timestamp) -> Timestamp {
        t
    }

    fn take() -> RecordLeaseTaken {
        RecordLeaseTaken {
            holder: HOLDER.to_string(),
            ttl_seconds: 30,
        }
    }

    /// A run's lease arms no alarm: the daemon's liveness watch alone ends a run whose holder went
    /// silent, so the scheduler fires nothing however long the lease has run.
    #[test]
    fn a_lease_arms_no_alarm_and_its_time_passing_ends_nothing() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            enqueue(&core).await;
            send(&core, fact(take(), "lease:r:frontend:4242:take")).await;
            let taken = events(&core)
                .await
                .into_iter()
                .find_map(|(e, at)| matches!(e, RunEvent::LeaseTaken(_)).then_some(at))
                .expect("the lease was recorded");
            let later = Timestamp {
                seconds: runs_out(taken, 30).seconds + 60,
                nanos: 0,
            };
            let clock = Arc::new(FakeClock::at(later.seconds));
            let (said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(at(later)).await;
            assert_eq!(ended(&core).await, vec![]);
            assert!(
                !said
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.starts_with("alarm fired")),
                "{:?}",
                said.lock().unwrap()
            );
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }
}

// A titler's backoff (production's consumers, the scheduler on a fake
// clock): a retryable failure arms its retry, and the alarm fires at its
// backoff, which wakes the daemon's round. RED when the sessions' title-retry
// policy is not among `ALARM_CONSUMERS`: no alarm is armed and none fires.
mod title_retries {
    use std::sync::Arc;
    use std::time::Duration;

    use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
    use angzarr_embedded::{CommandBookExt as _, Payload as _, StreamRef, Timestamp};
    use run_ports::Edge as _;
    use scheduler_ports::FakeClock;
    use sessions::{
        fact_book, MintSession, Origin, RecordTitleFailed, SessionCommand, SessionEvent,
        TitleFailureKind, SESSION_DOMAIN,
    };

    use super::{core_over, home, log, scheduler, Core};
    use crate::core_link::ALARM_CONSUMERS;

    fn cover() -> Cover {
        Cover {
            aggregate: SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([9; 16])),
            edition: None,
        }
    }

    async fn send(core: &Core, book: impl Into<run_ports::Book>) {
        core.edge()
            .send(book.into())
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// The session's events, each with its recorded instant.
    async fn events(core: &Core) -> Vec<(SessionEvent, Timestamp)> {
        let cover = cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        angzarr_embedded::EventStore::read(core.store(), stream, 0, None)
            .await
            .unwrap()
            .pages
            .into_iter()
            .filter_map(|page| {
                let at = page.meta.as_ref()?.recorded_at?;
                match page.body {
                    Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                        Some((SessionEvent::from_any(&event).ok()?, at))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    /// A retryable titler failure arms its retry alarm, which fires at its backoff and not
    /// before; red if the sessions' title-retry policy is not among the alarm consumers.
    #[test]
    fn a_retryable_title_failure_is_owed_its_retry_at_its_backoff() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            send(
                &core,
                CommandBook::command_of(
                    cover(),
                    &SessionCommand::from(MintSession {
                        harp: "amber-swift-owl".to_string(),
                        project_id: "calm-otter".to_string(),
                        project_dir: "/w".to_string(),
                        output_dir: "/o".to_string(),
                        engine: "claude-code".to_string(),
                        origin: Origin::Session,
                        started_at: None,
                        depth: 0,
                        owner: None,
                        workspace: String::new(),
                        title: None,
                        runtime: String::new(),
                    }),
                ),
            )
            .await;
            send(
                &core,
                fact_book(
                    cover(),
                    &RecordTitleFailed {
                        retitle: String::new(),
                        reason: "run-application-empty-answer".to_string(),
                        attempt: 1,
                        kind: TitleFailureKind::Retryable,
                        inputs: "agent=a".to_string(),
                    },
                    "title-failed:1",
                ),
            )
            .await;
            let failed_at = events(&core)
                .await
                .into_iter()
                .find_map(|(e, at)| matches!(e, SessionEvent::TitleFailed(_)).then_some(at))
                .expect("the failure was recorded");
            let due = Timestamp {
                seconds: failed_at.seconds + sessions::title_backoff_seconds(1).unwrap(),
                nanos: failed_at.nanos,
            };
            let before = Timestamp {
                seconds: due.seconds - 1,
                nanos: due.nanos,
            };
            let clock = Arc::new(FakeClock::at(before.seconds));
            clock.set(before);
            let (said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(before).await;
            assert!(
                !said
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.starts_with("alarm fired")),
                "not yet"
            );
            clock.set(due);
            scheduler.wake();
            scheduler.fired(1).await;
            assert!(
                said.lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.starts_with("alarm fired: ") && line.contains("title-retry:")),
                "{:?}",
                said.lock().unwrap()
            );
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }
}

// An owed incarnation's lease (production's consumers, the scheduler on a fake clock): the
// mint owes an incarnation and arms the alarm that ends it `orphaned` when no run's lease is
// taken for it in time, however many daemons that takes. RED when the owed-lease policy is
// not among `ALARM_CONSUMERS`: no alarm is armed, and the incarnation stays open.
mod owed_leases {
    use std::sync::Arc;
    use std::time::Duration;

    use angzarr_embedded::v1::{CommandBook, Cover, FactOrigin, ReferenceBook, Uuid};
    use angzarr_embedded::{
        Any, CommandBookExt as _, Payload as _, ReferenceBookExt as _, StreamRef, Timestamp,
    };
    use run_ports::Edge as _;
    use runs::{
        run_root, CredentialEvidence, EnqueueRun, RecordLeaseTaken, RunCommand, RunMode, RUN_DOMAIN,
    };
    use scheduler_ports::FakeClock;
    use sessions::{
        MintSession, Origin, SessionCommand, SessionEvent, SessionRef, CAUSE_ORPHANED,
        OWED_LEASE_SECONDS, SESSION_DOMAIN,
    };

    use super::{core_over, home, log, scheduler, Core};
    use crate::core_link::ALARM_CONSUMERS;

    const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";

    fn session_cover() -> Cover {
        Cover {
            aggregate: SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(
                *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
            )),
            edition: None,
        }
    }

    fn run_cover() -> Cover {
        Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(run_root(SESSION, 1)),
            edition: None,
        }
    }

    async fn send(core: &Core, book: impl Into<run_ports::Book>) {
        core.edge()
            .send(book.into())
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// A mint of the session, owing its first incarnation: a child when `owner` is given.
    async fn mint(core: &Core, owner: Option<SessionRef>) {
        let depth = u32::from(owner.is_some());
        send(
            core,
            CommandBook::command_of(
                session_cover(),
                &SessionCommand::from(MintSession {
                    harp: "amber-swift-owl".to_string(),
                    project_id: "calm-otter".to_string(),
                    project_dir: "/w".to_string(),
                    output_dir: "/o".to_string(),
                    engine: "claude-code".to_string(),
                    origin: Origin::Session,
                    started_at: None,
                    depth,
                    owner,
                    workspace: String::new(),
                    title: None,
                    runtime: String::new(),
                }),
            ),
        )
        .await;
    }

    /// The session's events, each with its recorded instant.
    async fn events(core: &Core) -> Vec<(SessionEvent, Timestamp)> {
        let cover = session_cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        angzarr_embedded::EventStore::read(core.store(), stream, 0, None)
            .await
            .unwrap()
            .pages
            .into_iter()
            .filter_map(|page| {
                let at = page.meta.as_ref()?.recorded_at?;
                match page.body {
                    Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                        Some((SessionEvent::from_any(&event).ok()?, at))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    /// The incarnations the session ended, with their causes.
    async fn ended(core: &Core) -> Vec<(u32, String)> {
        events(core)
            .await
            .into_iter()
            .filter_map(|(event, _)| match event {
                SessionEvent::IncarnationEnded(ended) => Some((ended.incarnation, ended.cause)),
                _ => None,
            })
            .collect()
    }

    /// The instant the mint's owing was recorded, and the instant its lease lapses.
    async fn owed_at(core: &Core) -> (Timestamp, Timestamp) {
        let owed = events(core)
            .await
            .into_iter()
            .find_map(|(e, at)| matches!(e, SessionEvent::IncarnationOwed(_)).then_some(at))
            .expect("the mint owed an incarnation");
        let due = Timestamp {
            seconds: owed.seconds + OWED_LEASE_SECONDS,
            nanos: owed.nanos,
        };
        (owed, due)
    }

    fn before(due: Timestamp) -> Timestamp {
        Timestamp {
            seconds: due.seconds - 1,
            nanos: due.nanos,
        }
    }

    fn orphaned(incarnation: u32) -> (u32, String) {
        (incarnation, CAUSE_ORPHANED.to_string())
    }

    /// An incarnation no run claims lapses, `orphaned`, at its lease's end and not before.
    #[test]
    fn an_incarnation_no_runner_claims_lapses_orphaned_at_its_lease() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            mint(&core, None).await;
            let (_, due) = owed_at(&core).await;
            let clock = Arc::new(FakeClock::at(before(due).seconds));
            clock.set(before(due));
            let (_said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(before(due)).await;
            assert_eq!(ended(&core).await, vec![], "not yet");
            clock.set(due);
            scheduler.wake();
            scheduler.fired(1).await;
            assert_eq!(ended(&core).await, vec![orphaned(1)]);
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }

    /// The lapse survives the daemon that armed it: a daemon killed while the incarnation was
    /// owed leaves the alarm in the store, the next daemon's scheduler fires it, once, and a
    /// further daemon ends nothing more.
    #[test]
    fn an_owed_lease_armed_before_a_kill_lapses_in_the_next_daemon() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            mint(&core, None).await;
            let (owed, due) = owed_at(&core).await;
            let clock = Arc::new(FakeClock::at(owed.seconds));
            clock.set(owed);
            let (_said, say) = log();
            let mut first = scheduler(&core, dues, &clock, say);
            first.wake();
            first.ticked_at(owed).await;
            first.kill();
            drop(core);
            for now in [due.seconds + 5, due.seconds + 65] {
                let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
                let now_at = Timestamp {
                    seconds: now,
                    nanos: 0,
                };
                let clock = Arc::new(FakeClock::at(now));
                let (_said, say) = log();
                let mut next = scheduler(&core, dues, &clock, say);
                next.ticked_at(now_at).await;
                assert_eq!(ended(&core).await, vec![orphaned(1)], "once, at {now}");
                assert!(next.stop(Duration::from_secs(10)).await);
                core.close().await.unwrap();
            }
        });
    }

    /// A run's lease taken for the incarnation claims it: its time passing ends nothing.
    #[test]
    fn a_leased_run_claims_the_incarnation_so_its_lease_never_lapses() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            mint(&core, None).await;
            let (_, due) = owed_at(&core).await;
            let command: RunCommand = EnqueueRun {
                face: None,
                session: SESSION.to_string(),
                incarnation: 1,
                mode: RunMode::Interactive,
                prompt_given: true,
                engine: "claude-code".to_string(),
                drivable_engines: vec!["claude-code".to_string()],
                credential: CredentialEvidence {
                    file_only: false,
                    builtin_variables: Vec::new(),
                    accepted_variables: Vec::new(),
                    accepted_set: false,
                },
                fatal_findings: 0,
                fatal: Vec::new(),
                untrusted_settings: Vec::new(),
                grant: None,
                spec: None,
                session_runtime: String::new(),
                owner: None,
                harp: String::new(),
                open_incarnation: None,
                location: None,
            }
            .into();
            core.edge()
                .handle(CommandBook::command_of(run_cover(), &command))
                .await
                .unwrap_or_else(|failure| panic!("{failure:?}"));
            send(
                &core,
                ReferenceBook::fact(
                    run_cover(),
                    Any::from_msg(&angzarr_embedded::markup::DomainMessage::to_wire(
                        &RecordLeaseTaken {
                            holder: "runner:r".to_string(),
                            ttl_seconds: 60,
                        },
                    ))
                    .unwrap(),
                    FactOrigin {
                        external_id: "lease:r:runner:r:take".to_string(),
                        description: String::new(),
                    },
                ),
            )
            .await;
            let later = Timestamp {
                seconds: due.seconds + 600,
                nanos: 0,
            };
            let clock = Arc::new(FakeClock::at(later.seconds));
            let (said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(later).await;
            assert_eq!(ended(&core).await, vec![]);
            assert!(
                !said
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.starts_with("alarm fired")),
                "{:?}",
                said.lock().unwrap()
            );
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }

    /// A child whose runner was never spawned lapses as any owed incarnation does: it ends
    /// `orphaned`, and, having bound no conversation, is owed its next incarnation fresh, whose
    /// own lease is armed in turn.
    #[test]
    fn a_child_whose_runner_was_never_spawned_lapses_and_is_owed_a_fresh_incarnation() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            let owner = SessionRef {
                project_id: "calm-otter".to_string(),
                session: "5f0c7a52-1111-5111-8111-000000000002".to_string(),
            };
            mint(&core, Some(owner)).await;
            let (_, due) = owed_at(&core).await;
            let clock = Arc::new(FakeClock::at(due.seconds));
            clock.set(due);
            let (_said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(due).await;
            assert_eq!(ended(&core).await, vec![orphaned(1)]);
            let owed: Vec<(u32, String)> = events(&core)
                .await
                .into_iter()
                .filter_map(|(event, _)| match event {
                    SessionEvent::IncarnationOwed(owed) => Some((owed.incarnation, owed.reason)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                owed,
                vec![(1, "first".to_string()), (2, "fresh".to_string())]
            );
            // The fresh incarnation is owed a lease of its own, so the next lapse ends it too.
            let next = Timestamp {
                seconds: due.seconds + OWED_LEASE_SECONDS + 5,
                nanos: 0,
            };
            clock.set(next);
            scheduler.wake();
            scheduler.ticked_at(next).await;
            assert_eq!(ended(&core).await, vec![orphaned(1), orphaned(2)]);
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }
}

// A handed titler launch's alarm (production's consumers, the scheduler on a fake clock): the
// hand-off arms the alarm that records the attempt as a failed one when no run is enqueued for
// it in time, however many daemons that takes. RED when the title-handed policy is not among
// `ALARM_CONSUMERS`: no alarm is armed, and the attempt stays handed and unrun for good.
mod handed_titles {
    use std::sync::Arc;
    use std::time::Duration;

    use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
    use angzarr_embedded::{CommandBookExt as _, Payload as _, StreamRef, Timestamp};
    use run_ports::Edge as _;
    use runs::{
        run_root, CredentialEvidence, EnqueueRun, LaunchSpec, RunCommand, RunMode, TitlePurpose,
        RUN_DOMAIN,
    };
    use scheduler_ports::FakeClock;
    use sessions::{
        title_handed_at, MintSession, Origin, RecordOneShotHanded, SessionCommand, SessionEvent,
        TitleFailureKind, SESSION_DOMAIN, TITLE_LAUNCH_LOST,
    };

    use super::{core_over, home, log, scheduler, Core};
    use crate::core_link::ALARM_CONSUMERS;

    const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";

    fn session_cover() -> Cover {
        Cover {
            aggregate: SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(
                *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
            )),
            edition: None,
        }
    }

    async fn send(core: &Core, book: impl Into<run_ports::Book>) {
        core.edge()
            .send(book.into())
            .await
            .unwrap_or_else(|failure| panic!("{failure:?}"));
    }

    /// A mint of the session, a person's, which the titler wants a title for.
    async fn mint(core: &Core) {
        send(
            core,
            CommandBook::command_of(
                session_cover(),
                &SessionCommand::from(MintSession {
                    harp: "amber-swift-owl".to_string(),
                    project_id: "calm-otter".to_string(),
                    project_dir: "/w".to_string(),
                    output_dir: "/o".to_string(),
                    engine: "claude-code".to_string(),
                    origin: Origin::Session,
                    started_at: None,
                    depth: 0,
                    owner: None,
                    workspace: String::new(),
                    title: None,
                    runtime: String::new(),
                }),
            ),
        )
        .await;
    }

    /// The attempt `attempt` of the automatic title handed, as its daemon records it before
    /// the launch.
    async fn hand(core: &Core, attempt: u32) {
        let fact = RecordOneShotHanded {
            retitle: String::new(),
            attempt,
        };
        let key = sessions::title_run_key(SESSION, "", attempt);
        send(core, sessions::fact_book(session_cover(), &fact, &key)).await;
    }

    /// The session's events, each with its recorded instant.
    async fn events(core: &Core) -> Vec<(SessionEvent, Timestamp)> {
        let cover = session_cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        angzarr_embedded::EventStore::read(core.store(), stream, 0, None)
            .await
            .unwrap()
            .pages
            .into_iter()
            .filter_map(|page| {
                let at = page.meta.as_ref()?.recorded_at?;
                match page.body {
                    Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                        Some((SessionEvent::from_any(&event).ok()?, at))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    /// The titler failures the session holds: attempt, kind and reason.
    async fn failures(core: &Core) -> Vec<(u32, TitleFailureKind, String)> {
        events(core)
            .await
            .into_iter()
            .filter_map(|(event, _)| match event {
                SessionEvent::TitleFailed(failed) => {
                    Some((failed.attempt, failed.kind, failed.reason))
                }
                _ => None,
            })
            .collect()
    }

    /// The instant the hand-off was recorded, and the instant its launch is counted lost.
    async fn handed_at(core: &Core) -> (Timestamp, Timestamp) {
        let handed = events(core)
            .await
            .into_iter()
            .find_map(|(e, at)| matches!(e, SessionEvent::OneShotHanded(_)).then_some(at))
            .expect("the launch was handed");
        (handed, title_handed_at(handed))
    }

    fn before(due: Timestamp) -> Timestamp {
        Timestamp {
            seconds: due.seconds - 1,
            nanos: due.nanos,
        }
    }

    fn lost(attempt: u32) -> (u32, TitleFailureKind, String) {
        (
            attempt,
            TitleFailureKind::Retryable,
            TITLE_LAUNCH_LOST.to_string(),
        )
    }

    /// A launch handed and never enqueued is a failed attempt at its alarm's time and not
    /// before: retryable, coded, once.
    #[test]
    fn a_titler_handed_and_never_enqueued_is_a_failed_attempt_at_its_alarm() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            mint(&core).await;
            hand(&core, 1).await;
            let (_, due) = handed_at(&core).await;
            let clock = Arc::new(FakeClock::at(before(due).seconds));
            clock.set(before(due));
            let (_said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(before(due)).await;
            assert_eq!(failures(&core).await, vec![], "not yet");
            clock.set(due);
            scheduler.wake();
            scheduler.fired(1).await;
            assert_eq!(failures(&core).await, vec![lost(1)]);
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }

    /// The failure survives the daemon that armed the alarm: a daemon killed after it handed the
    /// launch and before it enqueued a run leaves the alarm in the store, the next daemon's
    /// scheduler fires it, once, and a further daemon records nothing more.
    #[test]
    fn a_launch_handed_before_a_kill_is_a_failed_attempt_in_the_next_daemon() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            mint(&core).await;
            hand(&core, 1).await;
            let (handed, due) = handed_at(&core).await;
            let clock = Arc::new(FakeClock::at(handed.seconds));
            clock.set(handed);
            let (_said, say) = log();
            let mut first = scheduler(&core, dues, &clock, say);
            first.wake();
            first.ticked_at(handed).await;
            first.kill();
            drop(core);
            for now in [due.seconds + 5, due.seconds + 65] {
                let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
                let now_at = Timestamp {
                    seconds: now,
                    nanos: 0,
                };
                let clock = Arc::new(FakeClock::at(now));
                let (_said, say) = log();
                let mut next = scheduler(&core, dues, &clock, say);
                next.ticked_at(now_at).await;
                assert_eq!(failures(&core).await, vec![lost(1)], "once, at {now}");
                assert!(next.stop(Duration::from_secs(10)).await);
                core.close().await.unwrap();
            }
        });
    }

    /// A run enqueued for the attempt claims it: its time passing records nothing.
    #[test]
    fn a_titler_run_enqueued_for_the_attempt_claims_it_so_its_alarm_never_fires() {
        let (fs, runtime) = home();
        runtime.block_on(async {
            let (core, dues) = core_over(&fs, ALARM_CONSUMERS).await;
            mint(&core).await;
            hand(&core, 1).await;
            let (_, due) = handed_at(&core).await;
            let command: RunCommand = EnqueueRun {
                face: None,
                session: SESSION.to_string(),
                incarnation: 1,
                mode: RunMode::OneShot,
                prompt_given: true,
                engine: "claude-code".to_string(),
                drivable_engines: vec!["claude-code".to_string()],
                credential: CredentialEvidence {
                    file_only: false,
                    builtin_variables: Vec::new(),
                    accepted_variables: Vec::new(),
                    accepted_set: false,
                },
                fatal_findings: 0,
                fatal: Vec::new(),
                untrusted_settings: Vec::new(),
                grant: None,
                spec: Some(LaunchSpec {
                    title: Some(TitlePurpose {
                        session: SESSION.to_string(),
                        project_id: "calm-otter".to_string(),
                        retitle: String::new(),
                        attempt: 1,
                        inputs: String::new(),
                    }),
                    ..LaunchSpec::default()
                }),
                session_runtime: String::new(),
                owner: None,
                harp: String::new(),
                open_incarnation: None,
                location: None,
            }
            .into();
            core.edge()
                .handle(CommandBook::command_of(
                    Cover {
                        aggregate: RUN_DOMAIN.to_string(),
                        root: Some(run_root(SESSION, 1)),
                        edition: None,
                    },
                    &command,
                ))
                .await
                .unwrap_or_else(|failure| panic!("{failure:?}"));
            let later = Timestamp {
                seconds: due.seconds + 600,
                nanos: 0,
            };
            let clock = Arc::new(FakeClock::at(later.seconds));
            let (said, say) = log();
            let mut scheduler = scheduler(&core, dues, &clock, say);
            scheduler.ticked_at(later).await;
            assert_eq!(failures(&core).await, vec![]);
            assert!(
                !said
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.starts_with("alarm fired") && line.contains("title-handed:")),
                "{:?}",
                said.lock().unwrap()
            );
            assert!(scheduler.stop(Duration::from_secs(10)).await);
            core.close().await.unwrap();
        });
    }
}
