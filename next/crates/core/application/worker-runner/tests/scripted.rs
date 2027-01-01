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
use worker_runner::{RunnerBody, HAND_OVER_BEFORE_WRITE, START_BEFORE_LAUNCH};
use worker_test_support::TestMoments;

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
        common::started(body, order(self.home.path(), WorkerAt::Pipes, "claude")).unwrap();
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
        worker: worker(),
        text: text.to_string(),
        way,
    }
}

fn uuid(id: &str) -> String {
    worker_rules::program_id(worker().as_str(), id)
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

fn turn_ends(seen: &[Seen]) -> Vec<(Vec<String>, TurnEnd, String)> {
    seen.iter()
        .filter_map(|s| match s {
            Seen::TurnEnded {
                names, how, text, ..
            } => Some((names.clone(), how.clone(), text.clone())),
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

/// The lines that the limit's notice is, as the program says it.
fn limit_notice(peer: &Peer, resets_at: Option<u64>) {
    let mut info = json!({"status": "rejected", "rateLimitType": "five_hour"});
    if let Some(at) = resets_at {
        info["resetsAt"] = json!(at);
    }
    peer.say(
        &json!({"type":"rate_limit_event","rate_limit_info":info,"session_id":"S1"}).to_string(),
    );
}

fn limits_told(seen: &[Seen]) -> Vec<Option<u64>> {
    seen.iter()
        .filter_map(|s| match s {
            Seen::LimitReached { until } => Some(until.map(|at| at.since_epoch().as_secs())),
            _ => None,
        })
        .collect()
}

/// Claude's stream says nothing, not even `init`, before it is first written to, so the agent is told as started when its process
/// runs, in the conversation the run started it in; its own `init` later tells no second start, only the turn.
#[test]
fn the_agent_is_told_as_started_when_it_runs_in_the_conversation_the_run_gave_it_and_init_is_a_turn(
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
        empty: false,
    }] = seen.as_slice()
    else {
        panic!("{seen:?}")
    };
    assert_eq!(*process, rig.ending.process);
    body.hand_over(wake("m1", "check the tests"))
        .wait()
        .unwrap();
    let line = heard(&mut peer);
    assert_eq!(line["message"]["content"], "check the tests");
    init(&peer);
    echo(&peer, "m1");
    let seen = rig.record.wait("the turn began", |s| s.len() >= 3);
    assert!(
        matches!(seen.as_slice(), [
            Seen::AgentStarted { conversation: c, .. },
            Seen::TurnStarted { names, joins: false, .. },
            Seen::TurnStarted { names: echoed, joins: true, .. },
        ] if c == conversation && names.is_empty() && *echoed == [uuid("m1")]),
        "{seen:?}"
    );
    drop(peer);
}

/// A text is written under the id the program knows the message by, with the priority of its way: a wake waits for its own turn, a steer
/// joins the turn that runs, an urgent message ends it at its next point. The body writes what it is told and keeps no note of it: the
/// same message handed over again is written again, and the program recognises a repeat by the id.
#[test]
fn a_text_is_written_under_its_id_in_the_given_way_and_again_when_it_is_handed_over_again() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    for (way, priority) in [
        (Way::Wake, "later"),
        (Way::Steer, "next"),
        (Way::Urgent, "now"),
        (Way::Interrupt, "now"),
    ] {
        body.hand_over(hand("m1", "words", way)).wait().unwrap();
        let line = heard(&mut peer);
        assert_eq!(line["uuid"], uuid("m1"));
        assert_eq!(line["priority"], priority);
        assert_eq!(line["message"]["content"], "words");
    }
    drop(peer);
}

/// Texts and interrupts are written in the order in which they were begun, each call returning before its write is done.
#[test]
fn an_interrupt_is_one_write_in_its_place_among_the_texts() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    let first = body.hand_over(wake("m1", "one"));
    let cut = body.interrupt();
    let second = body.hand_over(hand("m2", "two", Way::Interrupt));
    for written in [first, cut, second] {
        written.wait().unwrap();
    }
    let lines = [heard(&mut peer), heard(&mut peer), heard(&mut peer)];
    assert_eq!(lines[0]["uuid"], uuid("m1"));
    assert_eq!(lines[1]["type"], "control_request");
    assert_eq!(lines[1]["request"]["subtype"], "interrupt");
    assert_eq!(lines[2]["uuid"], uuid("m2"));
    drop(peer);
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

/// A write that failed, perhaps after part of it, is not "certainly not given": it may be given, and the body does not decide more.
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
    let first = body.hand_over(wake("m1", "one")).wait().unwrap_err();
    assert!(matches!(first, NotGiven::MaybeGiven(_)), "{first:?}");
}

/// What the program says is told as it is, with the names it gave: a turn begins with the ids it names, an echo joins, a result ends
/// it for the ids it names, and an end is told apart (answered, failed, cut, or ended by the provider's limit). Nothing is asked of the
/// body about whether a turn runs.
#[test]
fn what_the_program_says_of_a_turn_is_told_as_it_is() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let peer = rig.peer.take().unwrap();
    peer.say(
        &json!({"type":"system","subtype":"init","session_id":"S1","user_message_uuids":[uuid("m1"),uuid("m2")]})
            .to_string(),
    );
    echo(&peer, "m3");
    result(&peer, &["m1", "m2"], "done");
    failed(&peer, 500, "overloaded");
    peer.say(
        &json!({"type":"result","subtype":"error_during_execution","is_error":true,
                "terminal_reason":"aborted_streaming","result":"cut","session_id":"S1"})
        .to_string(),
    );
    failed(&peer, 429, "usage limit reached");
    let seen = rig.record.wait("the turns ended", turns_ended(4));
    assert_eq!(
        turn_ends(&seen),
        [
            (
                vec![uuid("m1"), uuid("m2")],
                TurnEnd::Answered,
                "done".to_string()
            ),
            (
                vec![],
                TurnEnd::Failed("engine_error".to_string()),
                "overloaded".to_string()
            ),
            (vec![], TurnEnd::Cut, "cut".to_string()),
            (vec![], TurnEnd::Limit, "usage limit reached".to_string()),
        ]
    );
    let started: Vec<_> = seen
        .iter()
        .filter_map(|s| match s {
            Seen::TurnStarted { names, joins, .. } => Some((names.clone(), *joins)),
            _ => None,
        })
        .collect();
    assert_eq!(
        started,
        [
            (vec![uuid("m1"), uuid("m2")], false),
            (vec![uuid("m3")], true)
        ]
    );
}

/// A turn that was cut by an error of execution is told so: the run, which knows whether a cut was asked, judges.
#[test]
fn an_error_of_execution_is_told_for_the_run_to_judge() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let peer = rig.peer.take().unwrap();
    peer.say(
        &json!({"type":"result","subtype":"error_during_execution","is_error":true,"result":"stopped","session_id":"S1"})
            .to_string(),
    );
    let seen = rig.record.wait("the turn ended", turns_ended(1));
    assert!(
        seen.iter().any(|s| matches!(
            s,
            Seen::TurnEnded {
                during_execution: true,
                ..
            }
        )),
        "{seen:?}"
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
        rig.record.wait("the agent is ready", |s| s.len() >= 2);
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

/// An exit in the middle of a turn is only the exit: no end of the turn is told for it, the run records the cut when it ends.
#[test]
fn an_exit_in_a_turn_tells_no_end_of_the_turn() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let mut peer = rig.peer.take().unwrap();
    body.hand_over(wake("m1", "one")).wait().unwrap();
    heard(&mut peer);
    init(&peer);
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
    assert_eq!(kinds, ["up", "started", "exit"]);
}

/// A line that is no JSON, or says nothing of a turn, says nothing, and the next is read.
#[test]
fn a_line_that_says_nothing_is_passed_over() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let peer = rig.peer.take().unwrap();
    peer.say("not json at all");
    peer.say(&json!({"type":"system","subtype":"hook_response"}).to_string());
    result(&peer, &["m1"], "done");
    let seen = rig.record.wait("the turn ended", turns_ended(1));
    assert_eq!(turn_ends(&seen).len(), 1, "{seen:?}");
}

/// A hand-over that is held before its write is a write that hangs, which a stop does not wait for: the process is ended when the grace
/// is over (a kill makes a process exit and its pipes close), and the hand-over, let go, comes back not given.
#[test]
fn a_stop_does_not_wait_for_a_hand_over_that_hangs() {
    let home = TestDir::new("worker-runner-moments");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(HAND_OVER_BEFORE_WRITE.name()).unwrap();
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let (mut piped, peer) = scripted_process();
    piped.process = Arc::new(Dies {
        inner: Arc::clone(&piped.process),
        peer: std::sync::Mutex::new(Some(peer)),
        gate,
    });
    let rig = Rig::with(move |_| piped, Arc::new(moments.clone()));
    let body = Arc::new(rig.wiring.body(WorkerAt::Pipes));
    rig.start(&body);
    let written = body.hand_over(wake("m1", "one"));
    moments.wait_held(HAND_OVER_BEFORE_WRITE.name(), 1).unwrap();
    body.stop(Duration::from_millis(300));
    assert_eq!(rig.record.exits().len(), 1);
    moments.release(HAND_OVER_BEFORE_WRITE.name()).unwrap();
    let answer = written.wait();
    assert!(
        matches!(
            answer,
            Err(NotGiven::NotTaken(_)) | Err(NotGiven::MaybeGiven(_))
        ),
        "{answer:?}"
    );
}

/// A start that is under way is a handle, and holds nobody: `start` returns at once, and a stop that comes while the birth is held is
/// done within its time; the agent that appears after it is ended by the start itself, and the exit is told once.
#[test]
fn a_stop_ends_a_birth_that_is_under_way_within_its_time_and_the_agent_that_appears_after_is_ended()
{
    let home = TestDir::new("worker-runner-moments");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold(START_BEFORE_LAUNCH.name()).unwrap();
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let (mut piped, peer) = scripted_process();
    piped.process = Arc::new(Dies {
        inner: Arc::clone(&piped.process),
        peer: std::sync::Mutex::new(Some(peer)),
        gate,
    });
    let rig = Rig::with(move |_| piped, Arc::new(moments.clone()));
    let body = Arc::new(rig.wiring.body(WorkerAt::Pipes));
    let (begun, returned) = mpsc::channel();
    {
        let (body, order) = (
            Arc::clone(&body),
            order(rig.home.path(), WorkerAt::Pipes, "claude"),
        );
        std::thread::spawn(move || {
            let _ = begun.send(body.start(order));
        });
    }
    returned
        .recv_timeout(BACKSTOP)
        .expect("a start that is held does not hold its caller")
        .unwrap();
    moments.wait_held(START_BEFORE_LAUNCH.name(), 1).unwrap();
    let (done, stopped) = mpsc::channel();
    {
        let body = Arc::clone(&body);
        std::thread::spawn(move || {
            body.stop(Duration::from_millis(300));
            let _ = done.send(());
        });
    }
    stopped
        .recv_timeout(BACKSTOP)
        .expect("the stop came back within its time while the birth was held");
    assert_eq!(rig.launches.load(Ordering::SeqCst), 0);
    moments.release(START_BEFORE_LAUNCH.name()).unwrap();
    // The agent that appears after the stop is ended, and told once.
    rig.record.wait("the exit", |s| {
        s.iter().any(|x| matches!(x, Seen::AgentExited { .. }))
    });
    assert_eq!(rig.launches.load(Ordering::SeqCst), 1);
    assert_eq!(rig.record.exits().len(), 1);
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
    // What is stopped takes nothing more: its input is closed.
    assert!(matches!(
        body.hand_over(wake("m1", "one")).wait(),
        Err(NotGiven::NotTaken(_))
    ));
}

/// A body that has no agent takes nothing: certainly not given.
#[test]
fn a_hand_over_before_the_start_is_certainly_not_given() {
    let rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    assert!(matches!(
        body.hand_over(wake("m1", "one")).wait(),
        Err(NotGiven::NotTaken(_))
    ));
    assert!(matches!(
        body.interrupt().wait(),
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

/// A role that needs a container is refused here, and nothing is launched: the last line, after the refusal that admission makes. Such a
/// role may have its prompts off with no leave (it is allowed only because it is in a container), so a start of it on the host would
/// run it without any of the asks that the host's setting guards.
#[test]
fn a_container_is_refused_with_its_reason_even_when_its_prompts_are_off() {
    let rig = Rig::new();
    for at in [WorkerAt::Pipes, WorkerAt::Terminal] {
        let body = rig.wiring.body(at);
        let mut refused = order(rig.home.path(), at, "claude");
        refused.role.place = worker_ports::Place::Container;
        refused.role.settings = Some(r#"{"defaultMode":"bypassPermissions"}"#.to_owned());
        let why = body.start(refused).expect_err("refused").to_string();
        assert!(why.contains("needs a container"), "{why}");
    }
    assert_eq!(rig.launches.load(Ordering::SeqCst), 0);
    // Each of the two bodies told its refusal to the record once.
    assert!(matches!(
        rig.record.all().as_slice(),
        [Seen::CouldNotStart { .. }, Seen::CouldNotStart { .. }]
    ));
}

/// The body of a one-off request is the one that starts a role that needs a container: the launcher it is given puts the agent there.
/// What it does not refuse is what a person's own worker and a child still do, in the test above.
#[test]
fn a_one_off_request_is_not_refused_for_its_container() {
    let rig = Rig::new();
    let body = rig.wiring.one_off_body();
    let mut container = order(rig.home.path(), WorkerAt::Pipes, "claude");
    container.role.place = worker_ports::Place::Container;
    if let Err(why) = body.start(container) {
        assert!(!why.to_string().contains("needs a container"), "{why}");
    }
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

/// A hand-over that hangs inside the program's own write does not hold a stop: the stop kills the process when the grace has passed, the
/// exit is told once, and the hand-over comes back as "perhaps given".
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
    let written = body.hand_over(wake("m1", "one"));
    hung.recv_timeout(BACKSTOP).expect("the write began");
    body.stop(Duration::from_millis(300));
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
                    signal: Some(9 | 15),
                    ..
                }
            ]
        ),
        "{seen:?}"
    );
    let answer = written.wait();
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

/// A child whose agent is to go on with a cut turn is launched so, and waits out a usage limit unattended; one that is not is launched
/// without the first, whatever its environment says, and with the second unless the environment set it.
#[test]
fn a_child_is_launched_to_go_on_only_when_the_order_says_so() {
    for (goes_on, env_has, variable) in [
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
        order.goes_on = goes_on;
        common::started(&body, order).unwrap();
        let env = rig.envs.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            env.get(GO_ON).map(String::as_str),
            variable.then_some("1"),
            "goes on {goes_on}, in env {env_has}"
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
        common::started(&body, order).unwrap();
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

/// A notice of a limit that was rejected is told with its time, and a program that waits it out is not ended by the body: what comes of
/// it is the run's, by the end of the turn.
#[test]
fn a_limit_notice_is_told_with_its_time_and_nobody_is_ended_for_it() {
    let mut rig = Rig::new();
    let body = rig.wiring.body(WorkerAt::Pipes);
    rig.start(&body);
    let peer = rig.peer.take().unwrap();
    limit_notice(&peer, Some(1_800_000_000));
    limit_notice(&peer, None);
    let seen = rig.record.wait("the limit", |s| limits_told(s).len() == 2);
    assert_eq!(limits_told(&seen), [Some(1_800_000_000), None]);
    result(&peer, &["m1"], "done");
    let seen = rig.record.wait("the turn ends", turns_ended(1));
    assert!(
        !seen.iter().any(|s| matches!(s, Seen::AgentExited { .. })),
        "it was left to go on: {seen:?}"
    );
    body.stop(Duration::from_millis(300));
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
        common::started(&body, asked).unwrap();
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
