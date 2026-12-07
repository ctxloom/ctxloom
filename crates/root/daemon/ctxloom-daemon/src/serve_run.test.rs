//! The serve loop and its watches driven in this process, with no daemon
//! process: a real store and launcher over a temporary home, the loop's
//! inputs (a drain, a cut lifeline, the idle limit) set by the test, and
//! each exit told by the log line it says. A loop that must end is awaited
//! under a bound, so a loop that no longer ends fails the test rather than
//! hanging it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_api::Hosting;
use heartbeat::Heartbeat;
use hook_listener::ServingStatus;

use super::{Lifeline, Say};
use crate::files::DaemonFiles;
use crate::{fixtures, heartbeat, InProcessCore, Pace};

/// Longest a loop that must end is awaited.
const ENDS_WITHIN: Duration = Duration::from_secs(8);

fn pace(idle: Duration) -> Pace {
    Pace {
        idle,
        poll: Duration::from_millis(5),
        hand_over: Duration::from_secs(1),
        supervised: false,
    }
}

fn lines() -> (Arc<Mutex<Vec<String>>>, Say) {
    let kept: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = Arc::clone(&kept);
    let say: Say = Arc::new(Mutex::new(Box::new(move |line: &str| {
        sink.lock().unwrap().push(line.to_string());
    })));
    (kept, say)
}

fn said(kept: &Arc<Mutex<Vec<String>>>, line: &str) -> bool {
    kept.lock().unwrap().iter().any(|said| said == line)
}

/// What `run` is given: a launcher over a real store in a temporary home,
/// its single-instance lock held and its own advertisement published.
struct Loop {
    _root: file_system::Rooted,
    core: InProcessCore<angzarr_embedded::angzarr_store_sqlite::SqliteStore>,
    launcher: daemon_application::Daemon<super::CoreEdge>,
    home: std::path::PathBuf,
    files: DaemonFiles,
    own: run_ports::Discovery,
    held: crate::files::Instance,
    shared: Arc<super::Shared>,
    terminals: Arc<daemon_application::Terminals>,
    say: Say,
    /// Every status the loop told its readiness, in order.
    readiness: Arc<Mutex<Vec<ServingStatus>>>,
}

impl Loop {
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn new(pace: Pace, say: Say) -> Loop {
        let root = fixtures::root();
        let fs = fixtures::fs();
        let home = root.root().join("home").join(".ctxloom");
        let temp = root.root().join("tmp");
        fixtures::mkdirs(&temp);
        let store = ctxloom_store_sqlite::Stores::new(Arc::clone(&fs), home.clone())
            .open()
            .await
            .expect("the store opens");
        let mut kept = crate::Projectors::default();
        let core = InProcessCore::start_with(store, |store| {
            kept = crate::Projectors::filled(store);
            kept.clone()
        })
        .await;
        let sealing: Arc<dyn run_ports::Sealing> = Arc::new(run_ports::TestSealing);
        let shared = super::shared_over(&kept, (&fs, &home), pace);
        let terminals = super::terminals_over(&core, &home, &temp, &sealing);
        let env = Arc::new(process_env::EnvSnapshot::of(Vec::<(&str, &str)>::new()));
        let launcher = super::launcher(
            &fs,
            (&home, &temp),
            &core.edge(),
            &kept,
            (Vec::new(), None, &env),
            (
                super::told(&home, std::env::consts::OS.to_string(), None),
                &sealing,
                shared.wake(),
            ),
            Arc::clone(&say),
        );
        let files = DaemonFiles::new(Arc::clone(&fs), &home);
        let held = files.hold_instance(Duration::ZERO).expect("the lock");
        let own = run_ports::Discovery {
            stamp: "v0.0.0-test".to_string(),
            pid: 7,
            endpoint: "https://127.0.0.1:4242".to_string(),
            cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
            bearer: run_ports::Token::from_bytes([7; 32]),
            home: home.display().to_string(),
        };
        files.publish(&own).expect("its advertisement");
        Loop {
            _root: root,
            core,
            launcher,
            home,
            files,
            own,
            held,
            shared,
            terminals,
            say,
            readiness: Arc::default(),
        }
    }

    /// The loop, run to its end under a bound; the store closed after.
    async fn run(self, pace: Pace, lifeline: &Lifeline) -> Result<(), String> {
        self.run_timed(pace, lifeline).await.0
    }

    /// The same, with the hand-over period the launcher ended on.
    async fn run_timed(
        mut self,
        pace: Pace,
        lifeline: &Lifeline,
    ) -> (Result<(), String>, Duration) {
        let told = Arc::clone(&self.readiness);
        let readiness = super::Readiness::reporting(move |status| {
            told.lock().unwrap().push(status);
            Box::pin(async {})
        });
        let ended = tokio::time::timeout(
            ENDS_WITHIN,
            super::run(
                &mut self.launcher,
                &self.core,
                (&self.files, &self.own, &self.held),
                (pace, &self.shared, &self.terminals, lifeline),
                (&self.say, &readiness),
            ),
        )
        .await;
        let period = self.launcher.hand_over_period();
        drop(self.launcher);
        drop(self.shared);
        drop(self.terminals);
        self.core.close().await.expect("the store closes");
        (ended.expect("the loop ended within its bound"), period)
    }
}

fn no_lifeline() -> Lifeline {
    Lifeline {
        fs: fixtures::fs(),
        path: None,
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime")
}

// A daemon with nothing to do for its idle time, no run live, exits saying
// it is idle.
#[test]
fn a_daemon_with_nothing_hosted_exits_once_its_idle_time_has_passed() {
    runtime().block_on(async {
        let (kept, say) = lines();
        let pace = pace(Duration::ZERO);
        let world = Loop::new(pace, say).await;
        world.run(pace, &no_lifeline()).await.expect("exited");
        assert!(said(&kept, "idle: exiting"), "{:?}", kept.lock().unwrap());
    });
}

// A daemon asked to drain that hosts nothing and has no live frontend begins
// the hand-over once and exits at once, however long its idle time is.
#[test]
fn a_drained_daemon_hosting_nothing_hands_over_and_exits_without_waiting_to_idle() {
    runtime().block_on(async {
        let (kept, say) = lines();
        let pace = pace(Duration::from_secs(3600));
        let world = Loop::new(pace, say).await;
        world.shared.drain(None);
        let before = world.launcher.hand_over_period();
        assert_ne!(before, pace.hand_over, "the drain's period is news to it");
        let (ended, period) = world.run_timed(pace, &no_lifeline()).await;
        ended.expect("exited");
        assert_eq!(
            period, pace.hand_over,
            "the launcher waits the drain's period"
        );
        let said_lines = kept.lock().unwrap().clone();
        assert_eq!(
            said_lines
                .iter()
                .filter(|line| *line == "asked to drain: handing what it hosts over")
                .count(),
            1,
            "{said_lines:?}"
        );
        assert!(
            said_lines
                .iter()
                .any(|line| line == "draining: no live frontend and nothing hosted: exiting"),
            "{said_lines:?}"
        );
        assert!(
            !said_lines.iter().any(|line| line == "idle: exiting"),
            "{said_lines:?}"
        );
    });
}

// A daemon that takes a plain stop or a drain stops being ready at once: its
// readiness is told NOT_SERVING when the loop takes either (owner, 2026-12-04),
// so a client waits for the next daemon instead of calling this one; frontends
// keep the connections they have. A loop that ends by idling takes neither, so
// it tells nothing here (the exit does, in `serve`).
#[test]
fn a_daemon_that_takes_a_plain_stop_or_a_drain_tells_its_readiness_not_serving_and_idle_does_not() {
    runtime().block_on(async {
        let (_kept, say) = lines();
        let pace = pace(Duration::from_secs(3600));
        let world = Loop::new(pace, say).await;
        let told = Arc::clone(&world.readiness);
        world.shared.stop(false);
        world.run(pace, &no_lifeline()).await.expect("exited");
        assert_eq!(*told.lock().unwrap(), [ServingStatus::NotServing]);

        let (_kept, say) = lines();
        let world = Loop::new(pace, say).await;
        let told = Arc::clone(&world.readiness);
        world.shared.drain(None);
        world.run(pace, &no_lifeline()).await.expect("exited");
        assert_eq!(*told.lock().unwrap(), [ServingStatus::NotServing]);

        let (_kept, say) = lines();
        let pace = super::Pace {
            idle: Duration::ZERO,
            ..pace
        };
        let world = Loop::new(pace, say).await;
        let told = Arc::clone(&world.readiness);
        world.run(pace, &no_lifeline()).await.expect("exited");
        assert_eq!(*told.lock().unwrap(), []);
    });
}

// A drain asked with the default period and asked again for none (`ctxloom
// daemon stop now`) hands over with none, and the log says the change; a
// longer ask after it changes nothing (unsafe-pelvis). Both ends are the
// deadline of the request: `now`, the period from the drain's start is the moment between the two asks.
#[test]
fn a_second_drain_asking_none_shortens_the_hand_over_and_the_log_says_so() {
    runtime().block_on(async {
        let (kept, say) = lines();
        let pace = pace(Duration::from_secs(3600));
        let world = Loop::new(pace, say).await;
        world.shared.drain(None);
        world.shared.drain(Some(Duration::ZERO));
        world.shared.drain(Some(Duration::from_secs(900)));
        let (ended, period) = world.run_timed(pace, &no_lifeline()).await;
        ended.expect("exited");
        // The period is counted from the first request, and the deadline is
        // the second's moment: the little between the two, never the 5m.
        assert!(
            period < Duration::from_secs(1),
            "the launcher waits no longer: {period:?}"
        );
        let said_lines = kept.lock().unwrap().clone();
        assert!(
            said_lines.iter().any(|line| line == "the drain ends in 0s"),
            "{said_lines:?}"
        );
    });
}

/// A one-shot host whose runs are threads that live until the test says
/// (`release`), standing in for a hosted run the loop cannot end by itself.
struct ParkedRuns {
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl daemon_application::OneShotHost for ParkedRuns {
    fn host(
        &self,
        _: daemon_application::HostRequest,
        _: daemon_application::Told,
    ) -> Option<std::thread::JoinHandle<()>> {
        let release = self.release.lock().unwrap().take()?;
        Some(std::thread::spawn(move || {
            let _ = release.recv();
        }))
    }
}

// A plain stop is accepted while the daemon hosts nothing, but a run can be
// hosted between that check and the loop taking the stop. The loop must then
// end what it hosts and exit, not outlive an answered stop for as long as the
// run lives: here the run is hosted, then the plain stop (`--even-if-live`
// not asked) is taken, and the run ends only when the loop says it is ending
// what it hosts.
#[test]
fn a_run_hosted_when_a_plain_stop_is_taken_is_ended_and_the_daemon_exits_in_time() {
    runtime().block_on(async {
        let (kept, _) = lines();
        let (ended, run_ended) = std::sync::mpsc::channel();
        let sink = Arc::clone(&kept);
        let say: Say = Arc::new(Mutex::new(Box::new(move |line: &str| {
            sink.lock().unwrap().push(line.to_string());
            if line == "asked to stop even if live: ending what it hosts" {
                let _ = ended.send(());
            }
        })));
        let pace = pace(Duration::from_secs(3600));
        let mut world = Loop::new(pace, say).await;
        let one_shots = Arc::new(daemon_application::OneShots::new(Box::new(ParkedRuns {
            release: Mutex::new(Some(run_ended)),
        })));
        world.launcher = world.launcher.hosting_one_shots(Arc::clone(&one_shots));
        one_shots.start(
            agent_feed_port::Recorded::applied(agent_feed_port::Gate::OneShotHanded, true).unwrap(),
            daemon_application::HostRequest::default(),
        );
        assert_eq!(world.launcher.hosting(), 1, "a run is hosted");
        world.shared.stop(false);
        world.run(pace, &no_lifeline()).await.expect("exited");
        assert!(
            said(&kept, "asked to stop even if live: ending what it hosts"),
            "{:?}",
            kept.lock().unwrap()
        );
    });
}

// A daemon whose test is gone (its lifeline file missing) ends what it hosts
// and exits at once, whatever its idle time.
#[test]
fn a_daemon_whose_lifeline_is_cut_ends_what_it_hosts_and_exits() {
    runtime().block_on(async {
        let (kept, say) = lines();
        let pace = pace(Duration::from_secs(3600));
        let world = Loop::new(pace, say).await;
        let gone = Lifeline {
            fs: fixtures::fs(),
            path: Some(world._root.root().join("lifelines").join("gone.lock")),
        };
        world.run(pace, &gone).await.expect("exited");
        assert!(
            said(&kept, "its test is gone: ending what it hosts"),
            "{:?}",
            kept.lock().unwrap()
        );
    });
}

// A daemon whose test is alive (its lifeline lock held) is not stopped by it:
// it goes on to its idle exit.
#[test]
fn a_daemon_whose_lifeline_is_held_is_not_ended_by_it() {
    runtime().block_on(async {
        let (kept, say) = lines();
        let pace = pace(Duration::ZERO);
        let world = Loop::new(pace, say).await;
        let path = world._root.root().join("lifelines").join("alive.lock");
        let _alive = file_lock::lock_within(&*fixtures::fs(), &path, Duration::ZERO).unwrap();
        let alive = Lifeline {
            fs: fixtures::fs(),
            path: Some(path),
        };
        world.run(pace, &alive).await.expect("exited");
        let said_lines = kept.lock().unwrap().clone();
        assert!(
            said_lines.iter().any(|line| line == "idle: exiting"),
            "{said_lines:?}"
        );
        assert!(
            !said_lines
                .iter()
                .any(|line| line.starts_with("its test is gone")),
            "{said_lines:?}"
        );
    });
}

// The start-up's catch-up fails with the why its test-support switch
// (`start_up_fails`) holds while the switch is there, and runs without it.
#[test]
fn a_start_up_the_switch_fails_answers_its_why_and_succeeds_without_it() {
    runtime().block_on(async {
        let (_kept, say) = lines();
        let pace = pace(Duration::ZERO);
        let mut world = Loop::new(pace, say).await;
        let switch = world.home.join("daemon").join("test-start-up-fails");
        fixtures::fs()
            .write_atomic(
                &switch,
                b"the switch says no\n",
                file_system::Perms::Exact(os::Mode::from_bits(0o600)),
            )
            .unwrap();
        let failed = super::started_up(&mut world.launcher, &world.core, &world.files)
            .await
            .expect_err("a start-up the switch fails");
        assert_eq!(failed, "the switch says no");
        fixtures::fs().remove_file(&switch).unwrap();
        super::started_up(&mut world.launcher, &world.core, &world.files)
            .await
            .expect("without the switch it starts up");
        drop(world.launcher);
        drop(world.shared);
        drop(world.terminals);
        world.core.close().await.expect("closes");
    });
}

// What stops the health watch is gone, with what it held, before the call
// returns: the listener's shutdown is not overtaken by a late look.
#[tokio::test]
async fn a_health_watch_is_stopped_and_has_dropped_what_it_held() {
    let held = Arc::new(());
    let (started, running) = tokio::sync::oneshot::channel();
    let watch = {
        let held = Arc::clone(&held);
        tokio::spawn(async move {
            let _held = held;
            let _ = started.send(());
            std::future::pending::<()>().await;
        })
    };
    running.await.expect("the watch is running");
    super::stop_watching_health(watch).await;
    assert_eq!(Arc::strong_count(&held), 1, "the watch is still alive");
}

// The daemon's health watch tells the health service SERVING while the loop's
// beat is young, as the heartbeat's own bound says.
#[tokio::test]
async fn the_health_watch_says_serving_while_the_loop_beats() {
    let said: Arc<Mutex<Vec<ServingStatus>>> = Arc::default();
    let beat = Arc::new(Heartbeat::new());
    let sink = Arc::clone(&said);
    let watch = tokio::spawn(super::health_watch(
        Arc::clone(&beat),
        heartbeat::stale_after(pace(Duration::ZERO).poll),
        move |status| {
            let sink = Arc::clone(&sink);
            async move { sink.lock().unwrap().push(status) }
        },
    ));
    while said.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }
    heartbeat::stopped(watch).await;
    assert_eq!(*said.lock().unwrap(), [ServingStatus::Serving]);
}

// The beat that `watching_health` makes comes BEFORE the watch's first look:
// the heartbeat was made with `Shared`, a start-up ago, and is older than the
// bound by now. FORCED, not waited for: the heartbeat is made already an hour
// old (no sleep), the watch's reports are taken from a channel (its first
// one, whenever the task runs), and the first look must find a beat of now.
// With no beat, the first report is NOT_SERVING. (A beat moved AFTER the spawn
// is not told apart here: a task spawned on this test's single-thread runtime
// does not run until the caller yields, so the order of two sync calls is not
// observable on it.)
#[tokio::test]
async fn the_health_watch_is_beaten_before_its_first_look() {
    let beat = Arc::new(Heartbeat::aged(Duration::from_secs(3600)));
    let bound = heartbeat::stale_after(pace(Duration::ZERO).poll);
    assert_eq!(
        heartbeat::status(beat.age(), bound),
        ServingStatus::NotServing,
        "the beat is stale before the watch starts"
    );
    let (said, mut reports) = tokio::sync::mpsc::unbounded_channel();
    let watch = super::beaten_then_watched(&beat, bound, move |status| {
        let said = said.clone();
        async move {
            let _ = said.send(status);
        }
    });
    let first = reports.recv().await.expect("the watch reports");
    heartbeat::stopped(watch).await;
    assert_eq!(
        first,
        ServingStatus::Serving,
        "its first look found a stale beat"
    );
}
