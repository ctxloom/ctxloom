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
//! body never decides. The body hands a wake over only when no turn runs, so the order is the run's and not Claude's.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use agent_feed_port::{
    AgentFeed, ChildMessage, Gate, MessageDelivery, Queued, Queueing, Recorded, Unsent,
};
use engine_ports::{
    ChildControl, ChildError, ChildObservation, ChildPermissions, ChildSpec, EngineSettings, Exit,
    FailureClass, Launch, LaunchFailure, LaunchKind, Limits, PipedProcess, ProcessControl,
    RunnerLauncher, Running, Stdio, TurnCommand, TurnOutcome, TurnRequest,
};
use seat_ports::{
    AgentBody, CannotEnd, ConversationId, HandOver, MaybeGiven, MessageId, Moment, NotGiven,
    NotTaken, Place, Process, RecordError, Role, SeatName, SeatedAt, Seen, StartError, StartOrder,
    TurnEnd, Way,
};

use crate::equipment::{Equipment, Made};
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Record(RecordError),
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

/// What became of one message that was handed over.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Handed {
    /// A call is writing it now.
    Giving,
    Given,
    Maybe(String),
}

#[derive(Default)]
struct State {
    seat: Option<SeatName>,
    starting: bool,
    stopping: bool,
    live: Option<Live>,
    /// The process is over, by what the program's process said.
    exited: bool,
    exit_told: bool,
    /// A turn is, or is about to be, in the program.
    turn_running: bool,
    /// Messages written as an interrupt: their turns have not begun yet.
    interrupts_pending: u32,
    handed: BTreeMap<String, Handed>,
    names: BTreeMap<String, MessageId>,
}

struct Shared {
    eq: Equipment,
    at: SeatedAt,
    state: Mutex<State>,
    changed: Condvar,
    trouble: Mutex<Vec<Trouble>>,
}

/// One agent of one run, on this machine.
pub struct RunnerBody {
    shared: Arc<Shared>,
}

impl RunnerBody {
    /// A body for an agent that sits at `at`: a terminal, or pipes.
    pub fn new(equipment: Equipment, at: SeatedAt) -> RunnerBody {
        RunnerBody {
            shared: Arc::new(Shared {
                eq: equipment,
                at,
                state: Mutex::new(State::default()),
                changed: Condvar::new(),
                trouble: Mutex::new(Vec::new()),
            }),
        }
    }

    /// What could not be said through an answer, taken: a record that refused a fact, an agent that would not end.
    pub fn trouble(&self) -> Vec<Trouble> {
        std::mem::take(&mut *lock_of(&self.shared.trouble))
    }
}

fn lock_of<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The id the program knows a message by: a function of the seat and the id, the same in the next run of the seat (the
/// program takes an id that is a UUID, and the person's `--id m1` is not one).
pub fn program_id(seat: &SeatName, message: &MessageId) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        format!("ctxloom-next:{seat}:{message}").as_bytes(),
    )
    .to_string()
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

/// What is needed to launch, made before the lock is taken.
struct Plan {
    launch: Launch,
    spec: ChildSpec,
    made: Made,
    seat: SeatName,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        lock_of(&self.state)
    }

    /// Tells the record, from this thread. A refusal by the record is kept for [`RunnerBody::trouble`].
    fn tell(&self, seen: Seen) {
        if let Err(error) = self.eq.runtime.block_on(self.eq.record.tell(seen)) {
            lock_of(&self.trouble).push(Trouble::Record(error));
        }
    }

    fn check(&self, order: &StartOrder) -> Result<(), StartError> {
        if order.at != self.at {
            return Err(StartError::new(
                "the order is for a seat of another kind than this body serves",
            ));
        }
        if order.role.place == Place::Container {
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
        let settings = EngineSettings {
            command: order.role.program.clone(),
            ..EngineSettings::default()
        };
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
            session_id: None,
            permissions: ChildPermissions::Refuse,
        };
        let engine = self.eq.engine.name().to_string();
        let launch = match order.at {
            SeatedAt::Pipes => {
                let command = self
                    .eq
                    .child
                    .command(&spec)
                    .map_err(|e| StartError::new(e.to_string()))?;
                Launch::new(LaunchKind::Child, &engine, self.eq.child.stdio(), command)
            }
            SeatedAt::Terminal => {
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
                let command = self
                    .eq
                    .engine
                    .drive_interactive(&request)
                    .map_err(|e| StartError::new(e.to_string()))?;
                Launch::new(LaunchKind::Terminal, &engine, Stdio::Inherit, command)
            }
        };
        let mut launch = launch;
        launch.env.extend(made.agent_env.clone());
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
            seat: order.seat.clone(),
        })
    }

    /// Launches, with the state locked from before the spawn to after the agent is in it.
    fn launch(self: &Arc<Self>, plan: Plan) -> Result<(), StartError> {
        let mut state = self.state();
        if state.stopping {
            return Err(StartError::new(
                "the run was stopped before its agent was launched",
            ));
        }
        state.seat = Some(plan.seat.clone());
        match self.at {
            SeatedAt::Pipes => self.launch_pipes(&mut state, &plan),
            SeatedAt::Terminal => self.launch_terminal(&mut state, plan),
        }
    }

    fn launch_pipes(self: &Arc<Self>, state: &mut State, plan: &Plan) -> Result<(), StartError> {
        let capturing = Capturing {
            inner: &*self.eq.launcher,
            taken: Mutex::new(None),
        };
        let started = self
            .eq
            .child
            .start(&plan.spec, &plan.launch, &capturing)
            .map_err(|e: ChildError| StartError::new(e.to_string()))?;
        let tree = lock_of(&capturing.taken).take();
        let control: Arc<dyn ChildControl> = Arc::from(started.control);
        let process = match self.eq.ending.identify(control.pid()) {
            Ok(process) => process,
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
        spawn_thread("seat-runner-watch", move || {
            shared.watch(observations, &process);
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
            Err(error) => {
                // It runs and is not known: the best that can be done is to say so, and let the caller stop the run.
                return Err(StartError::new(error.to_string()));
            }
        };
        state.live = Some(Live {
            process,
            feed,
            control: None,
            tree: None,
        });
        let shared = Arc::clone(self);
        spawn_thread("seat-runner-watch", move || shared.wait_terminal(running))
    }

    /// Reads what the program says, in order, until its process is over.
    fn watch(
        &self,
        observations: Box<dyn Iterator<Item = ChildObservation> + Send>,
        process: &Process,
    ) {
        for observation in observations {
            match observation {
                ChildObservation::Started { native_id } => self.tell(Seen::AgentStarted {
                    conversation: ConversationId::from(native_id),
                    process: process.clone(),
                }),
                ChildObservation::TurnStarted { message_ids } => {
                    let messages = {
                        let mut state = self.state();
                        state.turn_running = true;
                        state.interrupts_pending = state.interrupts_pending.saturating_sub(1);
                        names_of(&state, &message_ids)
                    };
                    self.tell(Seen::TurnStarted { messages });
                }
                ChildObservation::TurnEnded {
                    message_ids,
                    outcome,
                } => {
                    let messages = {
                        let mut state = self.state();
                        state.turn_running = false;
                        names_of(&state, &message_ids)
                    };
                    for seen in turn_ended(messages, outcome) {
                        self.tell(seen);
                    }
                }
                ChildObservation::InterruptAnswered { .. } | ChildObservation::Cleared { .. } => {}
                ChildObservation::Exited { exit, detail } => self.exited(exit, detail),
            }
        }
        // The stream is over; whether the process told its exit is for `exited`, which says it once.
        self.state().exited = true;
        self.changed.notify_all();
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

    /// The process is over: told once, from the process alone.
    fn exited(&self, exit: Exit, detail: String) {
        let first = {
            let mut state = self.state();
            state.exited = true;
            state.turn_running = false;
            !std::mem::replace(&mut state.exit_told, true)
        };
        if first {
            self.tell(Seen::AgentExited {
                code: exit.code,
                signal: exit.signal,
                detail,
            });
        }
        self.changed.notify_all();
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

fn names_of(state: &State, uuids: &[String]) -> Vec<MessageId> {
    uuids
        .iter()
        .filter_map(|uuid| state.names.get(uuid).cloned())
        .collect()
}

/// What a turn's end says: Claude's answer, a cut that was meant, a failure, or the provider's limit.
fn turn_ended(messages: Vec<MessageId>, outcome: TurnOutcome) -> Vec<Seen> {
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
    if limit {
        // When it lifts is not in what the program says of the turn; whether it waits by itself is the run's to learn.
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
            SeatedAt::Pipes => ways_of(self.shared.eq.child.deliveries()),
            SeatedAt::Terminal => ways_of(self.shared.eq.wake.deliveries()),
        }
    }

    fn prompts_off(&self, role: &Role) -> bool {
        (self.shared.eq.prompts_off)(role.settings.as_deref())
    }

    fn start(&self, order: StartOrder) -> Result<(), StartError> {
        let shared = &self.shared;
        let result = (|| {
            shared.check(&order)?;
            {
                let mut state = shared.state();
                if state.stopping {
                    return Err(StartError::new("the run is being stopped"));
                }
                if state.starting || state.live.is_some() {
                    return Err(StartError::new("this body started an agent already"));
                }
                state.starting = true;
            }
            shared.eq.moments.reached(START_BEFORE_LAUNCH);
            if shared.state().stopping {
                return Err(StartError::new(
                    "the run was stopped before its agent was launched",
                ));
            }
            let plan = shared.plan(&order)?;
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

    fn hand_over(&self, given: HandOver) -> Result<(), NotGiven> {
        let shared = &self.shared;
        let not_taken = |why: &str| NotGiven::NotTaken(NotTaken::new(why));
        let (live, uuid) = {
            let mut state = shared.state();
            let Some(live) = state.live.clone() else {
                return Err(not_taken("no agent runs"));
            };
            if state.stopping || state.exited {
                return Err(not_taken("the run is ending"));
            }
            let seat = state.seat.clone().unwrap_or_else(|| SeatName::from(""));
            let uuid = program_id(&seat, &given.message);
            match state.handed.get(&uuid) {
                Some(Handed::Given) => return Ok(()),
                Some(Handed::Maybe(why)) => {
                    return Err(NotGiven::MaybeGiven(MaybeGiven::new(why.clone())))
                }
                Some(Handed::Giving) => {
                    return Err(NotGiven::MaybeGiven(MaybeGiven::new(
                        "the same message is being handed over now",
                    )))
                }
                None => {}
            }
            if !self.ways().contains(&given.way) {
                return Err(not_taken(
                    "the program does not take the message in that way",
                ));
            }
            if shared.at == SeatedAt::Pipes
                && given.way == Way::Wake
                && (state.turn_running || state.interrupts_pending > 0)
            {
                return Err(not_taken(
                    "a turn runs: a wake is handed over when it has ended",
                ));
            }
            state.handed.insert(uuid.clone(), Handed::Giving);
            state.names.insert(uuid.clone(), given.message.clone());
            (live, uuid)
        };
        shared.eq.moments.reached(HAND_OVER_BEFORE_WRITE);
        if shared.state().stopping {
            self.forget(&uuid);
            return Err(not_taken(
                "the run was stopped before the message was written",
            ));
        }
        let answer = shared.write(&live, &uuid, &given);
        shared.eq.moments.reached(HAND_OVER_AFTER_WRITE);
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
            SeatedAt::Pipes => stop_pipes(shared, &live, grace),
            SeatedAt::Terminal => stop_terminal(shared, &live, grace),
        }
    }
}

impl Shared {
    /// The write itself, with no lock held.
    fn write(&self, live: &Live, uuid: &str, given: &HandOver) -> Written {
        let Some(recorded) = Recorded::applied(Gate::TurnQueued, true) else {
            return Written::NotTaken("no right to feed was minted".to_string());
        };
        match self.at {
            SeatedAt::Pipes => {
                let message = ChildMessage::new(uuid, given.text.clone());
                match live.feed.send(
                    recorded,
                    &Queueing::default(),
                    message,
                    delivery_of(given.way),
                ) {
                    Ok(Queued::Written | Queued::Already) => Written::Given { turn_began: true },
                    Ok(Queued::Interrupting) => Written::Interrupting,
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
            SeatedAt::Terminal => {
                match live
                    .feed
                    .post_wake(recorded, delivery_of(given.way), &given.text)
                {
                    Ok(()) => match live.feed.unconfirmed().first() {
                        None => Written::Given { turn_began: false },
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
    /// The program has it. `turn_began`: it started a turn if none ran.
    Given {
        turn_began: bool,
    },
    Interrupting,
    Maybe(String),
    NotTaken(String),
    /// Nothing was written because the program takes nothing now.
    Refused(String),
}

impl RunnerBody {
    fn forget(&self, uuid: &str) {
        let mut state = self.shared.state();
        state.handed.remove(uuid);
        state.names.remove(uuid);
    }

    fn settle(&self, uuid: &str, given: &HandOver, answer: Written) -> Result<(), NotGiven> {
        let shared = &self.shared;
        match answer {
            Written::Given { turn_began } => {
                let mut state = shared.state();
                state.handed.insert(uuid.to_string(), Handed::Given);
                if turn_began && !state.turn_running {
                    state.turn_running = true;
                }
                Ok(())
            }
            Written::Interrupting => {
                let mut state = shared.state();
                state.handed.insert(uuid.to_string(), Handed::Given);
                state.interrupts_pending += 1;
                Ok(())
            }
            Written::Maybe(why) => {
                shared
                    .state()
                    .handed
                    .insert(uuid.to_string(), Handed::Maybe(why.clone()));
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
        let _ = spawn_thread("seat-runner-end", move || {
            let _ = control.end(half, None);
        });
    }
    let over = shared.wait_exit(grace);
    if let Some(tree) = &live.tree {
        // The tree goes all the same: what the agent started does not end with it. Idempotent.
        let killed = tree.kill();
        if let Err(error) = killed {
            lock_of(&shared.trouble).push(Trouble::CannotEnd(CannotEnd {
                pid: live.process.pid,
                ext_err_txt: error.to_string(),
            }));
        }
    }
    if !over && !shared.wait_exit(KILL_WAIT) {
        lock_of(&shared.trouble).push(Trouble::CannotEnd(CannotEnd {
            pid: live.process.pid,
            ext_err_txt: "the process did not exit after it was killed".to_string(),
        }));
    }
}

/// Ends an agent on a terminal: through the host, by number and start, with what it started.
fn stop_terminal(shared: &Arc<Shared>, live: &Live, grace: Duration) {
    if let Err(error) = shared.eq.ending.end(&live.process, grace) {
        lock_of(&shared.trouble).push(Trouble::CannotEnd(error));
        return;
    }
    shared.wait_exit(KILL_WAIT);
}
