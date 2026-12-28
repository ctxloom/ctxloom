//! What a run reports counts only while it is the seat's present run, and late, doubled and crossed facts leave
//! a state that is sound: first by name, then over generated sequences.

use crate::default_seat::{DefaultSeat, Due};
use crate::domain::*;
use crate::testing::*;
use crate::words::{Ending, TurnEnd, Way};

#[test]
fn what_another_run_reports_counts_for_nothing() {
    let mut w = World::working();
    assert!(w.fact(connected("run-9")).is_empty());
    assert!(w.fact(handed("run-9", "t1")).is_empty());
    assert!(w
        .fact(turn_done("run-9", &["t1"], TurnEnd::Answered))
        .is_empty());
    assert!(w.fact(ended("run-9", Ending::Killed, 100)).is_empty());
    assert!(w.fact(gone("run-9", 100)).is_empty());
    assert!(w.state().live().is_some(), "the present run lives on");
    assert_eq!(w.state().mail.unanswered().len(), 1);
}

#[test]
fn what_an_earlier_run_reports_late_counts_for_nothing_either() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    w.fact(alarm("restart", 105));
    w.fact(connected(RUN2));
    // run-1 is not the present run any more.
    assert!(w.fact(handed(RUN1, "t1")).is_empty());
    assert_eq!(
        names(&w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered))),
        ["TurnDone"],
        "a finished turn of any run of this seat is the transcript's"
    );
    assert!(w.fact(ended(RUN1, Ending::Killed, 110)).is_empty());
    assert!(w.fact(gone(RUN1, 110)).is_empty());
    assert!(w.state().live().is_some_and(|live| live.id == RUN2));
}

#[test]
fn a_fact_that_is_told_twice_changes_nothing_the_second_time() {
    let mut w = World::working();
    assert!(w.fact(connected(RUN1)).is_empty(), "working() connected it");
    assert!(w.fact(handed(RUN1, "t1")).is_empty());
    assert_eq!(
        names(&w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered))),
        ["TurnDone"]
    );
    let again = w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    assert_eq!(names(&again), ["TurnDone"], "its copy, once more");
    assert_eq!(
        w.state().mail.unanswered().len(),
        0,
        "answered once is answered"
    );
    assert_eq!(
        names(&w.fact(ended(RUN1, Ending::Killed, 100))),
        ["RunEnded"]
    );
    assert!(w.fact(ended(RUN1, Ending::Killed, 100)).is_empty());
    assert!(w.fact(gone(RUN1, 100)).is_empty());
}

#[test]
fn a_hand_over_after_the_end_is_late_and_gives_nothing() {
    let mut w = World::working();
    w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert!(w.fact(handed(RUN1, "m1")).is_empty());
    assert!(w.fact(connected(RUN1)).is_empty());
}

#[test]
fn a_crash_and_a_stop_that_cross_each_way_leave_nothing_due() {
    // The crash is recorded first, then the stop finds no run.
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    w.cmd(stop(person())).expect("stopped");
    assert!(w.state().due.is_none());
    assert!(w.fact(alarm("restart", 105)).is_empty());
    // The stop is recorded first, then the crash is reported.
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    assert!(w.state().due.is_none());
}

#[test]
fn an_exit_that_comes_with_a_stop_is_the_stop() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    let events = w.fact(ended(RUN1, Ending::Exited, 100));
    let SeatEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(
        end.cause,
        Cause::OnPurpose,
        "an exit that the stop crossed is not a crash"
    );
}

#[test]
fn a_resume_after_a_stop_that_was_never_confirmed_is_refused_while_the_run_lives() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    assert!(w.cmd(ResumeSeat { times: times() }).is_err());
    w.fact(alarm("stop", 1_000));
    assert!(
        w.cmd(ResumeSeat { times: times() }).is_err(),
        "still in use until it ends"
    );
    w.fact(ended(RUN1, Ending::Lost, 1_001));
    w.cmd(ResumeSeat { times: times() }).expect("now it may");
}

#[test]
fn a_turn_reported_before_its_hand_over_is_still_answered_when_the_hand_over_comes() {
    let mut w = World::working();
    w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    w.fact(turn_done(RUN1, &["m1"], TurnEnd::Answered));
    w.fact(handed(RUN1, "m1"));
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    assert!(
        w.state().mail.unanswered().is_empty(),
        "m1 was answered, whatever the order that the facts came in"
    );
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    assert!(
        w.state().again.is_empty(),
        "nothing that was answered is given again"
    );
}

// -- generated sequences -------------------------------------------------------------------------------------

/// A small, fixed generator: no clock, no entropy, the same sequence for the same seed.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

/// What the invariants remember of the stream so far.
#[derive(Default)]
struct Model {
    live: Option<String>,
    stopped: bool,
    closed: bool,
    handed: Vec<(String, String)>,
    given: Vec<String>,
    answered: Vec<String>,
    cut: Vec<String>,
    /// A turn of the live run was reported; what the turns of it named; what was handed over after a turn and named by none.
    turn_seen: bool,
    named: Vec<String>,
    between: Vec<String>,
}

impl Model {
    #[track_caller]
    fn check(&mut self, ops: &str, events: &[SeatEvent]) {
        for event in events {
            match event {
                SeatEvent::RunWished(wished) => {
                    self.turn_seen = false;
                    self.named.clear();
                    self.between.clear();
                    assert!(
                        self.live.is_none(),
                        "{ops}: a second run while {:?} lives",
                        self.live
                    );
                    assert!(!self.closed, "{ops}: a run for a closed seat");
                    assert!(
                        wished.why != Wish::Restart || !self.stopped,
                        "{ops}: a restart after a stop that nobody lifted"
                    );
                    for id in &wished.again {
                        assert!(
                            !self.answered.contains(id),
                            "{ops}: {id} was answered and is given again"
                        );
                        assert!(
                            !self.cut.contains(id),
                            "{ops}: {id} was cut on purpose and is given again"
                        );
                    }
                    self.live = Some(wished.run.clone());
                    self.stopped = false;
                    self.given.clear();
                }
                SeatEvent::SeatStopped(_) => self.stopped = true,
                SeatEvent::SeatClosed(_) => self.closed = true,
                SeatEvent::HandedOver(handed) => {
                    let key = (handed.run.clone(), handed.message.clone());
                    assert_eq!(
                        self.live.as_deref(),
                        Some(handed.run.as_str()),
                        "{ops}: a hand-over to a run that is not there"
                    );
                    assert!(!self.handed.contains(&key), "{ops}: {key:?} handed twice");
                    self.handed.push(key);
                    self.given.push(handed.message.clone());
                    if self.turn_seen && !self.named.contains(&handed.message) {
                        self.between.push(handed.message.clone());
                    }
                }
                SeatEvent::TurnDone(done) => {
                    if self.live.as_deref() == Some(done.run.as_str()) {
                        self.turn_seen = true;
                        self.named.extend(done.messages.iter().cloned());
                        self.between.retain(|m| !done.messages.contains(m));
                    }
                    if self.live.as_deref() == Some(done.run.as_str())
                        && matches!(done.how, TurnEnd::Answered | TurnEnd::Failed)
                    {
                        self.answered.extend(done.messages.iter().cloned());
                        self.given.retain(|g| !done.messages.contains(g));
                    }
                }
                SeatEvent::RunEnded(end) => {
                    assert_eq!(
                        self.live.as_deref(),
                        Some(end.run.as_str()),
                        "{ops}: the end of a run that is not the present one"
                    );
                    if end.cause == Cause::OnPurpose {
                        // What was handed over after the last turn and was never in one is not in the conversation: it is given again.
                        let between = std::mem::take(&mut self.between);
                        self.cut
                            .extend(self.given.iter().filter(|g| !between.contains(g)).cloned());
                    }
                    self.live = None;
                    self.given.clear();
                }
                SeatEvent::MessageAccepted(accepted) if !accepted.run.is_empty() => {
                    assert_eq!(
                        self.live.as_deref(),
                        Some(accepted.run.as_str()),
                        "{ops}: posted to a run that is not there"
                    );
                    assert!(
                        !self.stopped,
                        "{ops}: posted to a run that is being stopped"
                    );
                }
                _ => {}
            }
        }
    }
}

/// The seat, a clock and a generator: what a step chooses from.
struct Pick<'a> {
    rng: &'a mut Lcg,
    clock: i64,
    state: crate::default_seat::DefaultSeat,
}

impl Pick<'_> {
    fn of<T: Copy>(&mut self, among: &[T]) -> T {
        among[usize::try_from(self.rng.next(among.len() as u64)).unwrap_or(0)]
    }

    /// A message that the seat knows, or one that it does not.
    fn message(&mut self) -> String {
        let known: Vec<String> = self
            .state
            .mail
            .waiting()
            .iter()
            .chain(self.state.mail.unanswered().iter())
            .map(ToString::to_string)
            .collect();
        match known.is_empty() {
            true => "t1".to_string(),
            false => known[usize::try_from(self.rng.next(known.len() as u64)).unwrap_or(0)].clone(),
        }
    }

    /// An alarm: the one that is due, one that is moved a second, or the stop's.
    fn alarm(&mut self) -> (&'static str, i64) {
        let due = match &self.state.due {
            Some(Due::Restart { at }) => Some((RESTART_ID, at.as_second())),
            Some(Due::GiveUp { at }) => Some((GIVE_UP_ID, at.as_second())),
            None => None,
        };
        match (self.rng.next(3), due, &self.state.stop_by) {
            (0, Some(due), _) => due,
            (1, _, Some((_, by))) => (STOP_ID, by.as_second()),
            (_, Some((name, when)), _) => (name, when + 1),
            _ => (RESTART_ID, self.clock),
        }
    }
}

/// A command of a generated sequence, from a person, the orchestrator or another seat.
fn command(w: &mut World, pick: &mut Pick<'_>, n: u32) -> (String, Vec<SeatEvent>) {
    let caller = pick.of(&[0, 1, 2]);
    let caller = [person(), agent(BOSS), agent("other")][caller].clone();
    let by = at(pick.clock + 10);
    match pick.rng.next(7) {
        0 | 1 => {
            let id = format!("m{n}");
            (
                format!("send {id}"),
                w.cmd(send(&id, Way::Wake, caller)).unwrap_or_default(),
            )
        }
        2 | 3 => ("stop".to_string(), w.cmd(stop(caller)).unwrap_or_default()),
        4 if pick.rng.next(6) == 0 => (
            "close".to_string(),
            w.cmd(CloseSeat {
                caller,
                stop_by: by,
            })
            .unwrap_or_default(),
        ),
        _ => (
            "resume".to_string(),
            w.cmd(ResumeSeat { times: times() }).unwrap_or_default(),
        ),
    }
}

/// A fact of a generated sequence, about the present run or an old one.
fn fact(w: &mut World, pick: &mut Pick<'_>) -> (String, Vec<SeatEvent>) {
    let present = pick
        .state
        .run
        .as_ref()
        .map_or_else(|| RUN1.to_string(), |run| run.id.clone());
    let run = if pick.rng.next(5) == 0 {
        "run-old".to_string()
    } else {
        present
    };
    match pick.rng.next(8) {
        0 => (format!("connected {run}"), w.fact(connected(&run))),
        1 | 2 => {
            let message = pick.message();
            (
                format!("handed {run} {message}"),
                w.fact(handed(&run, &message)),
            )
        }
        3 => {
            let message = pick.message();
            let how = pick.of(&[
                TurnEnd::Answered,
                TurnEnd::Failed,
                TurnEnd::Cut,
                TurnEnd::Limit,
            ]);
            (
                format!("turn {run} {message} {how:?}"),
                w.fact(turn_done(&run, &[message.as_str()], how)),
            )
        }
        4 | 5 => {
            let ending = pick.of(&[
                Ending::Exited,
                Ending::Killed,
                Ending::Stopped,
                Ending::CouldNotStart,
                Ending::Limit,
                Ending::Lost,
            ]);
            (
                format!("ended {run} {ending:?}"),
                w.fact(ended(&run, ending, pick.clock)),
            )
        }
        _ => (format!("gone {run}"), w.fact(gone(&run, pick.clock))),
    }
}

/// One step of a generated sequence: what is told, chosen from what the seat is in.
fn step(w: &mut World, rng: &mut Lcg, clock: &mut i64, n: u32) -> (String, Vec<SeatEvent>) {
    *clock += 1 + i64::try_from(rng.next(30)).unwrap_or(0);
    let mut pick = Pick {
        rng,
        clock: *clock,
        state: w.state(),
    };
    match pick.rng.next(16) {
        0..=4 => command(w, &mut pick, n),
        5..=12 => fact(w, &mut pick),
        _ => {
            let (name, when) = pick.alarm();
            (format!("alarm {name} {when}"), w.fact(alarm(name, when)))
        }
    }
}

const RESTART_ID: &str = crate::RESTART;
const GIVE_UP_ID: &str = crate::GIVE_UP;
const STOP_ID: &str = crate::STOP;

#[test]
fn any_order_of_commands_and_facts_leaves_a_sound_seat() {
    for seed in 0..300_u64 {
        let mut rng = Lcg(seed);
        let mut world = World::working();
        let mut model = Model {
            live: Some(RUN1.to_string()),
            given: vec!["t1".to_string()],
            handed: vec![(RUN1.to_string(), "t1".to_string())],
            ..Model::default()
        };
        let mut clock = 100;
        let mut done = format!("seed {seed}:");
        for n in 0..60 {
            let (op, events) = step(&mut world, &mut rng, &mut clock, n);
            done.push_str(&format!(" | {op}"));
            model.check(&done, &events);
            // What a reader of the whole stream works out of the mail is what the seat itself holds.
            let all = world.events();
            let own: Vec<String> = world
                .state()
                .mail
                .waiting()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(DefaultSeat::waiting_after(&all), own, "{done}");
        }
    }
}

/// A runner that was killed after its agent had answered reports the answer only when the next runner begins (it settles the run
/// before): the restart may be wished by then, with the answered message given back. The answer, told late, takes it out of what
/// the new run is given, and what the agent of the new run is given is only what is new.
#[test]
fn an_answer_reported_late_takes_a_message_out_of_what_the_new_run_is_given() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Lost, 100));
    w.fact(alarm("restart", 105));
    assert_eq!(
        w.state().mail.waiting().len(),
        1,
        "given back to the new run for now"
    );
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    assert!(
        w.state().mail.waiting().is_empty(),
        "answered by the run before, and not given again"
    );
}
