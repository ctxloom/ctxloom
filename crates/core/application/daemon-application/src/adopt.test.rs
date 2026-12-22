//! A daemon dying under a live TUI (owner, 2026-11-14): a new daemon adopts,
//! at its start, every run the store holds (a restart ends no run), and takes over their end path,
//! over the real aggregates (run-launcher's `TestEdge`) and the leases the
//! runs hold: a frontend's is adopted, a lapse is the scheduler's alarm,
//! delivered by the test.

use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::Cover;
use angzarr_embedded::Payload;
use run_launcher::fakes::{uuid, TestEdge};
use runs::RunEvent;

use crate::tests::{ended, events, lapse, mint, ports, session_events, take_lease, Plans};
use crate::{Daemon, Ports};

const TUI: &str = "5f0c7a52-3333-5333-8333-000000000003";
/// The lease holder the frontend is, from before it asked (U5's race).
const FRONTEND: &str = "frontend:4242";
/// The daemon that prepared the session and was killed.
const KILLED: &str = "daemon:9";
/// The session's checkout, under ctxloom's own worktrees.
const CHECKOUT: &str = "/home/u/.ctxloom/worktrees/calm-otter/tui/dev";

/// The project's workspaces: what each was asked to remove, and why it
/// leaves one (work in it), when it does.
#[derive(Default)]
pub(crate) struct Checkouts(pub(crate) Mutex<Vec<String>>, pub(crate) Option<String>);

impl isolation_ports::Workspaces for Checkouts {
    fn prepare(
        &self,
        _: &isolation_ports::Request,
    ) -> Result<isolation_ports::Checkout, isolation_ports::Failure> {
        unreachable!("an adopted run is placed by its first daemon")
    }

    fn session_known(&self, _: &str) -> Result<bool, isolation_ports::Failure> {
        Ok(true)
    }

    fn scratch(
        &self,
        _: Option<&str>,
    ) -> Result<Vec<isolation_ports::Scratch>, isolation_ports::Failure> {
        Ok(Vec::new())
    }

    fn place_files(
        &self,
        _: &str,
        _: &[isolation_ports::PlacedFile],
    ) -> Result<(), isolation_ports::Failure> {
        Ok(())
    }

    fn remove_files(&self, _: &str, _: &[String]) {}

    fn inspect(&self, path: &str) -> isolation_ports::Standing {
        isolation_ports::Standing::Unresolved(path.to_string())
    }

    fn remove(&self, repo_dir: &str, path: &str) -> isolation_ports::Removal {
        self.0.lock().unwrap().push(format!("{repo_dir} {path}"));
        match &self.1 {
            Some(why) => isolation_ports::Removal::Left(why.clone()),
            None => isolation_ports::Removal::Removed,
        }
    }
}

pub(crate) struct AllCheckouts(pub(crate) Arc<Checkouts>);

impl crate::ChildWorkspaces for AllCheckouts {
    fn of(
        &self,
        _: &str,
        _: &str,
        _: Option<&std::collections::BTreeMap<String, String>>,
    ) -> Arc<dyn isolation_ports::Workspaces + Send + Sync> {
        Arc::clone(&self.0) as Arc<dyn isolation_ports::Workspaces + Send + Sync>
    }
}

struct Rig {
    edge: Arc<TestEdge>,
    checkouts: Arc<Checkouts>,
    said: Arc<Mutex<Vec<String>>>,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            edge: Arc::new(TestEdge::new()),
            checkouts: Arc::new(Checkouts::default()),
            said: Arc::default(),
        }
    }

    /// A daemon started over the rig's store, after the one that prepared
    /// the session was killed.
    fn daemon(&self) -> Daemon<TestEdge> {
        let said = Arc::clone(&self.said);
        Daemon::new(Ports {
            place: crate::Place {
                home: "/home/u/.ctxloom".to_string(),
                program_dir: None,
                os: "linux".to_string(),
                user_home: None,
            },
            ..ports(
                &self.edge,
                Vec::new(),
                Plans::default(),
                Box::new(move |line| said.lock().unwrap().push(line.to_string())),
            )
        })
        .placing(Arc::new(AllCheckouts(Arc::clone(&self.checkouts))))
    }

    fn who(&self) -> runs_application::Identity {
        runs_application::Identity {
            run: runs::run_root(TUI, 1),
            session: uuid(TUI),
            incarnation: 1,
            harp: "tui".to_string(),
            depth: 0,
        }
    }

    /// The prepared session's run, enqueued and held by the frontend's lease,
    /// its start recorded when `started`.
    async fn prepared(&self, started: bool) {
        self.prepared_by(FRONTEND, started).await;
    }

    /// The prepared session's run, its lease taken by `holder`.
    async fn prepared_by(&self, holder: &str, started: bool) {
        mint(&self.edge, TUI, "tui", "claude-code", None).await;
        runs_application::Enqueuer::new(Arc::clone(&self.edge))
            .enqueue(runs_application::EnqueueRequest {
                session: TUI.to_string(),
                owner: None,
                harp: String::new(),
                footprint: Default::default(),
                open_incarnation: None,
                incarnation: 1,
                mode: runs::RunMode::Interactive,
                evidence: runs_application::Evidence::passing("claude-code"),
                grant: None,
                spec: None,
                location: None,
            })
            .await
            .unwrap();
        take_lease(&self.edge, TUI, holder).await;
        if started {
            self.report_started().await;
        }
    }

    /// The frontend's start report.
    async fn report_started(&self) {
        runs_application::Facts::new(Arc::clone(&self.edge))
            .record(
                &self.who(),
                runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                    runtime: "claude-code".to_string(),
                    workspace: CHECKOUT.to_string(),
                    pid: 4242,
                }),
            )
            .await
            .unwrap();
    }

    /// The frontend's exit report.
    async fn report_exited(&self) {
        runs_application::Facts::new(Arc::clone(&self.edge))
            .record(
                &self.who(),
                runs_application::RunnerFact::RunExited(runs::RecordRunExited {
                    detail: String::new(),
                    code: 0,
                    signal: 0,
                    diagnosis: Default::default(),
                }),
            )
            .await
            .unwrap();
    }

    fn run(&self) -> Cover {
        Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(TUI, 1)),
            edition: None,
        }
    }

    /// The run's ends, as its stream holds them.
    async fn run_ends(&self) -> Vec<RunEvent> {
        events(&self.edge, &self.run())
            .await
            .into_iter()
            .map(|any| RunEvent::from_any(&any).unwrap())
            .filter(|event| matches!(event, RunEvent::RunEnded(_)))
            .collect()
    }

    /// The notices of each `RunNoticed` the run's stream holds (the codes).
    async fn noticed(&self) -> Vec<Vec<String>> {
        events(&self.edge, &self.run())
            .await
            .into_iter()
            .filter_map(|any| match RunEvent::from_any(&any).unwrap() {
                RunEvent::RunNoticed(noticed) => {
                    Some(noticed.notices.into_iter().map(|n| n.code).collect())
                }
                _ => None,
            })
            .collect()
    }

    async fn incarnations_ended(&self) -> Vec<(u32, String)> {
        ended(&session_events(&self.edge, TUI).await)
    }

    fn removed(&self) -> Vec<String> {
        self.checkouts.0.lock().unwrap().clone()
    }
}

fn causes(ends: &[RunEvent]) -> Vec<runs::EndCause> {
    ends.iter()
        .filter_map(|event| match event {
            RunEvent::RunEnded(ended) => Some(ended.cause),
            _ => None,
        })
        .collect()
}

/// (1) A daemon killed under a live TUI: the next daemon's start finds the
/// run's lease a live frontend's, ends nothing and adopts the run; the
/// frontend's exit report then ends the incarnation `runner-exit` and lets the
/// checkout go WIP-safe, as the first daemon would have.
#[tokio::test]
async fn test_a_new_daemon_adopts_a_live_tuis_run_and_its_exit_ends_the_incarnation_and_the_checkout(
) {
    let rig = Rig::new();
    rig.prepared(true).await;
    let mut daemon = rig.daemon();
    let swept = daemon.start_up().await.unwrap();
    assert!(swept.is_empty(), "its frontend holds its lease: {swept:?}");
    assert_eq!(daemon.adopted_runs().len(), 1, "adopted");
    // While the TUI runs, nothing is ended.
    assert!(!daemon.end_the_adopted().await);
    assert!(rig.run_ends().await.is_empty());
    assert!(rig.incarnations_ended().await.is_empty());
    // The frontend reports the exit.
    rig.report_exited().await;
    assert!(daemon.end_the_adopted().await);
    assert_eq!(causes(&rig.run_ends().await), [runs::EndCause::RunnerExit]);
    assert_eq!(
        rig.incarnations_ended().await,
        [(1, "runner-exit".to_string())]
    );
    assert_eq!(rig.removed(), [format!("/work {CHECKOUT}")]);
    assert!(daemon.adopted_runs().is_empty(), "its end path is done");
    // Nothing more, round after round.
    assert!(!daemon.end_the_adopted().await);
    assert_eq!(rig.removed().len(), 1);
    let said = rig.said.lock().unwrap().join("\n");
    assert!(said.contains("adopted"), "{said}");
}

/// A round reads an adopted run's stream from where the last one got to: the run may be long, and
/// every round of the daemon asks. What it read of the start is kept for the end path.
#[tokio::test]
async fn test_a_round_reads_only_what_an_adopted_runs_stream_added() {
    let rig = Rig::new();
    rig.prepared(true).await;
    let mut daemon = rig.daemon();
    daemon.start_up().await.unwrap();
    assert!(!daemon.end_the_adopted().await);
    let held = u64::try_from(events(&rig.edge, &rig.run()).await.len()).unwrap();
    let next = |daemon: &Daemon<TestEdge>| -> Vec<u64> {
        daemon.adopted_runs().values().map(|a| a.next).collect()
    };
    assert_eq!(next(&daemon), [held], "the round got to the stream's end");
    // A round with nothing new asks from there, and what it knew stands.
    assert!(!daemon.end_the_adopted().await);
    assert_eq!(next(&daemon), [held]);
    rig.report_exited().await;
    assert!(daemon.end_the_adopted().await);
    assert_eq!(
        rig.removed(),
        [format!("/work {CHECKOUT}")],
        "the workspace read rounds ago"
    );
}

/// What a watch of a terminal session's run waits for: its end is told with what its daemon said
/// after the exit (`RunNoticed`), which the hosting thread of the daemon that prepared the session
/// records. That thread died with its daemon, so the daemon that adopted the run says it (nothing
/// to say but the word): once, and without a notice the first daemon's checkout let go would not
/// have made either. Without it a frontend that outlived its daemon waits out its last word for an
/// end that cannot come.
#[tokio::test]
async fn test_an_adopted_terminal_run_that_ended_is_noticed_so_its_watch_is_told_its_end() {
    let rig = Rig::new();
    rig.prepared(true).await;
    let mut daemon = rig.daemon();
    daemon.start_up().await.unwrap();
    assert!(
        rig.noticed().await.is_empty(),
        "nothing noticed while it runs"
    );
    rig.report_exited().await;
    assert!(daemon.end_the_adopted().await);
    assert_eq!(
        rig.noticed().await,
        [Vec::<String>::new()],
        "the daemon spoke once, with nothing to say"
    );
    // Rounds after: the same once.
    assert!(!daemon.end_the_adopted().await);
    assert_eq!(rig.noticed().await.len(), 1);
}

/// The adopted run's lease is judged from the new daemon's first sight of it,
/// and the start records nothing for it: a grace is in memory, not an event.
#[tokio::test]
async fn test_a_new_daemon_adopts_a_runs_lease_and_records_nothing() {
    let rig = Rig::new();
    rig.prepared(true).await;
    let before = events(&rig.edge, &rig.run()).await.len();
    let mut daemon = rig.daemon();
    daemon.start_up().await.unwrap();
    assert_eq!(events(&rig.edge, &rig.run()).await.len(), before);
}

/// U5's start-report race, forced: the daemon is killed between the
/// frontend's plan request and its start report. The frontend took the run's
/// lease BEFORE it asked, so the next daemon's start reads it a frontend's:
/// the run is not orphaned but adopted, and once the frontend reports its
/// start and its exit the incarnation ends `runner-exit`.
#[tokio::test]
async fn test_a_daemon_started_between_the_plan_and_the_start_report_reads_the_frontend_alive() {
    let rig = Rig::new();
    rig.prepared(false).await;
    let mut daemon = rig.daemon();
    let swept = daemon.start_up().await.unwrap();
    assert!(
        swept.is_empty(),
        "its frontend holds the run's lease: {swept:?}"
    );
    assert!(!daemon.end_the_adopted().await);
    assert!(rig.run_ends().await.is_empty(), "not orphaned");
    // Its frontend starts the TUI and reports the start; then the TUI exits.
    rig.report_started().await;
    assert!(!daemon.end_the_adopted().await);
    rig.report_exited().await;
    assert!(daemon.end_the_adopted().await);
    assert_eq!(causes(&rig.run_ends().await), [runs::EndCause::RunnerExit]);
    assert_eq!(
        rig.incarnations_ended().await,
        [(1, "runner-exit".to_string())]
    );
    assert_eq!(rig.removed(), [format!("/work {CHECKOUT}")]);
}

/// A frontend gone without reporting stops renewing its lease; the
/// scheduler's alarm ends the run (runner loss, the TUI having started), and
/// what follows is the daemon's follow-up of every lapsed run: the adoption
/// lets the run go, and the incarnation ends `orphaned` with the checkout
/// let go.
#[tokio::test]
async fn test_an_adopted_frontend_that_stops_renewing_has_its_run_ended_by_the_lapse() {
    let rig = Rig::new();
    rig.prepared(true).await;
    let mut daemon = rig.daemon();
    daemon.start_up().await.unwrap();
    lapse(&rig.edge, TUI).await;
    assert!(daemon.end_the_adopted().await);
    assert_eq!(causes(&rig.run_ends().await), [runs::EndCause::RunnerLoss]);
    assert!(daemon.adopted_runs().is_empty());
    assert!(rig.incarnations_ended().await.is_empty());
    assert!(
        daemon
            .tick(&rig.edge.store, rig.edge.catalog(), false)
            .await
    );
    assert_eq!(
        rig.incarnations_ended().await,
        [(1, "orphaned".to_string())]
    );
    assert_eq!(rig.removed(), [format!("/work {CHECKOUT}")]);
    // Its late exit report records nothing more.
    rig.report_exited().await;
    assert_eq!(causes(&rig.run_ends().await), [runs::EndCause::RunnerLoss]);
}

/// A frontend that died before its start (its lease lapsing, no start
/// recorded) leaves its run orphaned, its incarnation `orphaned`, and nothing
/// to release: it never had a checkout.
#[tokio::test]
async fn test_an_adopted_run_whose_frontend_died_before_its_start_is_orphaned() {
    let rig = Rig::new();
    rig.prepared(false).await;
    let mut daemon = rig.daemon();
    daemon.start_up().await.unwrap();
    lapse(&rig.edge, TUI).await;
    assert!(daemon.end_the_adopted().await);
    daemon
        .tick(&rig.edge.store, rig.edge.catalog(), false)
        .await;
    assert_eq!(
        causes(&rig.run_ends().await),
        [runs::EndCause::LaunchOrphaned]
    );
    assert_eq!(
        rig.incarnations_ended().await,
        [(1, "orphaned".to_string())]
    );
    assert!(daemon.adopted_runs().is_empty());
    assert!(rig.removed().is_empty(), "it never had a checkout");
}

/// The idle count never takes an adopted run: its end path is the adoption's,
/// and counting runs judges none.
#[tokio::test]
async fn test_the_idle_count_leaves_an_adopted_run_to_its_end_path() {
    let rig = Rig::new();
    rig.prepared(true).await;
    let mut daemon = rig.daemon();
    daemon.start_up().await.unwrap();
    assert_eq!(daemon.live_run_count(), 1);
    assert!(rig.run_ends().await.is_empty(), "not swept as lost");
}

/// A restart ends no run: a run the killed daemon held the lease of (the daemon that prepared
/// it, killed before its frontend took over) is adopted like any other, and the start ends
/// nothing. Its holder, a daemon with no one to renew its lease, is judged like any holder, and
/// lapses when its time runs out: the run ends `runner-lost`, and its incarnation `orphaned`.
#[tokio::test]
async fn test_a_run_the_killed_daemon_held_is_adopted_and_lapses_with_its_holder() {
    let rig = Rig::new();
    rig.prepared_by(KILLED, true).await;
    let mut daemon = rig.daemon();
    let swept = daemon.start_up().await.unwrap();
    assert!(swept.is_empty(), "{swept:?}");
    assert_eq!(daemon.adopted_runs().len(), 1, "adopted");
    assert!(rig.run_ends().await.is_empty(), "a restart ends no run");
    lapse(&rig.edge, TUI).await;
    assert!(daemon.end_the_adopted().await);
    assert_eq!(causes(&rig.run_ends().await), [runs::EndCause::RunnerLoss]);
    daemon
        .tick(&rig.edge.store, rig.edge.catalog(), false)
        .await;
    assert_eq!(
        rig.incarnations_ended().await,
        [(1, "orphaned".to_string())]
    );
}

/// The launch window. A run owed a runner whose launcher (the killed daemon) took no lease for
/// a runner never spawned a process: nothing can call in, so the start ends it launch-orphaned
/// at once, and the incarnation is owed again.
#[tokio::test]
async fn test_an_owed_run_with_no_spawn_intended_is_orphaned_at_the_start() {
    let rig = Rig::new();
    rig.prepared_by(KILLED, false).await;
    let mut daemon = rig.daemon();
    let swept = daemon.start_up().await.unwrap();
    assert_eq!(swept.len(), 1, "{swept:?}");
    assert!(daemon.adopted_runs().is_empty());
    assert_eq!(
        causes(&rig.run_ends().await),
        [runs::EndCause::LaunchOrphaned]
    );
}

/// The launch window. A run owed a runner whose launcher took the runner's lease (its record of
/// the intent to spawn) before the daemon was killed may have a child: the start gives it its
/// grace to call in. It is adopted, ended by no start; a child that calls in renews the lease
/// (nothing is recorded), and one that never does lapses with the lease, launch-orphaned: the
/// launcher tried and the process is gone.
#[tokio::test]
async fn test_an_owed_run_with_a_spawn_intended_waits_its_grace_and_is_orphaned_if_no_child_calls_in(
) {
    let rig = Rig::new();
    let holder = crate::runner_holder(&crate::lease::run_text(TUI, 1));
    rig.prepared_by(&holder, false).await;
    let mut daemon = rig.daemon();
    let swept = daemon.start_up().await.unwrap();
    assert!(swept.is_empty(), "{swept:?}");
    assert_eq!(
        daemon.adopted_runs().len(),
        1,
        "adopted: its child may call in"
    );
    assert!(rig.run_ends().await.is_empty(), "not relaunched at once");
    lapse(&rig.edge, TUI).await;
    assert!(daemon.end_the_adopted().await);
    assert_eq!(
        causes(&rig.run_ends().await),
        [runs::EndCause::LaunchOrphaned]
    );
}

/// Adoption is the start's: a start tried again adopts nothing twice.
#[tokio::test]
async fn a_start_tried_again_adopts_a_run_once() {
    let rig = Rig::new();
    rig.prepared(true).await;
    let mut daemon = rig.daemon();
    for _ in 0..2 {
        daemon.start_up().await.unwrap();
    }
    assert_eq!(daemon.adopted_runs().len(), 1);
    let said = rig.said.lock().unwrap();
    assert_eq!(said.iter().filter(|l| l.contains("adopted")).count(), 1);
}

/// The hold of the TUI's session, as the start-up flush reaches it (OD-59
/// (2)): what it delivers when flushed (the frontend's exit report, held
/// while no daemon served), what it answers, and whom it was asked for.
struct Hold {
    edge: Arc<TestEdge>,
    who: runs_application::Identity,
    /// The start report it holds, delivered first when flushed.
    start: Option<runs::RecordRunnerStarted>,
    /// The exit report it holds, delivered when flushed; none, it delivers
    /// nothing.
    exit: Option<runs::RecordRunExited>,
    answer: crate::HoldFlushed,
    asked: Mutex<Vec<String>>,
}

impl crate::StartHolds for Hold {
    fn flush<'a>(
        &'a self,
        session: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = crate::HoldFlushed> + Send + 'a>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(session.to_string());
            if let (TUI, Some(start)) = (session, &self.start) {
                runs_application::Facts::new(Arc::clone(&self.edge))
                    .record(
                        &self.who,
                        runs_application::RunnerFact::RunnerStarted(start.clone()),
                    )
                    .await
                    .unwrap();
            }
            if let (TUI, Some(exit)) = (session, &self.exit) {
                runs_application::Facts::new(Arc::clone(&self.edge))
                    .record(
                        &self.who,
                        runs_application::RunnerFact::RunExited(exit.clone()),
                    )
                    .await
                    .unwrap();
            }
            self.answer.clone()
        })
    }
}

impl Rig {
    fn hold(&self, exit: Option<runs::RecordRunExited>, answer: crate::HoldFlushed) -> Arc<Hold> {
        Arc::new(Hold {
            edge: Arc::clone(&self.edge),
            who: self.who(),
            start: None,
            exit,
            answer,
            asked: Mutex::new(Vec::new()),
        })
    }
}

fn exited_with(code: i32) -> Option<runs::RecordRunExited> {
    Some(runs::RecordRunExited {
        detail: String::new(),
        code,
        signal: 0,
        diagnosis: Default::default(),
    })
}

/// The exit code each of the run's ends carries.
async fn exit_codes(rig: &Rig) -> Vec<Option<i32>> {
    rig.run_ends()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::RunEnded(ended) => Some(ended.exit_code),
            _ => None,
        })
        .collect()
}

/// OD-59 (2), owner 2026-11-16 ("ALLOW the check"): a TUI frontend that
/// exited while no daemon served left its exit report in its session's hold,
/// and its frontend's lease still its own. The next daemon's start delivers that session's hold
/// BEFORE it judges the run, so the run ends as the report says (its
/// exit code, `runner-exit`, through the adoption's end path: the incarnation
/// ended and the checkout let go), never `runner-lost`.
#[tokio::test]
async fn the_start_delivers_a_held_exit_report_before_it_judges_the_run() {
    let rig = Rig::new();
    rig.prepared(true).await;
    let hold = rig.hold(
        exited_with(3),
        crate::HoldFlushed {
            delivered: 1,
            ..crate::HoldFlushed::default()
        },
    );
    let mut daemon = rig
        .daemon()
        .flushing_at_start(Arc::clone(&hold) as Arc<dyn crate::StartHolds>);
    let swept = daemon.start_up().await.unwrap();
    assert!(swept.is_empty(), "its exit was held, not lost: {swept:?}");
    assert_eq!(*hold.asked.lock().unwrap(), [TUI.to_string()]);
    assert!(daemon.end_the_adopted().await);
    assert_eq!(causes(&rig.run_ends().await), [runs::EndCause::RunnerExit]);
    assert_eq!(
        exit_codes(&rig).await,
        [Some(3)],
        "the frontend's own exit code"
    );
    assert_eq!(
        rig.incarnations_ended().await,
        [(1, "runner-exit".to_string())]
    );
    assert_eq!(rig.removed(), [format!("/work {CHECKOUT}")]);
    let said = rig.said.lock().unwrap().join("\n");
    assert!(said.contains("its hold delivered at the start"), "{said}");
    assert!(!said.contains("runner-lost"), "{said}");
}

/// A hold the start cannot deliver whole (a record of a newer ctxloom, one
/// that does not read, one set aside) leaves a run owed a runner that no spawn was
/// intended for to the start's judgement: `launch-orphaned`, and the log says why
/// the hold did not save it.
#[tokio::test]
async fn a_hold_the_start_cannot_deliver_leaves_the_run_lost_and_says_so() {
    let rig = Rig::new();
    rig.prepared_by(KILLED, false).await;
    let hold = rig.hold(
        None,
        crate::HoldFlushed {
            delivered: 0,
            set_aside: 1,
            left: Some("held by a newer ctxloom (v9.0.0)".to_string()),
        },
    );
    let mut daemon = rig
        .daemon()
        .flushing_at_start(Arc::clone(&hold) as Arc<dyn crate::StartHolds>);
    let swept = daemon.start_up().await.unwrap();
    assert_eq!(swept.len(), 1, "{swept:?}");
    assert_eq!(
        causes(&rig.run_ends().await),
        [runs::EndCause::LaunchOrphaned]
    );
    assert_eq!(*hold.asked.lock().unwrap(), [TUI.to_string()]);
    let said = rig.said.lock().unwrap().join("\n");
    assert!(
        said.contains(&format!(
            "{TUI}: its hold delivered at the start, before its run is judged: 0 delivered; \
             1 set aside; left held: held by a newer ctxloom (v9.0.0)"
        )),
        "{said}"
    );
    assert!(
        said.contains(&format!(
            "{TUI}: ended launch-orphaned without what its hold held: 1 set aside; left held: \
             held by a newer ctxloom (v9.0.0)"
        )),
        "{said}"
    );
}

/// The start reads no hold of a session whose run it does not judge, and a
/// hold that held nothing says nothing.
#[tokio::test]
async fn the_start_asks_only_the_judged_runs_holds_and_an_empty_one_says_nothing() {
    let rig = Rig::new();
    let hold = rig.hold(None, crate::HoldFlushed::default());
    let mut daemon = rig
        .daemon()
        .flushing_at_start(Arc::clone(&hold) as Arc<dyn crate::StartHolds>);
    daemon.start_up().await.unwrap();
    assert!(
        hold.asked.lock().unwrap().is_empty(),
        "no run, no hold read"
    );
    rig.prepared(true).await;
    let mut daemon = rig
        .daemon()
        .flushing_at_start(Arc::clone(&hold) as Arc<dyn crate::StartHolds>);
    daemon.start_up().await.unwrap();
    assert_eq!(*hold.asked.lock().unwrap(), [TUI.to_string()]);
    let said = rig.said.lock().unwrap().join("\n");
    assert!(!said.contains("its hold"), "{said}");
}

/// A rig whose checkouts are left (work in them) when `left` says why.
fn rig_leaving(left: Option<&str>) -> Rig {
    let mut rig = Rig::new();
    rig.checkouts = Arc::new(Checkouts(Mutex::default(), left.map(str::to_string)));
    rig
}

/// The run owed a runner whose frontend's start report AND exit report were
/// both held while no daemon served (found by OD-59 (2)): its lease its
/// frontend's still,
/// the next daemon's start flushes both, so the run is started and ended
/// before its sweep judges it, and it is adopted from the list of runs OWED
/// a runner. Its end path ends its incarnation and lets its checkout go,
/// in the session's own project directory (its mint's).
async fn both_reports_held(left: Option<&str>) -> (Rig, Daemon<TestEdge>) {
    let rig = rig_leaving(left);
    rig.prepared(false).await;
    let hold = Arc::new(Hold {
        edge: Arc::clone(&rig.edge),
        who: rig.who(),
        start: Some(runs::RecordRunnerStarted {
            runtime: "claude-code".to_string(),
            workspace: CHECKOUT.to_string(),
            pid: 4242,
        }),
        exit: exited_with(0),
        answer: crate::HoldFlushed {
            delivered: 2,
            ..crate::HoldFlushed::default()
        },
        asked: Mutex::new(Vec::new()),
    });
    let mut daemon = rig
        .daemon()
        .flushing_at_start(Arc::clone(&hold) as Arc<dyn crate::StartHolds>);
    let swept = daemon.start_up().await.unwrap();
    assert!(
        swept.is_empty(),
        "its reports were held, not lost: {swept:?}"
    );
    assert_eq!(daemon.adopted_runs().len(), 1, "adopted");
    assert!(daemon.end_the_adopted().await);
    assert_eq!(causes(&rig.run_ends().await), [runs::EndCause::RunnerExit]);
    assert_eq!(
        rig.incarnations_ended().await,
        [(1, "runner-exit".to_string())]
    );
    (rig, daemon)
}

/// An adopted run whose start and exit reports were both held is ended `runner-
/// exit` and its checkout released in the session's own project directory, with
/// the release logged.
#[tokio::test]
async fn an_adopted_owed_run_whose_reports_were_both_held_releases_its_checkout_in_its_project() {
    let (rig, daemon) = both_reports_held(None).await;
    assert_eq!(rig.removed(), [format!("/work {CHECKOUT}")]);
    assert!(daemon.adopted_runs().is_empty(), "its end path is done");
    let said = rig.said.lock().unwrap().join("\n");
    assert!(
        said.contains(&format!("{TUI}: its checkout {CHECKOUT} removed")),
        "{said}"
    );
}

/// A checkout still holding work is asked to go but never forced, and the log
/// says why it was left.
#[tokio::test]
async fn an_adopted_owed_run_whose_reports_were_both_held_leaves_a_checkout_holding_work_and_says_so(
) {
    let (rig, _) = both_reports_held(Some("1 uncommitted change")).await;
    assert_eq!(
        rig.removed(),
        [format!("/work {CHECKOUT}")],
        "asked, never forced"
    );
    let said = rig.said.lock().unwrap().join("\n");
    assert!(
        said.contains(&format!(
            "{TUI}: its checkout {CHECKOUT} left: 1 uncommitted change"
        )),
        "{said}"
    );
}

/// A swept run that worked at `workspace` for the project `project_dir`.
fn swept_at(workspace: &str, project_dir: &str) -> run_launcher::Swept {
    run_launcher::Swept {
        run: runs::run_root(TUI, 1),
        session: TUI.to_string(),
        incarnation: 1,
        started: true,
        project_dir: project_dir.to_string(),
        workspace: workspace.to_string(),
        released: run_launcher::Released::Nothing,
        container: isolation_ports::ContainerReleased::Nothing,
    }
}

/// OD-19: a lost run's checkout is let go only when it is a checkout of
/// ctxloom's own, in its checkouts' trees, for a project that is known: never
/// a checkouts directory itself, anything outside them, or a run with no
/// project.
#[test]
fn test_only_a_checkout_under_the_worktrees_for_a_known_project_is_released() {
    let rig = Rig::new();
    let releases = rig
        .daemon()
        .releases()
        .expect("a daemon that places releases");
    let root = "/home/u/.ctxloom/worktrees";
    for (workspace, project_dir, why) in [
        ("/work/elsewhere", "/work", "outside the worktrees"),
        (root, "/work", "the worktrees directory itself"),
        (CHECKOUT, "", "no project known"),
        ("", "/work", "never started"),
    ] {
        assert_eq!(
            releases.release(&swept_at(workspace, project_dir)),
            run_launcher::Released::Nothing,
            "{why}"
        );
    }
    assert!(rig.removed().is_empty(), "nothing was asked to be removed");
    assert_eq!(
        releases.release(&swept_at(CHECKOUT, "/work")),
        run_launcher::Released::Removed(CHECKOUT.to_string())
    );
    assert_eq!(rig.removed(), [format!("/work {CHECKOUT}")]);
    // A checkout in its project's entry (owner ruling 2026-12-09) is
    // ctxloom's too, and so is let go; the entry's checkouts directory
    // itself is not one.
    let entry = "/home/u/.ctxloom/projects/calm-otter/worktrees/tui/dev";
    assert_eq!(
        releases.release(&swept_at(entry, "/work")),
        run_launcher::Released::Removed(entry.to_string())
    );
    let entries = "/home/u/.ctxloom/projects/calm-otter/worktrees";
    assert_eq!(
        releases.release(&swept_at(entries, "/work")),
        run_launcher::Released::Nothing
    );
}

/// The start's flush of a judged run's hold says what it did not deliver, as
/// the log will say it if the run is later ended: only what is not whole, and
/// only the parts that are so (no "0 set aside").
#[tokio::test]
async fn test_a_graced_runs_hold_is_remembered_unflushed_only_when_not_whole_and_says_what_is_left()
{
    for (answer, remembered) in [
        (crate::HoldFlushed::default(), None),
        (
            crate::HoldFlushed {
                delivered: 2,
                ..crate::HoldFlushed::default()
            },
            None,
        ),
        (
            crate::HoldFlushed {
                set_aside: 2,
                ..crate::HoldFlushed::default()
            },
            Some("2 set aside"),
        ),
        (
            crate::HoldFlushed {
                left: Some("a newer ctxloom".to_string()),
                ..crate::HoldFlushed::default()
            },
            Some("left held: a newer ctxloom"),
        ),
        (
            crate::HoldFlushed {
                set_aside: 1,
                left: Some("a newer ctxloom".to_string()),
                ..crate::HoldFlushed::default()
            },
            Some("1 set aside; left held: a newer ctxloom"),
        ),
    ] {
        let rig = Rig::new();
        rig.prepared(true).await;
        let hold = rig.hold(None, answer.clone());
        let mut daemon = rig
            .daemon()
            .flushing_at_start(Arc::clone(&hold) as Arc<dyn crate::StartHolds>);
        daemon.start_up().await.unwrap();
        assert_eq!(*hold.asked.lock().unwrap(), [TUI.to_string()], "{answer:?}");
        assert_eq!(
            daemon.unflushed.get(TUI).map(String::as_str),
            remembered,
            "{answer:?}"
        );
    }
}
