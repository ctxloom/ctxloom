//! The runner's ports, faked for its tests: an engine that records what it
//! was asked, a link that records what was sent while it was up, and a clock
//! the test moves.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use run_ports::{ChildError, Exit, Launch, LaunchKind, Stdio, TurnCommand};

use crate::{
    Cause, Clock, Engine, Face, Fact, Grant, LaunchContext, Link, Message, Outage, Queued,
    RestartMode, RestartPolicy, Runner, Up,
};

/// What the engine was asked to do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Did {
    Start {
        launch: Box<Launch>,
        resume: Option<String>,
    },
    Tell(Message),
    CloseInput,
    Interrupt,
    Clear(String),
    End,
    Kill,
}

#[derive(Default)]
struct EngineState {
    did: Vec<Did>,
    refuse: Option<ChildError>,
    next_pid: u32,
    /// How it answers a message, by id; one not named is written.
    answers: BTreeMap<String, Result<Queued, String>>,
    /// The messages whose telling kills the runner (a panic) before the
    /// engine is asked anything.
    dies_on: BTreeSet<String>,
    /// The page each warning or withdrawal was given under, by message id.
    grants: BTreeMap<String, Cause>,
}

#[derive(Clone, Default)]
pub(crate) struct FakeEngine(Rc<RefCell<EngineState>>);

impl FakeEngine {
    pub(crate) fn did(&self) -> Vec<Did> {
        self.0.borrow().did.clone()
    }

    /// The starts it was asked for, each with what it resumed.
    pub(crate) fn starts(&self) -> Vec<Option<String>> {
        self.did()
            .into_iter()
            .filter_map(|did| match did {
                Did::Start { resume, .. } => Some(resume),
                _ => None,
            })
            .collect()
    }

    /// The messages it was told, by id.
    pub(crate) fn told(&self) -> Vec<String> {
        self.did()
            .into_iter()
            .filter_map(|did| match did {
                Did::Tell(message) => Some(message.id),
                _ => None,
            })
            .collect()
    }

    /// The page `id` was warned or withdrawn under; none for a message that
    /// was neither.
    pub(crate) fn grant_of(&self, id: &str) -> Option<Cause> {
        self.0.borrow().grants.get(id).cloned()
    }

    /// `message` told, as its answer says.
    fn answered(&self, message: &Message) -> Result<Queued, String> {
        let dies = self.0.borrow().dies_on.contains(&message.id);
        assert!(!dies, "the runner was killed before it told {}", message.id);
        let mut state = self.0.borrow_mut();
        state.did.push(Did::Tell(message.clone()));
        state
            .answers
            .get(&message.id)
            .cloned()
            .unwrap_or(Ok(Queued::Written))
    }

    /// The runner is killed when it comes to tell message `id`: nothing is
    /// told, and whatever it had already sent up is all that is left.
    pub(crate) fn die_on(&self, id: &str) {
        self.0.borrow_mut().dies_on.insert(id.to_string());
    }

    /// Answer message `id` with `answer` from now on.
    pub(crate) fn answer(&self, id: &str, answer: Result<Queued, String>) {
        self.0.borrow_mut().answers.insert(id.to_string(), answer);
    }

    pub(crate) fn refuse_to_start(&self, error: ChildError) {
        self.0.borrow_mut().refuse = Some(error);
    }
}

impl Engine for FakeEngine {
    fn start(&mut self, launch: &Launch, resume: Option<&str>) -> Result<u32, ChildError> {
        let mut state = self.0.borrow_mut();
        state.did.push(Did::Start {
            launch: Box::new(launch.clone()),
            resume: resume.map(str::to_string),
        });
        if let Some(error) = state.refuse.clone() {
            return Err(error);
        }
        state.next_pid += 1;
        Ok(4000 + state.next_pid)
    }

    fn tell(&mut self, _: &Cause, message: &Message) -> Result<Queued, String> {
        self.answered(message)
    }

    fn warn(&mut self, grant: &Cause, message: &Message) -> Result<Queued, String> {
        self.0
            .borrow_mut()
            .grants
            .insert(message.id.clone(), grant.clone());
        self.answered(message)
    }

    fn withdraw(&mut self, grant: &Cause, message: &Message) -> Result<Queued, String> {
        self.0
            .borrow_mut()
            .grants
            .insert(message.id.clone(), grant.clone());
        self.answered(message)
    }

    fn close_input(&mut self) {
        self.0.borrow_mut().did.push(Did::CloseInput);
    }

    fn interrupt(&mut self, _: &Cause) {
        self.0.borrow_mut().did.push(Did::Interrupt);
    }

    fn clear(&mut self, clear_id: &str, _: &Cause) {
        self.0
            .borrow_mut()
            .did
            .push(Did::Clear(clear_id.to_string()));
    }

    fn end(&mut self) {
        self.0.borrow_mut().did.push(Did::End);
    }

    fn kill(&mut self) {
        self.0.borrow_mut().did.push(Did::Kill);
    }
}

#[derive(Clone, Default)]
pub(crate) struct FakeLink(Rc<RefCell<Vec<Up>>>);

impl FakeLink {
    pub(crate) fn sent(&self) -> Vec<Up> {
        self.0.borrow().clone()
    }

    /// The facts sent, without the flush markers.
    pub(crate) fn facts(&self) -> Vec<Fact> {
        self.sent()
            .into_iter()
            .filter_map(|up| match up {
                Up::Fact(fact) => Some(fact),
                Up::Flushed => None,
            })
            .collect()
    }

    pub(crate) fn forget(&self) {
        self.0.borrow_mut().clear();
    }
}

impl Link for FakeLink {
    fn send(&mut self, up: Up) {
        self.0.borrow_mut().push(up);
    }
}

#[derive(Clone, Default)]
pub(crate) struct FakeClock(Rc<Cell<Duration>>);

impl FakeClock {
    pub(crate) fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

/// A runner over the fakes, and the fakes' handles.
pub(crate) struct Rig {
    pub runner: Runner<FakeEngine, FakeLink, FakeClock>,
    pub engine: FakeEngine,
    pub link: FakeLink,
    pub clock: FakeClock,
}

impl Rig {
    pub(crate) fn new(context: LaunchContext) -> Rig {
        Rig::restarted(context, Vec::new())
    }

    /// A runner started again over the facts its outbox still holds.
    pub(crate) fn restarted(context: LaunchContext, outbox: Vec<Fact>) -> Rig {
        let (engine, link, clock) = (
            FakeEngine::default(),
            FakeLink::default(),
            FakeClock::default(),
        );
        let mut runner = Runner::new(context, engine.clone(), link.clone(), clock.clone(), outbox);
        runner.grant_warning(grant(1));
        Rig {
            runner,
            engine,
            link,
            clock,
        }
    }

    /// Move the clock by `by`, and let the runner see it.
    pub(crate) fn wait(&mut self, by: Duration) {
        self.clock.advance(by);
        self.runner.tick();
    }
}

/// The page of the grant the daemon recorded at attach number `attach`.
pub(crate) fn grant(attach: u64) -> Cause {
    Cause {
        stream: "runs/r".to_string(),
        sequence: attach,
    }
}

pub(crate) fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A driven child's launch.
pub(crate) fn launch() -> Launch {
    let command = TurnCommand {
        program: "claude".to_string(),
        args: vec!["--input-format".to_string(), "stream-json".to_string()],
        env: BTreeMap::from([("HOME".to_string(), "/sessions/one".to_string())]),
        stdin: Vec::new(),
        cwd: Some("/project".to_string()),
    };
    let mut launch = Launch::new(LaunchKind::Child, "claude", Stdio::StreamJson, command);
    launch.session_home = "/sessions/one".to_string();
    launch
}

/// A driven child's context: restarts on a crash, at most 3 in 10 minutes,
/// backoff 1 s doubling to 30 s (decision D13); notice after 30 s, grace 5
/// minutes.
pub(crate) fn driven() -> LaunchContext {
    LaunchContext {
        launch: launch(),
        face: Face::Driven,
        one_turn: false,
        grant: Grant::default(),
        restart: RestartPolicy {
            mode: RestartMode::OnCrash,
            max: 3,
            window: secs(600),
            backoff_first: secs(1),
            backoff_max: secs(30),
        },
        outage: Outage {
            notice_after: secs(30),
            grace: secs(300),
        },
        resume_note: "/sessions/one/ctxloom-resume.md".to_string(),
        expected_session: None,
    }
}

pub(crate) fn granting(tools: &[&str], denied_native: &[&str]) -> Grant {
    Grant {
        tools: Some(tools.iter().map(|t| t.to_string()).collect::<BTreeSet<_>>()),
        denied_native: denied_native.iter().map(|t| t.to_string()).collect(),
    }
}

pub(crate) fn crashed() -> Exit {
    Exit {
        code: Some(1),
        signal: None,
    }
}

pub(crate) fn quit() -> Exit {
    Exit {
        code: Some(0),
        signal: None,
    }
}
