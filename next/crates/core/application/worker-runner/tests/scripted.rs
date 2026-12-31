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

use common::{
    agent_env, order, runtime, surroundings, AlreadyGone, Recorder, Scripted, Wiring, BACKSTOP,
};
use engine_ports::{
    scripted_process, Exit, Handing, LaunchFailure, Limits, Peer, PipedProcess, RunnerLauncher,
    Running, TurnCommand, SCRIPTED_PID,
};
use serde_json::{json, Value};
use test_dir::TestDir;
use worker_ports::{
    AgentBody, HandOver, MessageId, NotGiven, Seen, TurnEnd, Way, WorkerAt, WorkerName,
};
use worker_runner::{program_id, RunnerBody, HAND_OVER_BEFORE_WRITE, START_BEFORE_LAUNCH};
use worker_test_support::TestMoments;

/// What the far end says to end a turn.
type Ends = Box<dyn Fn(&Peer, &str)>;

/// A launcher that hands a scripted process over once, and counts how often it was asked.
struct Counting {
    inner: Handing,
    launches: Arc<AtomicUsize>,
    /// The environment of the command of each launch, by name.
    envs: Arc<std::sync::Mutex<Vec<std::collections::BTreeMap<String, String>>>>,
    /// The arguments of each launch.
    args: Arc<std::sync::Mutex<Vec<Vec<String>>>>,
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
        self.envs.lock().unwrap().push(c.env.clone());
        self.args.lock().unwrap().push(c.args.clone());
        self.inner.launch_piped(c)
    }
}

struct Rig {
    home: TestDir,
    _runtime: tokio::runtime::Runtime,
    record: Arc<Recorder>,
    ending: Arc<Scripted>,
    launches: Arc<AtomicUsize>,
    envs: Arc<std::sync::Mutex<Vec<std::collections::BTreeMap<String, String>>>>,
    args: Arc<std::sync::Mutex<Vec<Vec<String>>>>,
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
        moments: Arc<dyn worker_ports::Moments>,
    ) -> Rig {
        let home = TestDir::new("worker-runner-scripted");
        let runtime = runtime();
        let (process, peer) = scripted_process();
        let launches = Arc::new(AtomicUsize::new(0));
        let envs = Arc::new(std::sync::Mutex::new(Vec::new()));
        let args = Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = Arc::new(Recorder::default());
        let ending = Scripted::named(SCRIPTED_PID, "start-1");
        let wiring = Wiring {
            record: record.clone(),
            launcher: Arc::new(Counting {
                inner: Handing::the(adapt(process)),
                launches: launches.clone(),
                envs: envs.clone(),
                args: args.clone(),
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
            envs,
            args,
            wiring,
            peer: Some(peer),
        }
    }

    fn start(&self, body: &RunnerBody) {
        body.start(order(self.home.path(), WorkerAt::Pipes, "claude"))
            .unwrap();
    }
}

fn worker() -> WorkerName {
    WorkerName::from("brave-otter")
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
    }
}

fn uuid(id: &str) -> String {
    program_id(&worker(), &mid(id))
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

/// Claude's stream says nothing, not even `init`, before it is first written to, so the agent is told as started when its process
/// runs, in the conversation the run started it in; its own `init` later tells nothing more.
#[test]
fn the_agent_is_told_as_started_when_it_runs_in_the_conversation_the_run_gave_it_and_init_tells_nothing_more(
) {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    assert_eq!(rig.launches.load(Ordering::SeqCst), 1);
    let mut peer = rig.peer.take().unwrap();
    let seen = rig.record.wait("the agent runs", |s| !s.is_empty());
    let [Seen::AgentStarted {
        conversation,
        process,
    }] = seen.as_slice()
    else {
        panic!("{seen:?}")
    };
    assert_eq!(*process, rig.ending.process);
    let line_for_the_first = {
        body.hand_over(wake("m1", "check the tests")).unwrap();
        heard(&mut peer)
    };
    assert_eq!(line_for_the_first["message"]["content"], "check the tests");
    init(&peer);
    echo(&peer, "m1");
    let seen = rig.record.wait("the turn began", |s| s.len() >= 2);
    assert!(
        matches!(seen.as_slice(), [Seen::AgentStarted { conversation: c, .. }, Seen::TurnStarted { .. }] if c == conversation),
        "{seen:?}"
    );
    drop(peer);
}

/// A message is written once under the id the program knows it by, and the same message handed over again is not written again.
#[test]
fn a_message_is_written_once_and_not_again_when_handed_over_again() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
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

/// After a typed clear the conversation is a new one: what was handed over to the old one is not in it, and the same message handed over
/// again (the worker passes on what the old run left unanswered) is to be written, not taken as given already.
/// The body keeps its ledger across the clear (`take_over.rs::driving_of` reuses the body), so the second hand-over is answered without a
/// write. Not mended: whether the agent's reactor keeps a ledger at all is being designed.
#[test]
#[ignore = "the ledger outlives a typed clear (outside read, 4); not mended while the reactor's own ledger is being redesigned"]
fn a_message_handed_over_before_a_clear_is_written_again_in_the_new_conversation() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "check the tests")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m1"));
    // The clear comes before the turn was reported: m1 stands as written, and no turn has answered it.
    body.hand_over(wake("m1", "check the tests")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m1"));
}

/// The same words in two messages are two messages; the id, not the text, is the message.
#[test]
fn the_same_words_with_two_ids_are_two_messages() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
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
    let body = rig.wiring.body(WorkerAt::Pipes);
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
    let body = rig.wiring.body(WorkerAt::Pipes);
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
    let body = rig.wiring.body(WorkerAt::Terminal);
    assert_eq!(body.ways(), [Way::Wake, Way::Steer, Way::Urgent]);
    let pipes = rig.wiring.body(WorkerAt::Pipes);
    assert_eq!(
        pipes.ways(),
        [Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt]
    );
}

/// A steer that the turn did not answer is carried into the turn the program starts on it by itself: until that turn ends,
/// a wake is not taken (the program's own queue never holds it), and then it is, and it is written once.
#[test]
fn a_wake_waits_for_the_turn_the_program_starts_on_a_message_it_carried() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    rig.record.wait("the turn began", |s| !s.is_empty());
    body.hand_over(hand("m2", "two", Way::Steer)).unwrap();
    heard(&mut peer);
    // The turn ends having answered only m1: the program goes on with m2 by itself, and that turn is a turn that runs.
    result(&peer, &["m1"], "done");
    rig.record.wait("the turn ended", turns_ended(1));
    let refused = body.hand_over(wake("m3", "three")).unwrap_err();
    assert!(matches!(refused, NotGiven::NotTaken(_)), "{refused:?}");
    echo(&peer, "m2");
    result(&peer, &["m2"], "done");
    rig.record.wait("the carried turn ended", turns_ended(2));
    body.hand_over(wake("m3", "three")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m3"));
}

/// An interrupt cuts the turn and its message is the next turn; a wake handed over in between is the run's to hold back.
#[test]
fn a_wake_waits_for_the_turn_that_an_interrupt_begins() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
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
    let body = rig.wiring.body(WorkerAt::Pipes);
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
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    // The limit is last: an agent that reaches one that it does not wait out is ended, and takes no turn after.
    let cases: [(&str, Ends); 4] = [
        ("m1", Box::new(|p, id| result(p, &[id], "done"))),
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
        ("m2", Box::new(|p, _| failed(p, 429, "usage limit reached"))),
    ];
    for (n, (id, end)) in cases.iter().enumerate() {
        body.hand_over(wake(id, "x")).unwrap();
        heard(&mut peer);
        echo(&peer, id);
        end(&peer, id);
        rig.record.wait("the turn ended", turns_ended(n + 1));
    }
    // The limit is told after the turn's end: waited for, not assumed.
    rig.record.wait("the limit", |s| !limits_told(s).is_empty());
    let seen = rig.record.all();
    let ends = turn_ends(&seen);
    assert_eq!(
        ends,
        [
            (vec![mid("m1")], TurnEnd::Answered, "done".to_string()),
            (
                vec![mid("m3")],
                TurnEnd::Failed("engine_error".to_string()),
                "overloaded".to_string()
            ),
            (vec![mid("m4")], TurnEnd::Cut, "cut".to_string()),
            (
                vec![mid("m2")],
                TurnEnd::Limit,
                "usage limit reached".to_string()
            ),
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
        [[mid("m1")], [mid("m3")], [mid("m4")], [mid("m2")]]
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
        let body = rig.wiring.body(WorkerAt::Pipes);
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
fn an_exit_in_a_turn_that_nobody_asked_for_ends_no_turn_and_is_only_the_exit() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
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
            Seen::TurnEnded { .. } => "ended",
            Seen::AgentExited { .. } => "exit",
            Seen::AgentStarted { .. } => "up",
            _ => "other",
        })
        .collect();
    // The agent died in the turn: that is no end of it. Its messages stay unanswered, for the run's loss to give back.
    assert_eq!(kinds, ["up", "started", "exit"]);
}

/// A cut that the runner asked for (an interrupt or an urgent message to a turn that runs) is a cut even when the agent then dies:
/// the runner cannot tell the two apart, and what it asked for is what it says.
#[test]
fn an_exit_after_the_runner_asked_to_cut_the_turn_is_the_cut_it_asked_for() {
    for way in [Way::Interrupt, Way::Urgent] {
        let mut rig = Rig::new();
        let body = rig.wiring.body(WorkerAt::Pipes);
        rig.start(&body);
        let mut peer = rig.peer.take().unwrap();
        body.hand_over(wake("m1", "one")).unwrap();
        heard(&mut peer);
        echo(&peer, "m1");
        rig.record.wait("the turn began", |s| !s.is_empty());
        body.hand_over(hand("m2", "two", way)).unwrap();
        heard(&mut peer);
        peer.exit(Exit {
            code: None,
            signal: Some(9),
        });
        let seen = rig.record.wait("the exit", |s| {
            s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
        });
        assert!(
            seen.iter().any(|s| matches!(
                s,
                Seen::TurnEnded {
                    how: TurnEnd::Cut,
                    ..
                }
            )),
            "{way:?}: {seen:?}"
        );
    }
}

/// A turn that was cut as asked has ended: a death after it, in the turn that follows, is the agent's own.
#[test]
fn a_death_in_the_turn_after_a_cut_that_was_asked_for_is_the_agents_own() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    rig.record.wait("the turn began", |s| !s.is_empty());
    body.hand_over(hand("m2", "two", Way::Interrupt)).unwrap();
    heard(&mut peer);
    peer.say(
        &json!({"type":"result","subtype":"error_during_execution","is_error":true,
                "terminal_reason":"aborted_tools","session_id":"S1"})
        .to_string(),
    );
    rig.record.wait("the cut turn ended", turns_ended(1));
    echo(&peer, "m2");
    peer.exit(Exit {
        code: Some(1),
        signal: None,
    });
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    assert_eq!(
        turn_ends(&seen).len(),
        1,
        "only the cut that was asked for: {seen:?}"
    );
}

/// A stop that finds the start held before the agent is launched returns at once, and the start, let go, launches nothing.
#[test]
fn a_stop_does_not_wait_for_a_start_that_hangs_and_the_start_launches_nothing_after() {
    let home = TestDir::new("worker-runner-moments");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(START_BEFORE_LAUNCH.name()).unwrap();
    let rig = Rig::with(|p| p, Arc::new(moments.clone()));
    let body = Arc::new(rig.wiring.body(WorkerAt::Pipes));
    let starter = {
        let (body, order) = (
            Arc::clone(&body),
            order(rig.home.path(), WorkerAt::Pipes, "claude"),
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
        .start(order(rig.home.path(), WorkerAt::Pipes, "claude"))
        .is_err());
    assert_eq!(rig.launches.load(Ordering::SeqCst), 0);
}

/// A hand-over that is held before its write is cut by a stop: the stop returns with the agent and everything exited, and the
/// hand-over, let go, writes nothing and says it was certainly not given.
#[test]
fn a_stop_does_not_wait_for_a_hand_over_that_hangs() {
    let home = TestDir::new("worker-runner-moments");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(HAND_OVER_BEFORE_WRITE.name()).unwrap();
    let mut rig = Rig::with(|p| p, Arc::new(moments.clone()));
    let body = Arc::new(rig.wiring.body(WorkerAt::Pipes));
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

/// An agent that never says a word is ended all the same. Claude's stream says nothing before it is written to, so what is told is
/// that it runs, as soon as it does.
#[test]
fn a_stop_ends_an_agent_that_never_said_it_was_ready() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let ender = leaves_when_input_ends(rig.peer.take().unwrap());
    body.stop(Duration::from_secs(10));
    ender.join().unwrap();
    assert!(matches!(
        rig.record.all().as_slice(),
        [
            Seen::AgentStarted { .. },
            Seen::AgentExited { code: Some(0), .. }
        ]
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
    let body = rig.wiring.body(WorkerAt::Pipes);
    assert!(matches!(
        body.hand_over(wake("m1", "one")),
        Err(NotGiven::NotTaken(_))
    ));
}

/// One body starts one agent.
#[test]
fn a_body_starts_one_agent() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    assert!(body
        .start(order(rig.home.path(), WorkerAt::Pipes, "claude"))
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
    let body = rig.wiring.body(WorkerAt::Pipes);
    let mut refused = order(rig.home.path(), WorkerAt::Pipes, "claude");
    refused.role.place = worker_ports::Place::Container;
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
    let body = Arc::new(rig.wiring.body(WorkerAt::Pipes));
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
                Seen::AgentStarted { .. },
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
    let body = rig.wiring.body(WorkerAt::Pipes);
    let mut role = order(rig.home.path(), WorkerAt::Pipes, "claude").role;
    assert!(!body.prompts_off(&role));
    role.settings = Some(r#"{"defaultMode":"bypassPermissions"}"#.to_string());
    assert!(body.prompts_off(&role));
}

// ---- going on with a turn that was cut (RUN-FEED-001, WORKER-LOST) ----

const GO_ON: &str = "CLAUDE_CODE_RESUME_INTERRUPTED_TURN";
const WATCHDOG: &str = "CLAUDE_CODE_RETRY_WATCHDOG";

/// A child whose agent holds a cut turn is launched to go on with it, and waits out a usage limit unattended; one that holds
/// none is launched without the first, whatever its environment says, and with the second unless the environment set it.
#[test]
fn a_child_is_launched_to_go_on_only_with_a_turn_it_holds() {
    for (held, env_has, goes_on) in [
        (true, false, true),
        (false, true, false),
        (false, false, false),
    ] {
        let mut rig = Rig::new();
        if env_has {
            rig.wiring.env.insert(GO_ON.to_owned(), "1".to_owned());
        }
        let body = rig.wiring.body(WorkerAt::Pipes);
        let mut order = order(rig.home.path(), WorkerAt::Pipes, "claude");
        order.goes_on = held;
        body.start(order).unwrap();
        let env = rig.envs.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            env.get(GO_ON).map(String::as_str),
            goes_on.then_some("1"),
            "held {held}, in env {env_has}"
        );
        assert_eq!(
            env.get(WATCHDOG).map(String::as_str),
            Some("1"),
            "a child waits out a limit by itself"
        );
        drop(rig.peer.take());
        body.stop(Duration::from_millis(300));
    }
}

/// An ask may wait as long as ctxloom's setting says (`ask.wait`): an agent that is started with an ask time over claude's own limits is
/// told so, by the tool timeout and by the idle window, and one with the default time is told neither.
#[test]
fn an_agent_is_launched_to_wait_for_an_ask_as_long_as_the_setting_says() {
    for (wait, expected) in [(3600, Some("3660000")), (300, None), (0, None)] {
        let mut rig = Rig::new();
        let body = rig.wiring.body(WorkerAt::Pipes);
        let mut order = order(rig.home.path(), WorkerAt::Pipes, "claude");
        order.ask_wait = Duration::from_secs(wait);
        body.start(order).unwrap();
        let env = rig.envs.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            env.get("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT")
                .map(String::as_str),
            expected,
            "idle window, ask wait {wait}"
        );
        assert_eq!(
            env.get("MCP_TOOL_TIMEOUT").map(String::as_str),
            expected,
            "tool timeout, ask wait {wait}"
        );
        drop(rig.peer.take());
        body.stop(Duration::from_millis(300));
    }
}

/// The agent of a one-off request is launched without the variable that makes the program wait out a usage limit: not as a
/// default, and not when the person's own environment has it. It ends at the limit, and the request says so.
#[test]
fn the_agent_of_a_one_off_request_is_never_launched_to_wait_out_a_limit() {
    for env_has in [false, true] {
        let mut rig = Rig::new();
        if env_has {
            rig.wiring.env.insert(WATCHDOG.to_owned(), "1".to_owned());
        }
        let body = RunnerBody::one_off(rig.wiring.equipment());
        rig.start(&body);
        let env = rig.envs.lock().unwrap().last().cloned().unwrap();
        assert_eq!(env.get(WATCHDOG), None, "in env {env_has}");
        body.stop(Duration::from_millis(300));
    }
}

/// What the agent set itself stays: the watchdog is a default.
#[test]
fn a_watchdog_the_environment_set_is_left_as_it_is() {
    let mut rig = Rig::new();
    rig.wiring.env.insert(WATCHDOG.to_owned(), "0".to_owned());
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let env = rig.envs.lock().unwrap().last().cloned().unwrap();
    assert_eq!(env.get(WATCHDOG).map(String::as_str), Some("0"));
    body.stop(Duration::from_millis(300));
}

/// The agent goes on with the turn by itself: nothing is given to it for the message it holds, a wake waits for that turn like
/// for any, and the end of the turn (a result that names no message) answers the message.
#[test]
fn the_turn_that_an_agent_goes_on_with_answers_the_messages_it_holds() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    let mut start = order(rig.home.path(), WorkerAt::Pipes, "claude");
    start.goes_on = true;
    body.start(start).unwrap();
    // The conversation was found to hold them when the run handed them over: the agent has them, and the end of its turn answers them.
    body.holds_already(&mid("m1"));
    body.holds_already(&mid("m2"));
    let mut peer = rig.peer.take().unwrap();
    init(&peer);
    // Handed over again, as a second try of the hand-over may: it is held, not written.
    assert!(body.hand_over(wake("m1", "one")).is_ok());
    // A wake for a message that is new waits for the turn that goes on.
    assert!(matches!(
        body.hand_over(wake("m3", "three")).unwrap_err(),
        NotGiven::NotTaken(_)
    ));
    peer.say(
        &json!({"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"S1"})
            .to_string(),
    );
    let seen = rig
        .record
        .wait("the turn that went on ended", turns_ended(1));
    let ends = turn_ends(&seen);
    assert_eq!(
        ends,
        vec![(
            vec![mid("m1"), mid("m2")],
            TurnEnd::Answered,
            "done".to_owned()
        )]
    );
    body.hand_over(wake("m3", "three")).unwrap();
    assert_eq!(heard(&mut peer)["uuid"], uuid("m3"));
    echo(&peer, "m3");
    result(&peer, &["m3"], "three done");
    let seen = rig.record.wait("the next turn ended", turns_ended(2));
    assert_eq!(
        turn_ends(&seen)[1].0,
        vec![mid("m3")],
        "an ordinary turn again, and only its own message"
    );
    body.stop(Duration::from_millis(300));
}

// ---- a usage limit (RUN-LIMIT-001) ----

fn limit_notice(peer: &Peer, resets_at: Option<u64>) {
    let mut info = json!({"status":"rejected","rateLimitType":"seven_day"});
    if let Some(at) = resets_at {
        info["resetsAt"] = json!(at);
    }
    peer.say(
        &json!({"type":"rate_limit_event","rate_limit_info":info,"session_id":"S1"}).to_string(),
    );
}

fn limits_told(seen: &[Seen]) -> Vec<(Option<u64>, bool)> {
    seen.iter()
        .filter_map(|s| match s {
            Seen::LimitReached {
                until,
                waits_by_itself,
            } => Some((until.map(|t| t.since_epoch().as_secs()), *waits_by_itself)),
            _ => None,
        })
        .collect()
}

/// A program that waits out its limit (its adapter says so by the watchdog it was launched with) is told of the limit and
/// the time the program named, as one that waits; its process is not ended, and the turn that goes on answers.
#[test]
fn a_program_that_waits_out_its_limit_is_not_ended_and_the_limit_is_told_as_waited_out() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "x")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    limit_notice(&peer, Some(1_800_000_000));
    let seen = rig.record.wait("the limit", |s| !limits_told(s).is_empty());
    assert_eq!(limits_told(&seen), [(Some(1_800_000_000), true)]);
    result(&peer, &["m1"], "done");
    let seen = rig.record.wait("the turn ends", turns_ended(1));
    assert!(
        !seen.iter().any(|s| matches!(s, Seen::AgentExited { .. })),
        "it was left to go on: {seen:?}"
    );
    body.stop(Duration::from_millis(300));
}

/// A program that does not wait (the watchdog is off in its environment) is told of the limit as one that does not, with the
/// time of the notice that came before the turn's end, and is ended at the end of its turn: its exit follows.
#[test]
fn a_program_that_does_not_wait_is_ended_at_the_end_of_its_turn_at_the_limit() {
    let mut rig = Rig::new();
    rig.wiring.env.insert(WATCHDOG.to_owned(), "0".to_owned());
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "x")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    limit_notice(&peer, Some(1_800_000_000));
    failed(&peer, 429, "usage limit reached");
    let ender = leaves_when_input_ends(peer);
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    assert_eq!(
        limits_told(&seen),
        [(Some(1_800_000_000), false), (None, false)],
        "the notice names the time; the turn's end tells the limit again, with none"
    );
    let order: Vec<&str> = seen
        .iter()
        .filter_map(|s| match s {
            Seen::TurnEnded { .. } => Some("turn"),
            Seen::AgentExited { .. } => Some("exit"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["turn", "exit"]);
    ender.join().unwrap();
}

/// An agent that is cut is killed outright, with no request to end first, and its exit is told once, as a kill's.
#[test]
fn a_cut_kills_the_agent_and_asks_it_nothing() {
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let (piped, peer) = scripted_process();
    let mut piped = piped;
    piped.process = Arc::new(Dies {
        inner: Arc::clone(&piped.process),
        peer: std::sync::Mutex::new(Some(peer)),
        gate,
    });
    let rig = Rig::with(move |_| piped, common::no_moments());
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    body.cut();
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    assert!(
        matches!(
            seen.as_slice(),
            [
                Seen::AgentStarted { .. },
                Seen::AgentExited {
                    code: None,
                    signal: Some(9),
                    ..
                }
            ]
        ),
        "{seen:?}"
    );
}

/// RUN-FEED-004: a steer was given while the turn ran, and the program's result names only the first message: the program goes on with
/// a turn of its own for the steer, and the end tells so (`TurnGoesOn`, just before it). A result that names everything says nothing.
#[test]
fn a_turn_end_that_leaves_a_message_the_program_carried_says_that_a_turn_goes_on() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "x")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    body.hand_over(hand("m2", "y", Way::Steer)).unwrap();
    heard(&mut peer);
    result(&peer, &["m1"], "one");
    rig.record.wait("the first end", turns_ended(1));
    echo(&peer, "m2");
    result(&peer, &["m2"], "two");
    rig.record.wait("the second end", turns_ended(2));
    let told: Vec<String> = rig
        .record
        .all()
        .iter()
        .filter_map(|s| match s {
            Seen::TurnGoesOn => Some("goes on".to_owned()),
            Seen::TurnEnded { messages, .. } => Some(format!("ended {}", messages.len())),
            _ => None,
        })
        .collect();
    assert_eq!(told, ["goes on", "ended 1", "ended 1"]);
}

/// RUN-FEED-004: the turn of the first message ends before the call that hands the second one over has begun: the run decided on both
/// together, so the end says that a turn goes on for the second, which is then handed over and answered as any other.
#[test]
fn a_turn_that_ends_before_a_message_that_was_decided_with_it_is_begun_says_that_a_turn_goes_on() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.will_hand_over(&[
        worker_ports::MessageId::from("m1"),
        worker_ports::MessageId::from("m2"),
    ]);
    body.hand_over(hand("m1", "x", Way::Steer)).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    result(&peer, &["m1"], "one");
    rig.record.wait("the first end", turns_ended(1));
    body.hand_over(hand("m2", "y", Way::Steer)).unwrap();
    heard(&mut peer);
    echo(&peer, "m2");
    result(&peer, &["m2"], "two");
    rig.record.wait("the second end", turns_ended(2));
    let told: Vec<String> = rig
        .record
        .all()
        .iter()
        .filter_map(|s| match s {
            Seen::TurnGoesOn => Some("goes on".to_owned()),
            Seen::TurnEnded { messages, .. } => Some(format!("ended {}", messages.len())),
            _ => None,
        })
        .collect();
    assert_eq!(told, ["goes on", "ended 1", "ended 1"]);
}

/// What the run decided on and the call refuses is given up: no turn goes on for it.
#[test]
fn a_message_that_was_decided_on_and_refused_keeps_no_turn_going() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "x")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    body.will_hand_over(&[worker_ports::MessageId::from("m2")]);
    assert!(
        body.hand_over(wake("m2", "y")).is_err(),
        "a turn runs: a wake is refused"
    );
    result(&peer, &["m1"], "one");
    rig.record.wait("the end", turns_ended(1));
    assert!(
        !rig.record
            .all()
            .iter()
            .any(|s| matches!(s, Seen::TurnGoesOn)),
        "nothing is left to go on for"
    );
}

/// What the program writes in a turn is told as it comes, in order, before the turn's end, and a turn that writes nothing tells none.
#[test]
fn the_pieces_a_turn_writes_are_told_in_order_before_its_end() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "x")).unwrap();
    heard(&mut peer);
    echo(&peer, "m1");
    for piece in ["two of ", "the tests"] {
        peer.say(
            &json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,
                    "delta":{"type":"text_delta","text":piece}},"session_id":"S1","parent_tool_use_id":null})
            .to_string(),
        );
    }
    result(&peer, &["m1"], "two of the tests");
    rig.record.wait("the turn ended", turns_ended(1));
    let told: Vec<String> = rig
        .record
        .all()
        .iter()
        .filter_map(|s| match s {
            Seen::TurnStarted { .. } => Some("started".to_owned()),
            Seen::Wrote { text } => Some(format!("wrote {text}")),
            Seen::TurnEnded { .. } => Some("ended".to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(
        told,
        ["started", "wrote two of ", "wrote the tests", "ended"]
    );
}

/// Review of 28 December (the exit-at-once flake): an agent that is gone before it is identified did start. The start goes on, the watch
/// reads what the program said and its exit, and what stands as its start is no process's, so that a later run that finds the number
/// finds nobody (`Gone`) or another process (`Another`), never a living agent.
#[test]
fn an_agent_that_is_gone_before_it_is_identified_has_started_and_its_exit_is_read() {
    let mut rig = Rig::new();
    rig.wiring.ending = Arc::new(AlreadyGone);
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let peer = rig.peer.take().unwrap();
    init(&peer);
    rig.record.wait("the agent is ready", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentStarted { .. }))
    });
    peer.exit(Exit {
        code: Some(3),
        signal: None,
    });
    let seen = rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    let started = seen
        .iter()
        .find_map(|x| match x {
            Seen::AgentStarted { process, .. } => Some(process.clone()),
            _ => None,
        })
        .expect("told as started");
    assert_eq!(started.started, worker_ports::GONE_START);
    assert!(seen
        .iter()
        .any(|x| matches!(x, Seen::AgentExited { code: Some(3), .. })));
}

/// AGENT-TRUST-001: a start in a project that the person has not agreed to launches the program with its own switch, before every
/// other argument; one in a project that she has agreed to launches it without.
#[test]
fn a_project_that_is_not_trusted_starts_the_program_without_the_projects_own_settings() {
    for (trusted, switched) in [(false, true), (true, false)] {
        let mut rig = Rig::new();
        let body = rig.wiring.body(WorkerAt::Pipes);
        let mut asked = order(rig.home.path(), WorkerAt::Pipes, "claude");
        asked.trusted = trusted;
        body.start(asked).unwrap();
        let launched = rig.args.lock().unwrap().last().cloned().unwrap();
        let switch = ["--setting-sources".to_owned(), "user".to_owned()];
        assert_eq!(
            launched.starts_with(&switch),
            switched,
            "trusted {trusted}: {launched:?}"
        );
        // The switch is not twice there, and a trusted launch names no source at all.
        assert_eq!(
            launched
                .iter()
                .filter(|a| *a == "--setting-sources")
                .count(),
            usize::from(switched),
            "{launched:?}"
        );
        let ender = leaves_when_input_ends(rig.peer.take().unwrap());
        body.stop(Duration::from_secs(10));
        ender.join().unwrap();
    }
}
