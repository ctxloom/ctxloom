//! One agent, driven over the ports of `engine-ports`: the `AgentBody` that the runner's reactors call.
//!
//! **Concurrency.** `start`, `hand_over` and `stop` run beside each other. The state is one mutex that is held only to look
//! and to change a field, never across a call that can wait (a write to the agent, a hold at a named moment, the record's
//! telling) and never across a wait for the agent: a stop that finds a hand-over hanging in the program's write does not
//! wait for it. The one call made under the lock is the spawn of the process, so that a stop never misses a process that
//! is being born; a spawn is not a call that hangs.
//!
//! **A stop** ends what it finds within the grace it is given, in total: the program's own end gets half of it (the turn
//! asked to stop, the input closed, a wait for the program to leave, and the program's tree asked to stop), and when the
//! agent has not exited when the whole grace is over the tree is killed. The adapter's end may take twice the grace it is
//! given (it waits for the exit, then waits again for the tree), so it is given half. Once the agent has exited, its tree
//! is killed all the same: what it started does not end with it. A start that is held while a stop comes launches
//! nothing once it is let go.
//!
//! **A hand-over** gives a message at most once in a run. Of the answers, `Ok` says the program has it; `NotTaken` says
//! certainly not; `MaybeGiven` says the message may have reached it, and the caller must not give it as new. A message
//! the program is known to hold in its own queue (`Queued::Held`) is `MaybeGiven`: it will be written later, which the
//! body never decides. The body hands a wake over only when no turn runs, so the order is the run's and not Claude's: a turn
//! runs when the agent said one began and has not said it ended, or a message was handed over and no turn has answered it
//! (see [`crate::ledger`]: what two threads write there cannot be undone by the other's late bookkeeping).
//!
//! **A record that refuses or hangs.** What the record refuses is kept whole in [`Trouble::Record`]. The agent's exit is
//! noted and the stop told of it before the record is, so a record that hangs does not hold a stop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use agent_feed_port::{
    AgentFeed, ChildMessage, Gate, MessageDelivery, Queued, Queueing, Recorded, Unsent,
};
use engine_ports::{
    ChildControl, ChildEngine, ChildError, ChildObservation, ChildPermissions, ChildSpec,
    EngineSettings, Exit, FailureClass, Launch, LaunchFailure, LaunchKind, Limits, PipedProcess,
    ProcessControl, ProjectSwitch, RunnerLauncher, Running, Stdio, TurnCommand, TurnOutcome,
    TurnRequest,
};
use worker_ports::{
    AgentBody, At, CannotEnd, ConversationId, HandOver, MaybeGiven, MessageId, Moment, NotGiven,
    NotTaken, Place, Process, RecordError, Role, Seen, StartError, StartOrder, TurnEnd, Way,
    WorkerAt, WorkerName,
};

use crate::equipment::{Equipment, Surrounded};
use crate::ledger::Ledger;
use crate::ways::ways_of;

/// Reached before the agent is launched, after the start was begun: a test holds the start here.
pub const START_BEFORE_LAUNCH: Moment = Moment::new("start-before-launch");
/// Reached by a hand-over before it writes to the agent.
pub const HAND_OVER_BEFORE_WRITE: Moment = Moment::new("hand-over-before-write");
/// Reached by a hand-over after the write, before it answers.
pub const HAND_OVER_AFTER_WRITE: Moment = Moment::new("hand-over-after-write");

/// How long a deliberate kill is waited for. A process that is not gone by then is reported.
const KILL_WAIT: Duration = Duration::from_secs(5);

/// What the body could not do and could not say through a call's answer: a record that refused what it was told, and an agent
/// that would not end. Drained by [`RunnerBody::trouble`].
///
/// [inferred] A fact the record refused is kept whole, so that the caller learns which one (an agent's exit among them) and
/// can tell it again or note it as lost; the body does not retry it. A record that hangs is not heard of here: a stop does
/// not wait for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The record refused `seen`: it is not recorded.
    Record {
        seen: Seen,
        error: RecordError,
    },
    CannotEnd(CannotEnd),
}

/// Whose what: one live agent.
#[derive(Clone)]
struct Live {
    process: Process,
    feed: Arc<dyn AgentFeed>,
    control: Option<Arc<dyn ChildControl>>,
    tree: Option<Arc<dyn ProcessControl>>,
}

#[derive(Default)]
struct State {
    worker: Option<WorkerName>,
    starting: bool,
    stopping: bool,
    live: Option<Live>,
    /// The process is over, by what the program's process said.
    exited: bool,
    exit_told: bool,
    /// The record has answered the telling of the exit, whatever it said.
    exit_answered: bool,
    /// A terminal agent's start was told: a session that starts again (a clear, a compaction) is not a new agent.
    started_told: bool,
    /// The messages handed over and the agent's turns.
    ledger: Ledger,
    /// The runner asked to cut the turn that runs (an interrupt or an urgent message): until a turn ends, an exit is the cut that was
    /// asked for. [inferred] A death that falls between the ask and the agent's answer cannot be told from the cut, and is taken for it.
    cut_asked: bool,
    /// The program of this agent waits out a usage limit by itself: its adapter's word, from the launch.
    waits_out: bool,
}

/// How long an agent that reached a usage limit and does not wait it out has to end before its process tree is killed.
/// [inferred] The turn is over and answered nothing, so the grace is short.
const LIMIT_GRACE: Duration = Duration::from_secs(5);

struct Shared {
    eq: Equipment,
    at: WorkerAt,
    /// The program is let wait out a usage limit by itself (a child). A one-off request is not: it ends at the limit.
    waits_out_limit: bool,
    /// This body serves the request of a one-off, whose agent may run in a container.
    one_off: bool,
    state: Mutex<State>,
    changed: Condvar,
    trouble: Mutex<Vec<Trouble>>,
    troubled: Condvar,
    /// Whoever serves a run that goes on after a typed clear: it takes the clear, and the record is told nothing of it.
    clear_sink: std::sync::OnceLock<ClearSink>,
}

/// What is told when the person types a clear: the program's new conversation, and the process of the agent that goes on in it.
pub type ClearSink = Arc<dyn Fn(ConversationId, Process) + Send + Sync>;

/// One agent of one run, on this machine.
pub struct RunnerBody {
    shared: Arc<Shared>,
}

impl RunnerBody {
    /// A body for an agent that sits at `at`: a terminal, or pipes.
    pub fn new(equipment: Equipment, at: WorkerAt) -> RunnerBody {
        Self::with_waiting(equipment, at, true, false)
    }

    /// A body for the agent of a one-off request: nothing is set that makes the program wait out a usage limit, so that the
    /// limit ends its turn and the request says so.
    pub fn one_off(equipment: Equipment) -> RunnerBody {
        Self::with_waiting(equipment, WorkerAt::Pipes, false, true)
    }

    fn with_waiting(
        equipment: Equipment,
        at: WorkerAt,
        waits_out_limit: bool,
        one_off: bool,
    ) -> RunnerBody {
        RunnerBody {
            shared: Arc::new(Shared {
                eq: equipment,
                at,
                waits_out_limit,
                one_off,
                state: Mutex::new(State::default()),
                changed: Condvar::new(),
                trouble: Mutex::new(Vec::new()),
                troubled: Condvar::new(),
                clear_sink: std::sync::OnceLock::new(),
            }),
        }
    }

    /// A clear that the person types is given to `sink`, with the process of the agent, and the record is told nothing of it: the run that
    /// takes over begins in that process. Set once.
    pub fn when_cleared(&self, sink: ClearSink) {
        let _ = self.shared.clear_sink.set(sink);
    }

    /// What a terminal agent's hooks said of it: that it is up, that a turn began, that it ended. On a terminal this is all the run
    /// learns of its agent's turns (a child's come from its stream, and what its hooks say is no news). A hook names no message:
    /// a prompt takes the oldest message that no turn has. A hook that comes while the agent is being launched waits for the
    /// launch to be done, which holds the state.
    pub fn observe(&self, observation: ChildObservation) {
        let shared = &self.shared;
        if shared.at != WorkerAt::Terminal {
            return;
        }
        match observation {
            ChildObservation::Started { native_id } => {
                let process = {
                    let mut state = shared.state();
                    match (&state.live, state.started_told) {
                        (Some(live), false) => {
                            let process = live.process.clone();
                            state.started_told = true;
                            process
                        }
                        _ => return,
                    }
                };
                shared.tell(Seen::AgentStarted {
                    conversation: ConversationId::from(native_id),
                    process,
                });
            }
            // On a terminal the ids a prompt names are those of the messages' tags, not the program's own (a hook knows none).
            ChildObservation::TurnStarted { message_ids } => {
                let ids: Vec<MessageId> = message_ids.into_iter().map(MessageId::from).collect();
                let (first, messages) = shared.state().ledger.prompted(&ids);
                if first {
                    shared.tell(Seen::TurnStarted { messages });
                }
            }
            ChildObservation::TurnEnded { outcome, .. } => {
                let messages = shared.state().ledger.stopped();
                for seen in turn_ended(messages, outcome, false) {
                    shared.tell(seen);
                }
            }
            // A clear that the person typed: the same agent goes on in a new conversation, which the record has to know, since a resume
            // after it must take that one.
            ChildObservation::Cleared {
                native_id: Some(native_id),
            } => {
                let process = shared
                    .state()
                    .live
                    .as_ref()
                    .map(|live| live.process.clone());
                if let Some(process) = process {
                    let conversation = ConversationId::from(native_id);
                    match shared.clear_sink.get() {
                        Some(sink) => sink(conversation, process),
                        None => shared.tell(Seen::AgentStarted {
                            conversation,
                            process,
                        }),
                    }
                }
            }
            ChildObservation::InterruptAnswered { .. }
            | ChildObservation::Said { .. }
            | ChildObservation::Cleared { .. }
            | ChildObservation::LimitReached { .. }
            | ChildObservation::Exited { .. } => {}
        }
    }

    /// Ends the agent as a crash would: its process tree is killed outright, with no word to the program first, so that its
    /// conversation is left as a cut turn is, and the end is told as an exit that nobody asked for (not as a stop's, whose turn is
    /// done), so that the next agent goes on with the turn. For a run that is ended in a turn, as an upgrade
    /// does it; a stop is [`AgentBody::stop`], which asks the program to end first.
    pub fn cut(&self) {
        let shared = &self.shared;
        // Not `stopping`: a stop is a cut on purpose, whose turn is answered and is not given again, and this end is the crash's.
        let live = shared.state().live.clone();
        let Some(live) = live else { return };
        match shared.at {
            WorkerAt::Pipes => {
                if let Some(tree) = &live.tree {
                    if let Err(error) = tree.kill() {
                        shared.note(Trouble::CannotEnd(CannotEnd {
                            pid: live.process.pid,
                            ext_err_txt: error.to_string(),
                        }));
                    }
                }
                if !shared.wait_exit(KILL_WAIT) {
                    shared.note(Trouble::CannotEnd(CannotEnd {
                        pid: live.process.pid,
                        ext_err_txt: "the process did not exit after it was killed".to_string(),
                    }));
                }
            }
            // Through the host, by number and start, with no time for the program to answer: what it started goes with it.
            WorkerAt::Terminal => stop_terminal(shared, &live, Duration::ZERO),
        }
        shared.wait_answered(KILL_WAIT);
    }

    /// What could not be said through an answer, taken: a record that refused a fact, an agent that would not end.
    pub fn trouble(&self) -> Vec<Trouble> {
        std::mem::take(&mut *lock_of(&self.shared.trouble))
    }

    /// [`RunnerBody::trouble`], waiting up to `within` for there to be some: a fact that the record refused is noted by the
    /// thread that told it, which may be later than the call that caused it returned (a stop does not wait for the record).
    pub fn await_trouble(&self, within: Duration) -> Vec<Trouble> {
        self.await_trouble_until(within, &AtomicBool::new(false))
    }

    /// [`RunnerBody::await_trouble`], which also ends as soon as `done` is set and [`RunnerBody::wake_trouble`] is called.
    pub fn await_trouble_until(&self, within: Duration, done: &AtomicBool) -> Vec<Trouble> {
        let held = lock_of(&self.shared.trouble);
        let (mut held, _) = self
            .shared
            .troubled
            .wait_timeout_while(held, within, |t| {
                t.is_empty() && !done.load(Ordering::SeqCst)
            })
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *held)
    }

    /// Wakes whoever waits for troubles, to look at its flag. The lock is taken first: a waiter is either already waiting, and is
    /// woken, or has not yet looked at its flag, and sees it.
    pub fn wake_trouble(&self) {
        let _held = lock_of(&self.shared.trouble);
        self.shared.troubled.notify_all();
    }
}

fn lock_of<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The id the program knows a message by: a function of the worker and the id, the same in the next run of the worker (the
/// program takes an id that is a UUID, and the person's `--id m1` is not one).
pub fn program_id(worker: &WorkerName, message: &MessageId) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        format!("ctxloom-next:{worker}:{message}").as_bytes(),
    )
    .to_string()
}

/// The conversation that a new run of a program that does not name its own session is started in: a function of the run, so that a
/// start that was lost before its agent had any word has the same one again (the program has made no conversation of it yet).
fn session_of(run: &worker_ports::RunId) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        format!("ctxloom-next:session:{run}").as_bytes(),
    )
    .to_string()
}

/// Whether a turn runs, for the one question of whether a message that cuts it cuts something. On a pipe the body knows: the agent's own
/// turn, or a message given and not answered. On a terminal only the hooks say: a steer that Claude read inside a running tool may have
/// no hook, and its message stays written for good, so a written message is no turn there; an urgent on an idle terminal asks no cut.
fn a_turn_runs(at: WorkerAt, ledger: &Ledger) -> bool {
    match at {
        WorkerAt::Pipes => ledger.turn_runs(),
        WorkerAt::Terminal => ledger.agent_turn(),
    }
}

fn delivery_of(way: Way) -> MessageDelivery {
    match way {
        Way::Wake => MessageDelivery::Wake,
        Way::Steer => MessageDelivery::Steer,
        Way::Urgent => MessageDelivery::Urgent,
        Way::Interrupt => MessageDelivery::Interrupt,
    }
}

/// A launcher that hands the process on and keeps its handle, so that a stop can end the tree whatever the program's
/// own control is doing.
struct Capturing<'a> {
    inner: &'a dyn RunnerLauncher,
    taken: Mutex<Option<Arc<dyn ProcessControl>>>,
}

impl RunnerLauncher for Capturing<'_> {
    fn launch(
        &self,
        command: &TurnCommand,
        limits: &Limits,
    ) -> Result<Box<dyn Running>, LaunchFailure> {
        self.inner.launch(command, limits)
    }

    fn launch_terminal(&self, command: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        self.inner.launch_terminal(command)
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, engine_ports::ProgramNotFound> {
        self.inner.find_program(command)
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        let piped = self.inner.launch_piped(command)?;
        *lock_of(&self.taken) = Some(Arc::clone(&piped.process));
        Ok(piped)
    }
}

/// Why a start did not take the place for a start.
enum Refused {
    /// Another start is in flight or an agent runs: nothing is told.
    Taken(StartError),
    /// The run is being stopped, and no start runs: told as a start that did not happen.
    Stopping(StartError),
}

/// What is needed to launch, made before the lock is taken.
struct Plan {
    launch: Launch,
    spec: ChildSpec,
    made: Surrounded,
    worker: WorkerName,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        lock_of(&self.state)
    }

    /// Tells the record, from this thread. A refusal by the record is kept for [`RunnerBody::trouble`].
    fn tell(&self, seen: Seen) {
        if let Err(error) = self.eq.runtime.block_on(self.eq.record.tell(seen.clone())) {
            self.note(Trouble::Record { seen, error });
        }
    }

    /// Takes the one place for a start: this call is the start that is in flight until it fails or its agent is live.
    fn begin_start(&self) -> Result<(), Refused> {
        let mut state = self.state();
        if state.starting || state.live.is_some() {
            return Err(Refused::Taken(StartError::new(
                "this body started an agent already",
            )));
        }
        if state.stopping {
            return Err(Refused::Stopping(StartError::new(
                "the run is being stopped",
            )));
        }
        state.starting = true;
        Ok(())
    }

    fn note(&self, trouble: Trouble) {
        lock_of(&self.trouble).push(trouble);
        self.troubled.notify_all();
    }

    fn check(&self, order: &StartOrder) -> Result<(), StartError> {
        if order.at != self.at {
            return Err(StartError::new(
                "the order is for a worker of another kind than this body serves",
            ));
        }
        // Only the request of a one-off is started in a container so far: one's own worker and a child come after it. The launcher that
        // such a body is given puts the agent there.
        if order.role.place == Place::Container && !self.one_off {
            return Err(StartError::new(
                "the role needs a container, which this body does not start",
            ));
        }
        Ok(())
    }

    /// Makes what the host makes, and builds what is launched. Nothing here launches.
    fn plan(&self, order: &StartOrder) -> Result<Plan, StartError> {
        let made = self.eq.surroundings.make(order)?;
        let home = made.home.display().to_string();
        let context_path = made.context_path.display().to_string();
        let mut settings = EngineSettings {
            command: order.role.program.clone(),
            ..EngineSettings::default()
        };
        // An ask may wait as long as ctxloom's setting says: the program is told, so that it does not give up its call before.
        if !order.ask_wait.is_zero() {
            settings.approval_timeout = order.ask_wait;
        }
        let cwd = Some(order.directory.display().to_string());
        let resume = order.resume.as_ref().map(ToString::to_string);
        let spec = ChildSpec {
            home: home.clone(),
            context_path: context_path.clone(),
            env: self.eq.env.vars().clone(),
            user_home: None,
            cwd: cwd.clone(),
            model: order.role.model.clone(),
            effort: order.role.effort.clone(),
            settings: settings.clone(),
            resume: resume.clone(),
            // A program whose stream is silent until it is written to is told the conversation it starts in: that is known from the
            // start, and not from its stream.
            session_id: (resume.is_none() && self.eq.program.silent_until_written())
                .then(|| session_of(&order.run)),
            permissions: ChildPermissions::Refuse,
        };
        let engine = self.eq.program.name().to_string();
        // A project that the person has not agreed to has no say over what the program runs (AGENT-TRUST-001): its own switch leaves
        // the project's settings out, at every start of a worker (a first one, a resume, after a clear, after a crash), and a program
        // that has none is refused rather than started with the project's files in force.
        let switch = ProjectSwitch::needed(&*self.eq.program, order.trusted)
            .map_err(|e| StartError::new(e.to_string()))?;
        let launch = match order.at {
            WorkerAt::Pipes => {
                let program = match (order.role.place, &self.eq.in_box) {
                    (Place::Container, Some(in_box)) => in_box,
                    _ => &self.eq.program,
                };
                let mut command = program
                    .command(&spec)
                    .map_err(|e| StartError::new(e.to_string()))?;
                if let Some(switch) = &switch {
                    switch.apply(&mut command);
                }
                Launch::new(
                    LaunchKind::Child,
                    &engine,
                    ChildEngine::stdio(&*self.eq.program),
                    command,
                )
            }
            WorkerAt::Terminal => {
                let request = TurnRequest {
                    prompt: String::new(),
                    home,
                    context_path,
                    resume,
                    env: self.eq.env.vars().clone(),
                    user_home: None,
                    cwd,
                    model: order.role.model.clone(),
                    effort: order.role.effort.clone(),
                    settings,
                    approval_prompt: false,
                };
                let mut command = self
                    .eq
                    .program
                    .drive_interactive(&request)
                    .map_err(|e| StartError::new(e.to_string()))?;
                if let Some(switch) = &switch {
                    switch.apply(&mut command);
                }
                Launch::new(LaunchKind::Terminal, &engine, Stdio::Inherit, command)
            }
        };
        let mut launch = launch;
        launch.env.extend(made.agent_env.clone());
        // What the role names of the environment comes in over what the adapter passed, and never over a name that ctxloom sets
        // itself: what differs from the caller's own, that is, the adapter's and the host's. What is left out is said, by name.
        if !made.role_env.is_empty() {
            let owned = engine_ports::owned_names(self.eq.env.vars(), &launch.env, &[]);
            let told = made
                .role_env
                .apply(self.eq.env.vars(), &mut launch.env, &owned);
            for line in crate::role_env::said(&told) {
                // A line that cannot be written (a reader that has gone) is dropped: no telling ends or blocks a start.
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr(),
                    format_args!("note: {line}\n"),
                );
            }
        }
        self.apply_go_on(&mut launch, order);
        // The program as the launcher finds it, on the command's own PATH.
        launch.program = self
            .eq
            .launcher
            .find_program(&launch.command())
            .map_err(|e| StartError::new(e.to_string()))?;
        Ok(Plan {
            launch,
            spec,
            made,
            worker: order.worker.clone(),
        })
    }

    /// What the program's adapter says to its launch: go on with the turn that was cut (by itself), or not; and, for a child,
    /// wait out a usage limit unattended. Never after a cut on purpose: then the variable is taken out.
    fn apply_go_on(&self, launch: &mut Launch, order: &StartOrder) {
        let go_on = order.at == WorkerAt::Pipes && !order.continues.is_empty();
        let variables = self.eq.conversations.launch_variables(go_on);
        for name in variables.unset {
            launch.env.remove(&name);
        }
        for (name, value) in variables.set {
            launch.env.insert(name, value);
        }
        if order.at == WorkerAt::Pipes {
            for (name, value) in variables.defaults {
                if !self.waits_out_limit {
                    // Not even what the person's own environment says: a one-off request does not wait.
                    launch.env.remove(&name);
                    continue;
                }
                // What the runner's own environment says of it stays (the adapter passes on only the names it allows).
                let own = self.eq.env.vars().get(&name).cloned();
                launch
                    .env
                    .entry(name)
                    .or_insert_with(|| own.unwrap_or(value));
            }
        }
    }

    /// Launches, with the state locked from before the spawn to after the agent is in it.
    fn launch(self: &Arc<Self>, plan: Plan) -> Result<(), StartError> {
        let mut state = self.state();
        if state.stopping {
            return Err(StartError::new(
                "the run was stopped before its agent was launched",
            ));
        }
        state.worker = Some(plan.worker.clone());
        state.waits_out = self.eq.conversations.waits_out_limit(&plan.launch.env);
        match self.at {
            WorkerAt::Pipes => self.launch_pipes(&mut state, &plan),
            WorkerAt::Terminal => self.launch_terminal(&mut state, plan),
        }
    }

    fn launch_pipes(self: &Arc<Self>, state: &mut State, plan: &Plan) -> Result<(), StartError> {
        let capturing = Capturing {
            inner: &*self.eq.launcher,
            taken: Mutex::new(None),
        };
        let started = self
            .eq
            .program
            .start(&plan.spec, &plan.launch, &capturing)
            .map_err(|e: ChildError| StartError::new(e.to_string()))?;
        let tree = lock_of(&capturing.taken).take();
        let control: Arc<dyn ChildControl> = Arc::from(started.control);
        let process = match self.eq.ending.identify(control.pid()) {
            Ok(process) => process,
            // Gone already (it exited, and was reaped by the program's own wait, before it was looked at): it did start. The watch reads
            // what the program said and its exit; the run ends as exited with its code. The start that stands is no process's.
            Err(error) if error.gone => gone_process(error.pid),
            Err(error) => {
                // Launched and not known: it must not run on, unseen.
                if let Some(tree) = &tree {
                    let _ = tree.kill();
                }
                return Err(StartError::new(error.to_string()));
            }
        };
        let feed: Arc<dyn AgentFeed> = control.clone();
        state.live = Some(Live {
            process: process.clone(),
            feed,
            control: Some(control),
            tree,
        });
        let shared = Arc::clone(self);
        let observations = started.observations;
        // The conversation it was started in, when the program does not name its own.
        let known = self
            .eq
            .program
            .silent_until_written()
            .then(|| {
                plan.spec
                    .resume
                    .clone()
                    .or_else(|| plan.spec.session_id.clone())
            })
            .flatten();
        spawn_thread("worker-runner-watch", move || {
            if let Some(native_id) = known {
                shared.started(native_id, &process);
            }
            shared.watch(&shared, observations, &process);
        })
    }

    fn launch_terminal(
        self: &Arc<Self>,
        state: &mut State,
        mut plan: Plan,
    ) -> Result<(), StartError> {
        let feed = self
            .eq
            .wake
            .prepare(&mut plan.launch, &plan.made.rendezvous)
            .ok_or_else(|| StartError::new("the program has no way to be fed in its terminal"))?;
        let running = self
            .eq
            .launcher
            .start(&plan.launch, &Limits::new(Duration::MAX))
            .map_err(|failure| StartError::new(failure.detail))?;
        let process = match self.eq.ending.identify(running.pid()) {
            Ok(process) => process,
            // Gone already: the watch below waits for it and tells its exit.
            Err(error) if error.gone => gone_process(error.pid),
            Err(error) => {
                // Launched and not known: it must not run on, unseen (review 10). It is ended by its number, which this runner holds as
                // its parent, and reaped on a thread of its own; the start says why it failed, and a process that could not be ended
                // is said too.
                let mut why = error.to_string();
                if let Err(cannot) = self.eq.ending.end_started(running.pid()) {
                    why = format!("{why}; and it could not be ended: {cannot}");
                }
                let _ = spawn_thread("worker-runner-reap", move || drop(running.finish()));
                return Err(StartError::new(why));
            }
        };
        state.live = Some(Live {
            process,
            feed,
            control: None,
            tree: None,
        });
        let shared = Arc::clone(self);
        spawn_thread("worker-runner-watch", move || shared.wait_terminal(running))
    }

    /// The agent has started, once: told when the run knows its conversation (a program that is silent until it is first written
    /// to cannot be waited for), and not again when the program says it.
    fn started(&self, native_id: String, process: &Process) {
        if std::mem::replace(&mut self.state().started_told, true) {
            return;
        }
        self.tell(Seen::AgentStarted {
            conversation: ConversationId::from(native_id),
            process: process.clone(),
        });
    }

    /// Reads what the program says, in order, until its process is over.
    fn watch(
        &self,
        this: &Arc<Shared>,
        observations: Box<dyn Iterator<Item = ChildObservation> + Send>,
        process: &Process,
    ) {
        for observation in observations {
            match observation {
                ChildObservation::Started { native_id } => self.started(native_id, process),
                ChildObservation::TurnStarted { message_ids } => {
                    let messages = {
                        let mut state = self.state();
                        state.ledger.turn_began();
                        state.ledger.names_of(&message_ids)
                    };
                    self.tell(Seen::TurnStarted { messages });
                }
                ChildObservation::Said { text } => self.tell(Seen::Wrote { text }),
                ChildObservation::TurnEnded {
                    message_ids,
                    outcome,
                } => {
                    let dead = matches!(outcome, TurnOutcome::Cut { exited: true, .. });
                    let messages = {
                        let mut state = self.state();
                        let asked = std::mem::take(&mut state.cut_asked) || state.stopping;
                        if dead && !asked {
                            // The agent died in its turn and nobody asked it to: that is no end of the turn. Its messages stay given and
                            // unanswered, and the exit that follows is what the worker is told, so that they are given back.
                            continue;
                        }
                        let named = state.ledger.turn_ended(&message_ids);
                        // What the program carried into its next turn (written, and not named by this end) is in a turn that goes on:
                        // the run is told so, since only the program knows.
                        (named, state.ledger.turn_goes_on())
                    };
                    let (messages, goes_on) = messages;
                    if goes_on {
                        self.tell(Seen::TurnGoesOn);
                    }
                    let seen = turn_ended(messages, outcome, true);
                    let at_limit = seen.iter().any(|s| matches!(s, Seen::LimitReached { .. }));
                    for seen in seen {
                        self.tell(seen);
                    }
                    if at_limit {
                        self.end_at_limit(this);
                    }
                }
                ChildObservation::LimitReached { resets_at } => {
                    let waits_by_itself = self.state().waits_out;
                    self.tell(Seen::LimitReached {
                        until: resets_at.map(|s| At::from_unix(Duration::from_secs(s))),
                        waits_by_itself,
                    });
                }
                ChildObservation::InterruptAnswered { .. } | ChildObservation::Cleared { .. } => {}
                ChildObservation::Exited { exit, detail } => self.exited(exit, detail),
            }
        }
        // The stream is over; whether the process told its exit is for `exited`, which says it once.
        self.state().exited = true;
        self.changed.notify_all();
    }

    /// A program that does not wait out its limit ended its turn at it: its run ends here, with the limit as the cause (the exit
    /// that follows is told as it, since the limit was told before it). On a thread of its own, since this is the stream's.
    fn end_at_limit(&self, this: &Arc<Shared>) {
        let live = {
            let state = self.state();
            if state.stopping {
                return;
            }
            state.live.clone()
        };
        let Some(live) = live else { return };
        let shared = Arc::clone(this);
        // Its failure to start is the kill's to make good: the exit is awaited by the watcher, whatever this does.
        let _ = spawn_thread("worker-runner-limit", move || {
            stop_pipes(&shared, &live, LIMIT_GRACE);
        });
    }

    fn wait_terminal(&self, running: Box<dyn Running>) {
        match running.finish() {
            Ok(output) => self.exited(output.exit, String::new()),
            Err(failure) => self.exited(
                Exit {
                    code: None,
                    signal: None,
                },
                failure.detail,
            ),
        }
    }

    /// The process is over: told once, from the process alone. A stop that waits for the exit is told of it before the record
    /// is, so that a record that hangs does not hold the stop.
    fn exited(&self, exit: Exit, detail: String) {
        let first = {
            let mut state = self.state();
            state.exited = true;
            state.ledger.exited();
            !std::mem::replace(&mut state.exit_told, true)
        };
        self.changed.notify_all();
        if first {
            self.tell(Seen::AgentExited {
                code: exit.code,
                signal: exit.signal,
                detail,
            });
            self.state().exit_answered = true;
            self.changed.notify_all();
        }
    }

    /// Waits until the record has answered that the process is over, or `within` has passed: whoever stopped the agent may
    /// end this program next, and an end that is not on record then is lost. A record that hangs holds nobody longer.
    fn wait_answered(&self, within: Duration) {
        let state = self.state();
        drop(
            self.changed
                .wait_timeout_while(state, within, |s| s.exited && !s.exit_answered)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// Waits until the process is over, or `within` has passed.
    fn wait_exit(&self, within: Duration) -> bool {
        let state = self.state();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, within, |s| !s.exited)
            .unwrap_or_else(PoisonError::into_inner);
        state.exited
    }
}

/// A process of ours that was gone before it was identified: told by its number, with a start that no process has.
fn gone_process(pid: u32) -> Process {
    Process {
        pid,
        started: worker_ports::GONE_START.to_owned(),
        place: String::new(),
    }
}

/// What a turn's end says: Claude's answer, a cut that was meant, a failure, or the provider's limit.
///
/// `ends_run`: the agent is a child on pipes, whose limit is told at the turn's end when its stream did not tell it before. On a
/// terminal the program is left to itself: the turn is told as the limit's, and nothing else.
fn turn_ended(messages: Vec<MessageId>, outcome: TurnOutcome, ends_run: bool) -> Vec<Seen> {
    let (how, text, limit) = match outcome {
        TurnOutcome::Answered { answer, .. } => (TurnEnd::Answered, answer, false),
        TurnOutcome::Cut { output, .. } => (TurnEnd::Cut, output, false),
        TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            detail,
            ..
        } => (TurnEnd::Limit, detail, true),
        TurnOutcome::Failed { class, detail, .. } => {
            (TurnEnd::Failed(class.name().to_string()), detail, false)
        }
    };
    let mut seen = vec![Seen::TurnEnded {
        messages,
        how,
        text,
    }];
    if limit && ends_run {
        // When it lifts is told by the stream's own notice before this, which the run keeps; here it is only known that it came.
        seen.push(Seen::LimitReached {
            until: None,
            waits_by_itself: false,
        });
    }
    seen
}

/// A thread of the body's own: the program's port is synchronous, and what it says is read where it blocks.
fn spawn_thread(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), StartError> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(work)
        .map(drop)
        .map_err(|e| StartError::new(format!("a thread could not be started: {e}")))
}

impl AgentBody for RunnerBody {
    fn ways(&self) -> &'static [Way] {
        match self.shared.at {
            WorkerAt::Pipes => ways_of(ChildEngine::deliveries(&*self.shared.eq.program)),
            WorkerAt::Terminal => ways_of(self.shared.eq.wake.deliveries()),
        }
    }

    fn prompts_off(&self, role: &Role) -> bool {
        (self.shared.eq.prompts_off)(role.settings.as_deref())
    }

    fn start(&self, order: StartOrder) -> Result<(), StartError> {
        let shared = &self.shared;
        // A start that finds another's agent, or another start in flight, is refused and changes nothing: it does not let a
        // third start in, and it tells nothing of a run that did start.
        if let Err(refused) = shared.begin_start() {
            return match refused {
                Refused::Taken(error) => Err(error),
                Refused::Stopping(error) => {
                    shared.tell(Seen::CouldNotStart {
                        why: error.why.clone(),
                    });
                    Err(error)
                }
            };
        }
        let result = (|| {
            shared.check(&order)?;
            shared.eq.moments.reached(START_BEFORE_LAUNCH);
            // The moments of this worker's own: the agent is about to be given its guidance with its launch.
            for what in ["agent-receives-guidance", "before-launch"] {
                shared
                    .eq
                    .moments
                    .reached(Moment::of_worker(order.worker.as_str(), what));
            }
            if shared.state().stopping {
                return Err(StartError::new(
                    "the run was stopped before its agent was launched",
                ));
            }
            let plan = shared.plan(&order)?;
            {
                // What the agent holds is noted before it is launched: whatever it says of those messages finds them.
                let mut state = shared.state();
                for message in &order.continues {
                    state
                        .ledger
                        .took(&program_id(&order.worker, message), message);
                }
            }
            shared.launch(plan)
        })();
        if let Err(error) = &result {
            shared.state().starting = false;
            shared.tell(Seen::CouldNotStart {
                why: error.why.clone(),
            });
        }
        result
    }

    fn ready_for_hand_over(&self) {
        // A runner that is held here lets nothing be handed over: nothing is decided either, so what is posted meanwhile waits
        // in the run and goes by urgency.
        self.reach_held();
    }

    fn will_hand_over(&self, messages: &[MessageId]) {
        let mut state = self.shared.state();
        let worker = state.worker.clone().unwrap_or_else(|| WorkerName::from(""));
        for message in messages {
            state.ledger.decide(&program_id(&worker, message), message);
        }
    }

    fn hand_over(&self, given: HandOver) -> Result<(), NotGiven> {
        let shared = &self.shared;
        let not_taken = |why: &str| NotGiven::NotTaken(NotTaken::new(why));
        // A runner that is held here lets nothing be handed over.
        let worker = self.reach_held();
        let (live, uuid) = {
            let mut state = shared.state();
            let own = state.worker.clone().unwrap_or_else(|| WorkerName::from(""));
            let uuid = program_id(&own, &given.message);
            // What the run decided on and this call does not begin is given up at once, whatever the reason: a turn that ends
            // would go on for it for ever, and nothing else forgets it.
            let Some(live) = state.live.clone() else {
                state.ledger.forget(&uuid);
                return Err(not_taken("no agent runs"));
            };
            if state.stopping || state.exited {
                state.ledger.forget(&uuid);
                return Err(not_taken("the run is ending"));
            }
            if let Some(answer) = state.ledger.answer(&uuid) {
                return answer;
            }
            if !self.ways().contains(&given.way) {
                state.ledger.forget(&uuid);
                return Err(not_taken(
                    "the program does not take the message in that way",
                ));
            }
            if shared.at == WorkerAt::Pipes && given.way == Way::Wake && state.ledger.turn_runs() {
                state.ledger.forget(&uuid);
                return Err(not_taken(
                    "a turn runs: a wake is handed over when it has ended",
                ));
            }
            if matches!(given.way, Way::Interrupt | Way::Urgent)
                && a_turn_runs(shared.at, &state.ledger)
            {
                state.cut_asked = true;
            }
            state.ledger.begin(&uuid, &given.message);
            (live, uuid)
        };
        shared.eq.moments.reached(HAND_OVER_BEFORE_WRITE);
        for what in ["handover-recorded", "agent-receives-message"] {
            shared
                .eq
                .moments
                .reached(Moment::of_worker(worker.as_str(), what));
        }
        if shared.state().stopping {
            self.forget(&uuid);
            return Err(not_taken(
                "the run was stopped before the message was written",
            ));
        }
        let answer = shared.write(&live, &uuid, &given);
        shared.eq.moments.reached(HAND_OVER_AFTER_WRITE);
        shared
            .eq
            .moments
            .reached(Moment::of_worker(worker.as_str(), "handover-made"));
        self.settle(&uuid, &given, answer)
    }

    fn stop(&self, grace: Duration) {
        let shared = &self.shared;
        let live = {
            let mut state = shared.state();
            state.stopping = true;
            state.live.clone()
        };
        let Some(live) = live else { return };
        match shared.at {
            WorkerAt::Pipes => stop_pipes(shared, &live, grace),
            WorkerAt::Terminal => stop_terminal(shared, &live, grace),
        }
        shared.wait_answered(grace.min(KILL_WAIT));
    }
}

impl Shared {
    /// The write itself, with no lock held.
    fn write(&self, live: &Live, uuid: &str, given: &HandOver) -> Written {
        let Some(recorded) = Recorded::applied(Gate::TurnQueued, true) else {
            return Written::NotTaken("no right to feed was minted".to_string());
        };
        match self.at {
            WorkerAt::Pipes => {
                let message = ChildMessage::new(uuid, given.text.clone());
                match live.feed.send(
                    recorded,
                    &Queueing::default(),
                    message,
                    delivery_of(given.way),
                ) {
                    Ok(Queued::Written | Queued::Already | Queued::Interrupting) => Written::Given,
                    Ok(Queued::Held) => Written::Maybe(
                        "the program holds it in a queue of its own and writes it after its turn".to_string(),
                    ),
                    Err(Unsent { error, .. }) => match error {
                        agent_feed_port::FeedError::Io { ext_err_txt } => Written::Maybe(format!(
                            "the write to the program failed, perhaps after part of it: {ext_err_txt}"
                        )),
                        other => Written::NotTaken(other.to_string()),
                    },
                }
            }
            WorkerAt::Terminal => {
                match live
                    .feed
                    .post_wake(recorded, delivery_of(given.way), &given.text)
                {
                    Ok(()) => match live.feed.unconfirmed().first() {
                        None => Written::Given,
                        Some(post) => Written::Maybe(post.to_string()),
                    },
                    Err(refused) => Written::Refused(refused),
                }
            }
        }
    }
}

/// What the write said, before it is told to anyone.
enum Written {
    /// The program has it (an interrupt's too: its turn begins after the cut one's end).
    Given,
    Maybe(String),
    NotTaken(String),
    /// Nothing was written because the program takes nothing now.
    Refused(String),
}

impl RunnerBody {
    /// The moment of this worker's own where a held runner waits; the worker's name, for what follows.
    fn reach_held(&self) -> WorkerName {
        let worker = self
            .shared
            .state()
            .worker
            .clone()
            .unwrap_or_else(|| WorkerName::from(""));
        self.shared
            .eq
            .moments
            .reached(Moment::of_worker(worker.as_str(), "held"));
        worker
    }

    fn forget(&self, uuid: &str) {
        let mut state = self.shared.state();
        // A cut that was asked for and certainly not written was not asked.
        state.cut_asked = false;
        state.ledger.forget(uuid);
    }

    fn settle(&self, uuid: &str, given: &HandOver, answer: Written) -> Result<(), NotGiven> {
        let shared = &self.shared;
        match answer {
            Written::Given => {
                shared.state().ledger.written(uuid);
                Ok(())
            }
            Written::Maybe(why) => {
                shared.state().ledger.maybe(uuid, why.clone());
                Err(NotGiven::MaybeGiven(MaybeGiven::new(why)))
            }
            Written::NotTaken(why) => {
                self.forget(uuid);
                Err(NotGiven::NotTaken(NotTaken::new(why)))
            }
            Written::Refused(why) => {
                self.forget(uuid);
                shared.tell(Seen::MessageRefused {
                    message: given.message.clone(),
                    why: why.clone(),
                });
                Err(NotGiven::NotTaken(NotTaken::new(why)))
            }
        }
    }
}

/// Ends an agent on pipes: its own end with half the grace in a thread of its own (it can wait on a hand-over that hangs in
/// the program's write), the exit awaited for the whole grace, and then the tree is killed whatever the program did.
fn stop_pipes(shared: &Arc<Shared>, live: &Live, grace: Duration) {
    if let Some(control) = &live.control {
        let control = Arc::clone(control);
        let half = grace / 2;
        // Its result is the exit, which the watcher tells; a failure of the end is the kill's to make good.
        let _ = spawn_thread("worker-runner-end", move || {
            let _ = control.end(half, None);
        });
    }
    let over = shared.wait_exit(grace);
    if let Some(tree) = &live.tree {
        // The tree goes all the same: what the agent started does not end with it. Idempotent.
        let killed = tree.kill();
        if let Err(error) = killed {
            shared.note(Trouble::CannotEnd(CannotEnd {
                pid: live.process.pid,
                ext_err_txt: error.to_string(),
            }));
        }
    }
    if !over && !shared.wait_exit(KILL_WAIT) {
        shared.note(Trouble::CannotEnd(CannotEnd {
            pid: live.process.pid,
            ext_err_txt: "the process did not exit after it was killed".to_string(),
        }));
    }
}

/// Ends an agent on a terminal: through the host, by number and start, with what it started.
fn stop_terminal(shared: &Arc<Shared>, live: &Live, grace: Duration) {
    if let Err(error) = shared.eq.ending.end(&live.process, grace) {
        shared.note(Trouble::CannotEnd(error));
        return;
    }
    shared.wait_exit(KILL_WAIT);
}

#[cfg(test)]
#[path = "body.test.rs"]
mod tests;
