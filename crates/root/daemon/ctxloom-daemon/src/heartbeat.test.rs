use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hook_listener::ServingStatus;
use thread_cpu::ThreadCpu;

use super::{
    judge, spawn, stale_after, Heartbeat, Liveness, Looks, Timing, ROUND_ALLOWANCE, SPIN_CEILING,
    STALE_POLLS,
};

const BOUND: Duration = Duration::from_secs(5);
const CEILING: Duration = Duration::from_secs(60);

/// The stale bound follows the round period (a few polls plus an allowance for a slow round), so a
/// slowly polled daemon is not called stale between polls.
#[test]
fn the_stale_bound_is_a_few_polls_and_an_allowance_for_a_slow_round() {
    let poll = Duration::from_secs(2);
    assert_eq!(
        stale_after(poll),
        poll * STALE_POLLS + ROUND_ALLOWANCE,
        "polls and the allowance"
    );
    assert!(stale_after(Duration::from_secs(10)) > stale_after(poll));
}

/// The spin ceiling is 15 minutes and far past the stale bound of any realistic poll, so a livelock
/// is still caught and a long round is not.
#[test]
fn the_spin_ceiling_is_far_beyond_a_slow_round() {
    assert_eq!(SPIN_CEILING, Duration::from_secs(900));
    assert!(SPIN_CEILING > stale_after(Duration::from_secs(10)) * 10);
}

/// A beat exactly at the stale bound still counts as beating, and one past it does not, whether or
/// not the CPU advanced.
#[test]
fn a_beat_at_the_bound_is_beating_and_one_past_it_is_not() {
    for advanced in [false, true] {
        assert_eq!(
            judge(Duration::ZERO, advanced, None, BOUND, CEILING),
            Liveness::Beating
        );
        assert_eq!(
            judge(BOUND, advanced, None, BOUND, CEILING),
            Liveness::Beating
        );
    }
    let late = BOUND + Duration::from_millis(1);
    assert_ne!(judge(late, true, None, BOUND, CEILING), Liveness::Beating);
    assert_ne!(judge(late, false, None, BOUND, CEILING), Liveness::Beating);
}

/// A stale loop whose CPU advances is busy and one whose CPU does not is stuck, however long it was
/// busy before.
#[test]
fn a_stale_loop_that_uses_cpu_is_busy_and_one_that_uses_none_is_stuck() {
    let late = BOUND * 2;
    assert_eq!(judge(late, true, None, BOUND, CEILING), Liveness::Busy);
    assert_eq!(
        judge(late, true, Some(Duration::from_secs(1)), BOUND, CEILING),
        Liveness::Busy
    );
    assert_eq!(judge(late, false, None, BOUND, CEILING), Liveness::Stuck);
    // Without CPU, how long it has been busy before is no excuse.
    assert_eq!(
        judge(late, false, Some(CEILING * 2), BOUND, CEILING),
        Liveness::Stuck
    );
}

/// A loop busy for longer than the ceiling is spinning, at exactly the ceiling it is still busy,
/// and a loop that beats is never spinning.
#[test]
fn a_loop_busy_for_longer_than_the_ceiling_is_spinning_and_at_it_is_busy() {
    let late = BOUND * 2;
    assert_eq!(
        judge(late, true, Some(CEILING), BOUND, CEILING),
        Liveness::Busy
    );
    assert_eq!(
        judge(
            late,
            true,
            Some(CEILING + Duration::from_millis(1)),
            BOUND,
            CEILING
        ),
        Liveness::Spinning
    );
    // A beating loop is never spinning, whatever it was before.
    assert_eq!(
        judge(Duration::ZERO, true, Some(CEILING * 2), BOUND, CEILING),
        Liveness::Beating
    );
}

/// Beating and busy loops report SERVING; stuck and spinning ones report NOT_SERVING.
#[test]
fn only_a_loop_that_makes_progress_is_serving() {
    assert_eq!(Liveness::Beating.status(), ServingStatus::Serving);
    assert_eq!(Liveness::Busy.status(), ServingStatus::Serving);
    assert_eq!(Liveness::Stuck.status(), ServingStatus::NotServing);
    assert_eq!(Liveness::Spinning.status(), ServingStatus::NotServing);
}

/// A heartbeat's age grows until it beats again.
#[test]
fn a_heartbeat_ages_until_it_beats_again() {
    let beat = Heartbeat::new();
    std::thread::sleep(Duration::from_millis(30));
    assert!(beat.age() >= Duration::from_millis(30));
    beat.beat();
    assert!(beat.age() < Duration::from_millis(30));
}

/// A CPU clock a test sets.
#[derive(Clone, Default)]
struct FakeCpu {
    nanos: Arc<AtomicU64>,
    /// Fails every read.
    broken: Arc<std::sync::atomic::AtomicBool>,
    /// Every read advances it.
    runs: Arc<std::sync::atomic::AtomicBool>,
}

impl ThreadCpu for FakeCpu {
    fn cpu_time(&self) -> std::io::Result<Duration> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("no clock"));
        }
        if self.runs.load(Ordering::SeqCst) {
            self.nanos.fetch_add(1_000_000, Ordering::SeqCst);
        }
        Ok(Duration::from_nanos(self.nanos.load(Ordering::SeqCst)))
    }
}

fn timing() -> Timing {
    Timing {
        bound: Duration::from_secs(5),
        every: Duration::from_millis(500),
        idle_grace: Duration::from_secs(2),
        ceiling: Duration::from_secs(60),
    }
}

fn nothing(_: &str) {}

/// Over time a stale loop whose CPU advances is busy; once its CPU stands still for longer than the
/// idle grace it is stuck, and it is busy again when it runs again.
#[test]
fn a_stale_loop_is_busy_while_its_cpu_advances_then_stuck_when_it_stops() {
    let beat = Heartbeat::aged(Duration::from_secs(3600));
    let cpu = FakeCpu::default();
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(cpu.clone())), t0);
    let at = |s: u64| t0 + Duration::from_secs(s);
    cpu.runs.store(true, Ordering::SeqCst);
    assert_eq!(
        looks.look(&beat, timing(), at(1), &mut nothing),
        Liveness::Busy
    );
    assert_eq!(
        looks.look(&beat, timing(), at(2), &mut nothing),
        Liveness::Busy
    );
    // It stops using CPU: still busy within the grace, stuck past it.
    cpu.runs.store(false, Ordering::SeqCst);
    assert_eq!(
        looks.look(&beat, timing(), at(3), &mut nothing),
        Liveness::Busy
    );
    assert_eq!(
        looks.look(&beat, timing(), at(5), &mut nothing),
        Liveness::Stuck
    );
    // And it is busy again when it runs again.
    cpu.runs.store(true, Ordering::SeqCst);
    assert_eq!(
        looks.look(&beat, timing(), at(6), &mut nothing),
        Liveness::Busy
    );
}

/// A loop busy from the first look is spinning once it passes the ceiling and stays spinning.
#[test]
fn a_loop_busy_past_the_ceiling_is_spinning() {
    let beat = Heartbeat::aged(Duration::from_secs(3600));
    let cpu = FakeCpu::default();
    cpu.runs.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(cpu)), t0);
    let mut seen = Vec::new();
    for s in [1, 30, 60, 61, 62, 200] {
        seen.push(looks.look(&beat, timing(), t0 + Duration::from_secs(s), &mut nothing));
    }
    // Busy from the first look (1 s): past the ceiling (60 s) at 62 s.
    assert_eq!(
        seen,
        [
            Liveness::Busy,
            Liveness::Busy,
            Liveness::Busy,
            Liveness::Busy,
            Liveness::Spinning,
            Liveness::Spinning
        ]
    );
}

/// A fresh beat ends a busy spell, so the spinning clock starts afresh the next time the loop goes
/// stale.
#[test]
fn a_fresh_beat_ends_a_busy_spell() {
    let cpu = FakeCpu::default();
    cpu.runs.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(cpu)), t0);
    let stale = Heartbeat::aged(Duration::from_secs(3600));
    let at = |s: u64| t0 + Duration::from_secs(s);
    assert_eq!(
        looks.look(&stale, timing(), at(1), &mut nothing),
        Liveness::Busy
    );
    let fresh = Heartbeat::new();
    assert_eq!(
        looks.look(&fresh, timing(), at(50), &mut nothing),
        Liveness::Beating
    );
    // Stale again: the spell starts afresh, so 61 s on is busy, not spinning.
    assert_eq!(
        looks.look(&stale, timing(), at(51), &mut nothing),
        Liveness::Busy
    );
    assert_eq!(
        looks.look(&stale, timing(), at(111), &mut nothing),
        Liveness::Busy
    );
}

/// A CPU clock that cannot be read is said once in the log and the beat alone decides the liveness.
#[test]
fn an_unreadable_clock_is_said_once_and_the_beat_decides() {
    let cpu = FakeCpu::default();
    cpu.broken.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(cpu)), t0);
    let said: Mutex<Vec<String>> = Mutex::default();
    let mut note = |line: &str| said.lock().unwrap().push(line.to_string());
    let stale = Heartbeat::aged(Duration::from_secs(3600));
    for s in 1..4 {
        assert_eq!(
            looks.look(&stale, timing(), t0 + Duration::from_secs(s), &mut note),
            Liveness::Stuck
        );
    }
    assert_eq!(
        looks.look(
            &Heartbeat::new(),
            timing(),
            t0 + Duration::from_secs(5),
            &mut note
        ),
        Liveness::Beating
    );
    let said = said.lock().unwrap();
    assert_eq!(said.len(), 1, "said once: {said:?}");
    assert!(said[0].contains("beat alone"), "said plainly: {said:?}");
}

/// With no CPU clock at all a stale loop is judged stuck by the beat alone.
#[test]
fn no_clock_at_all_is_judged_by_the_beat_alone() {
    let t0 = Instant::now();
    let mut looks = Looks::new(None, t0);
    let stale = Heartbeat::aged(Duration::from_secs(3600));
    assert_eq!(
        looks.look(&stale, timing(), t0, &mut nothing),
        Liveness::Stuck
    );
}

fn fast() -> Timing {
    Timing {
        bound: Duration::from_millis(100),
        every: Duration::from_millis(10),
        idle_grace: Duration::from_millis(150),
        ceiling: Duration::from_secs(60),
    }
}

/// The statuses a health thread publishes, in order.
fn publishing() -> (
    impl FnMut(ServingStatus) + Send + 'static,
    mpsc::Receiver<ServingStatus>,
) {
    let (tx, rx) = mpsc::channel();
    (move |status| tx.send(status).unwrap(), rx)
}

fn next(rx: &mpsc::Receiver<ServingStatus>) -> ServingStatus {
    rx.recv_timeout(Duration::from_secs(10)).expect("a status")
}

/// The first look is of a beat `spawn` made, not the stale one the heartbeat was created with, so
/// the first status is SERVING.
#[test]
fn the_first_status_is_serving_though_the_beat_was_made_an_hour_ago() {
    let beat = Arc::new(Heartbeat::aged(Duration::from_secs(3600)));
    let (publish, rx) = publishing();
    let thread = spawn(beat, None, fast(), publish, nothing).expect("spawns");
    assert_eq!(next(&rx), ServingStatus::Serving);
    thread.stop();
}

/// A loop that stops beating and uses no CPU (a deadlock) goes NOT_SERVING, and goes back to
/// SERVING when it beats again.
#[test]
fn a_loop_that_stops_beating_and_uses_no_cpu_goes_not_serving_and_back() {
    let beat = Arc::new(Heartbeat::new());
    let (publish, rx) = publishing();
    let thread = spawn(
        Arc::clone(&beat),
        Some(Box::new(FakeCpu::default())),
        fast(),
        publish,
        nothing,
    )
    .expect("spawns");
    assert_eq!(next(&rx), ServingStatus::Serving);
    assert_eq!(next(&rx), ServingStatus::NotServing);
    beat.beat();
    assert_eq!(next(&rx), ServingStatus::Serving);
    thread.stop();
}

/// A daemon under extreme load whose loop does not beat but whose thread keeps using CPU stays
/// SERVING and publishes no change.
#[test]
fn a_loop_that_does_not_beat_but_uses_cpu_stays_serving() {
    let beat = Arc::new(Heartbeat::new());
    let cpu = FakeCpu::default();
    cpu.runs.store(true, Ordering::SeqCst);
    let (publish, rx) = publishing();
    let thread = spawn(
        Arc::clone(&beat),
        Some(Box::new(cpu)),
        fast(),
        publish,
        nothing,
    )
    .expect("spawns");
    assert_eq!(next(&rx), ServingStatus::Serving);
    // Well past the bound, and the grace, with no beat.
    std::thread::sleep(Duration::from_millis(700));
    assert!(beat.age() > Duration::from_millis(500));
    thread.stop();
    assert!(rx.try_iter().next().is_none(), "no change of status");
}

/// A thread that is the loop: it makes its own CPU clock, hands it over,
/// then runs `body`. Ends when `end` is sent to.
fn loop_thread(
    body: fn(&mpsc::Receiver<()>),
) -> (
    Box<dyn ThreadCpu>,
    mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    let (cpu_tx, cpu_rx) = mpsc::channel();
    let (end, ended) = mpsc::channel();
    let join = std::thread::spawn(move || {
        cpu_tx
            .send(thread_cpu::this_thread_cpu().expect("a clock"))
            .unwrap();
        body(&ended);
    });
    (cpu_rx.recv().unwrap(), end, join)
}

fn spins_until_told(ended: &mpsc::Receiver<()>) {
    while ended.try_recv().is_err() {
        std::hint::black_box(0u64.wrapping_add(1));
    }
}

fn blocks_until_told(ended: &mpsc::Receiver<()>) {
    let _ = ended.recv();
}

/// With a real thread CPU clock, a loop thread burning CPU past the bound stays SERVING and never
/// goes NOT_SERVING.
#[test]
fn a_cpu_bound_loop_thread_stays_serving_past_the_bound() {
    let (cpu, end, join) = loop_thread(spins_until_told);
    let beat = Arc::new(Heartbeat::new());
    let (publish, rx) = publishing();
    let thread = spawn(Arc::clone(&beat), Some(cpu), fast(), publish, nothing).expect("spawns");
    assert_eq!(next(&rx), ServingStatus::Serving);
    std::thread::sleep(Duration::from_millis(800));
    assert!(beat.age() > Duration::from_millis(500), "it has not beaten");
    thread.stop();
    assert!(rx.try_iter().next().is_none(), "it never went NOT_SERVING");
    end.send(()).unwrap();
    join.join().unwrap();
}

/// With a real thread CPU clock, a blocked loop thread (a deadlock) goes NOT_SERVING.
#[test]
fn a_blocked_loop_thread_goes_not_serving() {
    let (cpu, end, join) = loop_thread(blocks_until_told);
    let beat = Arc::new(Heartbeat::new());
    let (publish, rx) = publishing();
    let thread = spawn(beat, Some(cpu), fast(), publish, nothing).expect("spawns");
    assert_eq!(next(&rx), ServingStatus::Serving);
    assert_eq!(next(&rx), ServingStatus::NotServing);
    thread.stop();
    end.send(()).unwrap();
    join.join().unwrap();
}

/// A stopped health thread has dropped everything it held (heartbeat and publisher captures), so
/// the store can close once all that can reach it is let go (CLAUDE.md, "Storage is angzarr-store-
/// sqlite").
#[test]
fn a_stopped_health_thread_has_let_go_of_everything_it_held() {
    let beat = Arc::new(Heartbeat::new());
    let held = Arc::new(());
    let publish = {
        let held = Arc::clone(&held);
        move |_| {
            let _kept = &held;
        }
    };
    let thread = spawn(Arc::clone(&beat), None, fast(), publish, nothing).expect("spawns");
    std::thread::sleep(Duration::from_millis(30));
    let began = Instant::now();
    thread.stop();
    assert!(began.elapsed() < Duration::from_secs(2), "stopped promptly");
    assert_eq!(Arc::strong_count(&beat), 1, "the heartbeat is let go");
    assert_eq!(
        Arc::strong_count(&held),
        1,
        "the publisher's captures are let go"
    );
}

/// A health thread dropped without `stop` is joined all the same, so what it held is gone when the
/// drop returns.
#[test]
fn a_dropped_health_thread_has_let_go_of_everything_it_held() {
    let beat = Arc::new(Heartbeat::new());
    let held = Arc::new(());
    let publish = {
        let held = Arc::clone(&held);
        move |_| {
            let _kept = &held;
        }
    };
    let thread = spawn(Arc::clone(&beat), None, fast(), publish, nothing).expect("spawns");
    std::thread::sleep(Duration::from_millis(30));
    drop(thread);
    assert_eq!(Arc::strong_count(&beat), 1, "the heartbeat is let go");
    assert_eq!(Arc::strong_count(&held), 1, "the captures are let go");
}

/// The health thread is named `ctxloom-health`.
#[test]
fn the_health_thread_is_named() {
    let beat = Arc::new(Heartbeat::new());
    let (tx, rx) = mpsc::channel();
    let thread = spawn(
        beat,
        None,
        fast(),
        move |_| {
            let _ = tx.send(std::thread::current().name().map(str::to_string));
        },
        nothing,
    )
    .expect("spawns");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap().as_deref(),
        Some("ctxloom-health")
    );
    thread.stop();
}

/// A look reports the CPU the loop thread used since the look before (none on the first), which
/// tells a long round from a park in the log.
#[test]
fn a_look_reports_the_cpu_the_loop_used_since_the_look_before() {
    let cpu = FakeCpu::default();
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(cpu.clone())), t0);
    let beat = Heartbeat::new();
    looks.look(&beat, timing(), t0, &mut nothing);
    assert_eq!(
        looks.cpu_delta(),
        Some(Duration::ZERO),
        "first look: no use"
    );
    cpu.runs.store(true, Ordering::SeqCst);
    looks.look(&beat, timing(), t0 + Duration::from_secs(1), &mut nothing);
    assert_eq!(looks.cpu_delta(), Some(Duration::from_millis(1)));
    assert!(looks.beat_age() < Duration::from_secs(1));
}

/// With no readable clock a look has no CPU delta.
#[test]
fn no_readable_clock_has_no_cpu_delta() {
    let t0 = Instant::now();
    let mut looks = Looks::new(None, t0);
    looks.look(&Heartbeat::new(), timing(), t0, &mut nothing);
    assert_eq!(looks.cpu_delta(), None);
}

/// Every change of the loop's liveness is a log line naming the old and new state, the beat's age
/// and the CPU delta, and an unchanged state says nothing.
#[test]
fn every_change_of_liveness_is_said_with_the_beat_age_and_the_cpu_delta() {
    let beat = Arc::new(Heartbeat::new());
    let (publish, rx) = publishing();
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = {
        let said = Arc::clone(&said);
        move |line: &str| said.lock().unwrap().push(line.to_string())
    };
    let thread = spawn(
        Arc::clone(&beat),
        Some(Box::new(FakeCpu::default())),
        fast(),
        publish,
        note,
    )
    .expect("spawns");
    assert_eq!(next(&rx), ServingStatus::Serving);
    assert_eq!(next(&rx), ServingStatus::NotServing);
    beat.beat();
    assert_eq!(next(&rx), ServingStatus::Serving);
    thread.stop();
    let said = said.lock().unwrap();
    let health: Vec<&String> = said.iter().filter(|l| l.contains("loop health")).collect();
    assert!(health[0].contains("Beating"), "{health:?}");
    // A stale loop is Busy through the idle grace, then Stuck.
    let stuck = health
        .iter()
        .find(|l| l.contains("-> Stuck"))
        .unwrap_or_else(|| panic!("a Stuck change: {health:?}"));
    assert!(
        stuck.contains("beat age") && stuck.contains("cpu +0"),
        "{stuck}"
    );
    assert!(
        health.iter().any(|l| l.contains("Stuck -> Beating")),
        "back: {health:?}"
    );
    for pair in health.windows(2) {
        assert_ne!(
            pair[0].split('(').next(),
            pair[1].split('(').next(),
            "a repeated state is not said again: {health:?}"
        );
    }
}

/// A start-up that outlasts the stale bound (the catch-up replays every read model) is not a stuck
/// loop, since killing it would only restart the same start-up.
#[test]
fn a_start_up_longer_than_the_stale_bound_is_not_stuck() {
    let beat = Heartbeat::starting();
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(FakeCpu::default())), t0);
    let late = Heartbeat::starting_aged(timing().bound * 10);
    looks.look(&late, timing(), t0, &mut nothing);
    assert_eq!(
        looks.look(&late, timing(), t0 + Duration::from_secs(10), &mut nothing),
        Liveness::Beating,
        "a start-up ten bounds long, parked, is still starting"
    );
    assert!(beat.is_starting());
}

/// A start-up that never ends is still caught: past the ceiling it is stuck.
#[test]
fn a_start_up_past_the_ceiling_is_stuck() {
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(FakeCpu::default())), t0);
    let late = Heartbeat::starting_aged(timing().ceiling + Duration::from_secs(1));
    looks.look(&late, timing(), t0, &mut nothing);
    assert_eq!(
        looks.look(&late, timing(), t0 + Duration::from_secs(10), &mut nothing),
        Liveness::Stuck
    );
}

/// The loop's first beat ends the start-up, and from then on the plain stale bound holds.
#[test]
fn the_first_beat_ends_the_start_up_and_the_plain_bound_holds() {
    let beat = Heartbeat::starting_aged(Duration::from_secs(3600));
    beat.beat();
    assert!(!beat.is_starting());
    let t0 = Instant::now();
    let mut looks = Looks::new(Some(Box::new(FakeCpu::default())), t0);
    let stale = Heartbeat::aged(timing().bound * 2);
    looks.look(&stale, timing(), t0, &mut nothing);
    assert_eq!(
        looks.look(&stale, timing(), t0 + Duration::from_secs(10), &mut nothing),
        Liveness::Stuck
    );
}

/// The health thread's own first beat is not the loop's, so a heartbeat still starting stays
/// starting through it.
#[test]
fn spawning_the_health_thread_does_not_end_the_start_up() {
    let beat = Arc::new(Heartbeat::starting());
    let (publish, rx) = publishing();
    let thread = spawn(Arc::clone(&beat), None, fast(), publish, nothing).expect("spawns");
    assert_eq!(next(&rx), ServingStatus::Serving);
    assert!(beat.is_starting());
    thread.stop();
}

/// The health thread makes a further look each round, for what else the daemon would say of a stall
/// (such as locks held too long).
#[test]
fn the_health_thread_makes_the_extra_look_each_time_round_and_can_say() {
    let beat = Arc::new(Heartbeat::new());
    let (publish, _rx) = publishing();
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = {
        let said = Arc::clone(&said);
        move |line: &str| said.lock().unwrap().push(line.to_string())
    };
    let thread = super::spawn_with(
        Arc::clone(&beat),
        None,
        fast(),
        publish,
        note,
        |say: &mut dyn FnMut(&str)| say("extra look"),
    )
    .expect("spawns");
    std::thread::sleep(Duration::from_millis(100));
    thread.stop();
    let count = said
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("extra look"))
        .count();
    assert!(count >= 2, "every look, not once: {count}");
}
