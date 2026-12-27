//! The body over Claude's adapter and a scripted process: the test plays the far end of the pipes, line by line, so every
//! order of events is the test's own and nothing waits for a clock.
//!
//! Rules: RUN-FEED-001 (a message arrives once), RUN-FEED-004 (the run decides the order, not the program's own queue),
//! RUN-LIFE-001/002 (what was seen is told, an exit is told once from the process alone), RUN-STOP-001 (a stop does not
//! wait for a start or a hand-over that hangs).

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its threads and files are the test's own"
)]

mod common;

use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use common::{agent_env, order, runtime, surroundings, Recorder, Scripted, Wiring, BACKSTOP};
use engine_ports::{
    scripted_process, Exit, Handing, LaunchFailure, Limits, Peer, PipedProcess, RunnerLauncher,
    Running, TurnCommand, SCRIPTED_PID,
};
use seat_ports::{
    AgentBody, ConversationId, HandOver, MessageId, NotGiven, SeatName, SeatedAt, Seen, TurnEnd,
    Way,
};
use seat_runner::{program_id, RunnerBody, HAND_OVER_BEFORE_WRITE, START_BEFORE_LAUNCH};
use seat_test_support::TestMoments;
use serde_json::{json, Value};
use test_dir::TestDir;

/// What the far end says to end a turn.
type Ends = Box<dyn Fn(&Peer, &str)>;

/// A launcher that hands a scripted process over once, and counts how often it was asked.
struct Counting {
    inner: Handing,
    launches: Arc<AtomicUsize>,
}

impl RunnerLauncher for Counting {
    fn launch(&self, c: &TurnCommand, l: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        self.inner.launch(c, l)
    }
    fn launch_terminal(&self, c: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        self.inner.launch_terminal(c)
    }
    fn launch_piped(&self, c: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        self.launches.fetch_add(1, Ordering::SeqCst);
        self.inner.launch_piped(c)
    }
}

struct Rig {
    home: TestDir,
    _runtime: tokio::runtime::Runtime,
    record: Arc<Recorder>,
    ending: Arc<Scripted>,
    launches: Arc<AtomicUsize>,
    wiring: Wiring,
    peer: Option<Peer>,
}

impl Rig {
    fn new() -> Rig {
        Rig::with(|process| process, common::no_moments())
    }

    /// `adapt` changes the pipes before they are handed over; `moments` is what the body names its moments to.
    fn with(
        adapt: impl FnOnce(PipedProcess) -> PipedProcess,
        moments: Arc<dyn seat_ports::Moments>,
    ) -> Rig {
        let home = TestDir::new("seat-runner-scripted");
        let runtime = runtime();
        let (process, peer) = scripted_process();
        let launches = Arc::new(AtomicUsize::new(0));
        let record = Arc::new(Recorder::default());
        let ending = Scripted::named(SCRIPTED_PID, "start-1");
        let wiring = Wiring {
            record: record.clone(),
            launcher: Arc::new(Counting {
                inner: Handing::the(adapt(process)),
                launches: launches.clone(),
            }),
            ending: ending.clone(),
            surroundings: surroundings(home.path(), agent_env(home.path())),
            moments,
            env: Default::default(),
            handle: runtime.handle().clone(),
        };
        Rig {
            home,
            _runtime: runtime,
            record,
            ending,
            launches,
            wiring,
            peer: Some(peer),
        }
    }

    fn start(&self, body: &RunnerBody) {
        body.start(order(self.home.path(), SeatedAt::Pipes, "claude"))
            .unwrap();
    }
}

fn seat() -> SeatName {
    SeatName::from("brave-otter")
}

fn mid(text: &str) -> MessageId {
    MessageId::from(text)
}

fn wake(id: &str, text: &str) -> HandOver {
    hand(id, text, Way::Wake)
}

fn hand(id: &str, text: &str, way: Way) -> HandOver {
    HandOver {
        message: mid(id),
        text: text.to_string(),
        way,
        retry: false,
    }
}

fn uuid(id: &str) -> String {
    program_id(&seat(), &mid(id))
}

// ---- what the far end says, as the program says it ----

fn init(peer: &Peer) {
    peer.say(
        &json!({"type":"system","subtype":"init","session_id":"S1","cwd":"/work","tools":[]})
            .to_string(),
    );
}

fn echo(peer: &Peer, id: &str) {
    peer.say(
        &json!({"type":"user","uuid":uuid(id),"isReplay":true,"session_id":"S1",
                "message":{"role":"user","content":"x"}})
        .to_string(),
    );
}

fn result(peer: &Peer, answered: &[&str], text: &str) {
    let ids: Vec<String> = answered.iter().map(|id| uuid(id)).collect();
    peer.say(
        &json!({"type":"result","subtype":"success","is_error":false,"result":text,"session_id":"S1",
                "user_message_uuids":ids})
        .to_string(),
    );
}

fn failed(peer: &Peer, status: u32, text: &str) {
    peer.say(
        &json!({"type":"result","subtype":"success","is_error":true,"api_error_status":status,
                "result":text,"session_id":"S1"})
        .to_string(),
    );
}

/// The next line the body wrote to the program, as JSON.
fn heard(peer: &mut Peer) -> Value {
    serde_json::from_str(&peer.heard().expect("a line was written")).unwrap()
}

fn turn_ends(seen: &[Seen]) -> Vec<(Vec<MessageId>, TurnEnd, String)> {
    seen.iter()
        .filter_map(|s| match s {
            Seen::TurnEnded {
                messages,
                how,
                text,
            } => Some((messages.clone(), how.clone(), text.clone())),
            _ => None,
        })
        .collect()
}

fn turns_ended(n: usize) -> impl Fn(&[Seen]) -> bool {
    move |seen| turn_ends(seen).len() >= n
}

/// The agent as a program that leaves when its input ends: the far end exits 0 once the body closes its stdin.
fn leaves_when_input_ends(mut peer: Peer) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        while peer.heard().is_some() {}
        peer.exit(Exit {
            code: Some(0),
            signal: None,
        });
    })
}

/// "Launched" is when the process runs, "ready" when the agent says so, and not before.
#[test]
fn ready_is_told_when_the_agent_says_so_and_not_when_it_is_launched() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    assert_eq!(rig.launches.load(Ordering::SeqCst), 1);
    assert_eq!(rig.record.all(), []);
    let peer = rig.peer.take().unwrap();
    init(&peer);
    let seen = rig.record.wait("the agent is ready", |s| !s.is_empty());
    assert_eq!(
        seen,
        [Seen::AgentStarted {
            conversation: ConversationId::from("S1"),
            process: rig.ending.process.clone()
        }]
    );
    drop(peer);
}

/// A message is written once under the id the program knows it by, and the same message handed over again is not written again.
#[test]
fn a_message_is_written_once_and_not_again_when_handed_over_again() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "check the tests")).unwrap();
    let line = heard(&mut peer);
    assert_eq!(line["uuid"], uuid("m1"));
    assert_eq!(line["message"]["content"], "check the tests");
    // The answer to the first call was lost: the second finds it given, and writes nothing.
    body.hand_over(wake("m1", "check the tests")).unwrap();
    echo(&peer, "m1");
    result(&peer, &["m1"], "done");
    rig.record.wait("the turn ended", turns_ended(1));
    body.hand_over(wake("m2", "now the docs")).unwrap();
    // The next line is the next message: the repeat of m1 was never written.
    assert_eq!(heard(&mut peer)["uuid"], uuid("m2"));
}

/// The same words in two messages are two messages; the id, not the text, is the message.
#[test]
fn the_same_words_with_two_ids_are_two_messages() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "check the tests")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m1"));
    echo(&peer, "m1");
    result(&peer, &["m1"], "done");
    rig.record.wait("the turn ended", turns_ended(1));
    body.hand_over(wake("m2", "check the tests")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m2"));
}

/// The run decides the order: a wake handed over while a turn runs is not taken and nothing is written, so the program's
/// own queue never holds it.
#[test]
fn a_wake_is_not_handed_over_while_a_turn_runs() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m1"));
    let refused = body.hand_over(wake("m2", "two")).unwrap_err();
    assert!(matches!(refused, NotGiven::NotTaken(_)), "{refused:?}");
    echo(&peer, "m1");
    result(&peer, &["m1"], "done");
    rig.record.wait("the turn ended", turns_ended(1));
    // Offered again when no turn runs, it is taken, and it is the next line: the refused call wrote nothing.
    body.hand_over(wake("m2", "two")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m2"));
}

/// A steer joins the turn that runs, written at once with its priority.
#[test]
fn a_steer_joins_the_turn_that_runs() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    rig.record.wait("the turn began", |s| !s.is_empty());
    body.hand_over(hand("m2", "two", Way::Steer)).unwrap();
    let line = heard(&mut peer);
    assert_eq!(
        (line["uuid"].clone(), line["priority"].clone()),
        (json!(uuid("m2")), json!("next"))
    );
}

/// A way that the program does not take is not taken, never made another way by the body: the run lowers it.
#[test]
fn a_way_the_program_lacks_is_not_taken() {
    let rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Terminal);
    assert_eq!(body.ways(), [Way::Wake, Way::Steer, Way::Urgent]);
    let pipes = rig.wiring.body(SeatedAt::Pipes);
    assert_eq!(
        pipes.ways(),
        [Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt]
    );
}

/// A message that the program holds in a queue of its own is not "certainly not given": it will be written after the turn.
/// It is neither given again nor told as not taken, and it is written once, when the program is ready for it.
#[test]
fn a_message_in_the_programs_own_queue_is_not_told_as_not_taken() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    rig.record.wait("the turn began", |s| !s.is_empty());
    body.hand_over(hand("m2", "two", Way::Steer)).unwrap();
    heard(&mut peer);
    // The turn ends having answered only m1: the program goes on with m2 by itself, and the body sees no turn.
    result(&peer, &["m1"], "done");
    rig.record.wait("the turn ended", turns_ended(1));
    let held = body.hand_over(wake("m3", "three")).unwrap_err();
    assert!(matches!(held, NotGiven::MaybeGiven(_)), "{held:?}");
    // Handed over again, it is the same answer, and it is not written again.
    let again = body.hand_over(wake("m3", "three")).unwrap_err();
    assert_eq!(again, held);
    echo(&peer, "m2");
    result(&peer, &["m2"], "done");
    assert_eq!(heard(&mut peer)["uuid"], uuid("m3"));
}

/// An interrupt cuts the turn and its message is the next turn; a wake handed over in between is the run's to hold back.
#[test]
fn a_wake_waits_for_the_turn_that_an_interrupt_begins() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    rig.record.wait("the turn began", |s| !s.is_empty());
    body.hand_over(hand("m2", "two", Way::Interrupt)).unwrap();
    assert_eq!(heard(&mut peer)["type"], "control_request");
    // The cut turn has ended, and the interrupt's message is not begun yet: a wake still does not go in.
    peer.say(
        &json!({"type":"result","subtype":"error_during_execution","is_error":true,
                "terminal_reason":"aborted_tools","session_id":"S1"})
        .to_string(),
    );
    rig.record.wait("the cut turn ended", turns_ended(1));
    assert!(matches!(
        body.hand_over(wake("m3", "three")).unwrap_err(),
        NotGiven::NotTaken(_)
    ));
    assert_eq!(heard(&mut peer)["uuid"], uuid("m2"));
    echo(&peer, "m2");
    result(&peer, &["m2"], "done");
    rig.record.wait("the second turn ended", turns_ended(2));
    body.hand_over(wake("m3", "three")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m3"));
    let ends = turn_ends(&rig.record.all());
    assert_eq!(ends[0].1, TurnEnd::Cut);
    assert_eq!(ends[1].1, TurnEnd::Answered);
}

/// A write that failed, perhaps after part of it, is not "certainly not given": it may be given, and it is not written again.
#[test]
fn a_write_that_failed_may_have_been_given() {
    struct Failing;
    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let rig = Rig::with(
        |mut process| {
            process.stdin = Box::new(Failing);
            process
        },
        common::no_moments(),
    );
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let first = body.hand_over(wake("m1", "one")).unwrap_err();
    assert!(matches!(first, NotGiven::MaybeGiven(_)), "{first:?}");
    assert_eq!(body.hand_over(wake("m1", "one")).unwrap_err(), first);
}

/// Which messages a turn answered is as the program reports it, and an outcome is told as what it was: answered, cut on
/// purpose, failed, or ended by the provider's limit; a limit is told as one.
#[test]
fn a_turns_end_is_told_apart() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    let cases: [(&str, Ends); 4] = [
        ("m1", Box::new(|p, id| result(p, &[id], "done"))),
        ("m2", Box::new(|p, _| failed(p, 429, "usage limit reached"))),
        ("m3", Box::new(|p, _| failed(p, 500, "overloaded"))),
        (
            "m4",
            Box::new(|p, _| {
                p.say(
                    &json!({"type":"result","subtype":"error_during_execution","is_error":true,
                            "terminal_reason":"aborted_streaming","result":"cut","session_id":"S1"})
                    .to_string(),
                );
            }),
        ),
    ];
    for (n, (id, end)) in cases.iter().enumerate() {
        body.hand_over(wake(id, "x")).unwrap();
        heard(&mut peer);
        echo(&peer, id);
        end(&peer, id);
        rig.record.wait("the turn ended", turns_ended(n + 1));
    }
    let seen = rig.record.all();
    let ends = turn_ends(&seen);
    assert_eq!(
        ends,
        [
            (vec![mid("m1")], TurnEnd::Answered, "done".to_string()),
            (
                vec![mid("m2")],
                TurnEnd::Limit,
                "usage limit reached".to_string()
            ),
            (
                vec![mid("m3")],
                TurnEnd::Failed("engine_error".to_string()),
                "overloaded".to_string()
            ),
            (vec![mid("m4")], TurnEnd::Cut, "cut".to_string()),
        ]
    );
    let limits = seen
        .iter()
        .filter(|s| matches!(s, Seen::LimitReached { .. }))
        .count();
    assert_eq!(limits, 1);
    let started: Vec<_> = seen
        .iter()
        .filter_map(|s| match s {
            Seen::TurnStarted { messages } => Some(messages.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        started,
        [[mid("m1")], [mid("m2")], [mid("m3")], [mid("m4")]]
    );
}

/// The exit is told from the process alone, once, as it was: a code, or a signal with no code. Lines that speak of an end
/// (a session that is over, a result) end nothing.
#[test]
fn an_exit_is_told_once_from_the_process_as_it_was() {
    for exit in [
        Exit {
            code: Some(0),
            signal: None,
        },
        Exit {
            code: Some(3),
            signal: None,
        },
        Exit {
            code: None,
            signal: Some(9),
        },
    ] {
        let mut rig = Rig::new();
        let body = rig.wiring.body(SeatedAt::Pipes);
        rig.start(&body);
        let peer = rig.peer.take().unwrap();
        init(&peer);
        // What the agent says of its own end is a line, not an exit.
        peer.say(&json!({"type":"system","subtype":"hook_response","hook_event":"SessionEnd","reason":"other"}).to_string());
        peer.say(&json!({"type":"result","subtype":"success","is_error":false,"result":"bye","session_id":"S1"}).to_string());
        rig.record.wait("the agent is ready", |s| !s.is_empty());
        assert_eq!(rig.record.exits(), []);
        peer.exit(exit);
        let seen = rig.record.wait("the exit", |s| {
            s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
        });
        let exits: Vec<_> = seen
            .iter()
            .filter(|s| matches!(s, Seen::AgentExited { .. }))
            .collect();
        assert_eq!(
            exits,
            [&Seen::AgentExited {
                code: exit.code,
                signal: exit.signal,
                detail: String::new()
            }]
        );
        // Whatever comes after is the same: the process told it once.
        body.stop(Duration::from_millis(50));
        assert_eq!(rig.record.exits().len(), 1);
    }
}

/// An exit in the middle of a turn ends that turn as cut, then the agent, and no message of it is told answered.
#[test]
fn an_exit_in_a_turn_ends_the_turn_and_then_the_agent() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    peer.exit(Exit {
        code: Some(3),
        signal: None,
    });
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    let kinds: Vec<&str> = seen
        .iter()
        .map(|s| match s {
            Seen::TurnStarted { .. } => "started",
            Seen::TurnEnded {
                how: TurnEnd::Cut, ..
            } => "cut",
            Seen::AgentExited { .. } => "exit",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["started", "cut", "exit"]);
}

/// A stop that finds the start held before the agent is launched returns at once, and the start, let go, launches nothing.
#[test]
fn a_stop_does_not_wait_for_a_start_that_hangs_and_the_start_launches_nothing_after() {
    let home = TestDir::new("seat-runner-moments");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(START_BEFORE_LAUNCH.name()).unwrap();
    let rig = Rig::with(|p| p, Arc::new(moments.clone()));
    let body = Arc::new(rig.wiring.body(SeatedAt::Pipes));
    let starter = {
        let (body, order) = (
            Arc::clone(&body),
            order(rig.home.path(), SeatedAt::Pipes, "claude"),
        );
        std::thread::spawn(move || body.start(order))
    };
    moments.wait_held(START_BEFORE_LAUNCH.name(), 1).unwrap();
    let (done, stopped) = mpsc::channel();
    {
        let body = Arc::clone(&body);
        std::thread::spawn(move || {
            body.stop(Duration::from_secs(10));
            let _ = done.send(());
        });
    }
    stopped
        .recv_timeout(BACKSTOP)
        .expect("the stop came back while the start was held");
    moments.release(START_BEFORE_LAUNCH.name()).unwrap();
    let started = starter.join().unwrap();
    assert!(started.is_err(), "{started:?}");
    assert_eq!(rig.launches.load(Ordering::SeqCst), 0);
    assert!(matches!(
        rig.record.all().as_slice(),
        [Seen::CouldNotStart { .. }]
    ));
    // A start after a stop launches nothing either.
    assert!(body
        .start(order(rig.home.path(), SeatedAt::Pipes, "claude"))
        .is_err());
    assert_eq!(rig.launches.load(Ordering::SeqCst), 0);
}

/// A hand-over that is held before its write is cut by a stop: the stop returns with the agent and everything exited, and the
/// hand-over, let go, writes nothing and says it was certainly not given.
#[test]
fn a_stop_does_not_wait_for_a_hand_over_that_hangs() {
    let home = TestDir::new("seat-runner-moments");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(HAND_OVER_BEFORE_WRITE.name()).unwrap();
    let mut rig = Rig::with(|p| p, Arc::new(moments.clone()));
    let body = Arc::new(rig.wiring.body(SeatedAt::Pipes));
    rig.start(&body);
    let ender = leaves_when_input_ends(rig.peer.take().unwrap());
    let giver = {
        let body = Arc::clone(&body);
        std::thread::spawn(move || body.hand_over(wake("m1", "one")))
    };
    moments.wait_held(HAND_OVER_BEFORE_WRITE.name(), 1).unwrap();
    body.stop(Duration::from_secs(10));
    assert_eq!(rig.record.exits().len(), 1);
    moments.release(HAND_OVER_BEFORE_WRITE.name()).unwrap();
    let answer = giver.join().unwrap();
    assert!(matches!(answer, Err(NotGiven::NotTaken(_))), "{answer:?}");
    ender.join().unwrap();
}

/// An agent that never says it is ready is ended all the same, and nothing is told as ready.
#[test]
fn a_stop_ends_an_agent_that_never_said_it_was_ready() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    let ender = leaves_when_input_ends(rig.peer.take().unwrap());
    body.stop(Duration::from_secs(10));
    ender.join().unwrap();
    assert!(matches!(
        rig.record.all().as_slice(),
        [Seen::AgentExited { code: Some(0), .. }]
    ));
    // What is stopped takes nothing more.
    assert!(matches!(
        body.hand_over(wake("m1", "one")),
        Err(NotGiven::NotTaken(_))
    ));
}

/// A body that has no agent takes nothing: certainly not given.
#[test]
fn a_hand_over_before_the_start_is_certainly_not_given() {
    let rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    assert!(matches!(
        body.hand_over(wake("m1", "one")),
        Err(NotGiven::NotTaken(_))
    ));
}

/// One body starts one agent.
#[test]
fn a_body_starts_one_agent() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    rig.start(&body);
    assert!(body
        .start(order(rig.home.path(), SeatedAt::Pipes, "claude"))
        .is_err());
    assert_eq!(rig.launches.load(Ordering::SeqCst), 1);
    let ender = leaves_when_input_ends(rig.peer.take().unwrap());
    body.stop(Duration::from_secs(10));
    ender.join().unwrap();
}

/// A role that needs a container is refused, and nothing is launched.
#[test]
fn a_container_is_refused() {
    let rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    let mut refused = order(rig.home.path(), SeatedAt::Pipes, "claude");
    refused.role.place = seat_ports::Place::Container;
    assert!(body.start(refused).is_err());
    assert_eq!(rig.launches.load(Ordering::SeqCst), 0);
}

/// A write that blocks until it is let go, and says when it has begun.
struct Stuck {
    entered: mpsc::Sender<()>,
    gate: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl Write for Stuck {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        let _ = self.entered.send(());
        let (open, bell) = &*self.gate;
        let _guard = bell
            .wait_while(open.lock().unwrap(), |open| !*open)
            .unwrap();
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The handle of a process whose kill is what a kill does to a real one: it exits, its pipes close, and whatever
/// was blocked writing to it is let go.
struct Dies {
    inner: Arc<dyn engine_ports::ProcessControl>,
    peer: std::sync::Mutex<Option<Peer>>,
    gate: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl engine_ports::ProcessControl for Dies {
    fn pid(&self) -> u32 {
        self.inner.pid()
    }
    fn try_wait(&self) -> Result<Option<engine_ports::Waited>, engine_ports::ProcessError> {
        self.inner.try_wait()
    }
    fn wait(&self) -> Result<engine_ports::Waited, engine_ports::ProcessError> {
        self.inner.wait()
    }
    fn terminate(&self, grace: Duration) -> Result<(), engine_ports::ProcessError> {
        self.inner.terminate(grace)
    }
    fn kill(&self) -> Result<(), engine_ports::ProcessError> {
        if let Some(peer) = self.peer.lock().unwrap().take() {
            peer.exit(Exit {
                code: None,
                signal: Some(9),
            });
        }
        let (open, bell) = &*self.gate;
        *open.lock().unwrap() = true;
        bell.notify_all();
        Ok(())
    }
}

/// A hand-over that hangs inside the program's own write, holding the program's lock, does not hold a stop: the stop kills
/// the process when the grace has passed, the exit is told once, and the hand-over comes back as "perhaps given".
#[test]
fn a_stop_does_not_wait_for_a_write_that_hangs_and_the_hand_over_is_perhaps_given() {
    let (entered, hung) = mpsc::channel();
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let (mut piped, peer) = scripted_process();
    piped.stdin = Box::new(Stuck {
        entered,
        gate: Arc::clone(&gate),
    });
    piped.process = Arc::new(Dies {
        inner: Arc::clone(&piped.process),
        peer: std::sync::Mutex::new(Some(peer)),
        gate,
    });
    let rig = Rig::with(move |_| piped, common::no_moments());
    let body = Arc::new(rig.wiring.body(SeatedAt::Pipes));
    rig.start(&body);
    let giver = {
        let body = Arc::clone(&body);
        std::thread::spawn(move || body.hand_over(wake("m1", "one")))
    };
    hung.recv_timeout(BACKSTOP).expect("the write began");
    body.stop(Duration::from_millis(300));
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    // The turn that the write began is ended as cut by the exit, then the exit, once.
    assert!(
        matches!(
            seen.as_slice(),
            [
                Seen::TurnEnded {
                    how: TurnEnd::Cut,
                    ..
                },
                Seen::AgentExited {
                    code: None,
                    signal: Some(9),
                    ..
                }
            ]
        ),
        "{seen:?}"
    );
    let answer = giver.join().unwrap();
    assert!(matches!(answer, Err(NotGiven::MaybeGiven(_))), "{answer:?}");
}

/// Whether a role's prompts are off is the program's adapter's reading of the role's settings.
#[test]
fn a_roles_prompts_are_off_as_the_adapter_reads_its_settings() {
    let rig = Rig::new();
    let body = rig.wiring.body(SeatedAt::Pipes);
    let mut role = order(rig.home.path(), SeatedAt::Pipes, "claude").role;
    assert!(!body.prompts_off(&role));
    role.settings = Some(r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#.to_string());
    assert!(body.prompts_off(&role));
}
