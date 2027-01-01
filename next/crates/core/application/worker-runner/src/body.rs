//! One agent, driven over the ports of `engine-ports`: the `AgentBody` that the runner's reactor calls. It holds handles and nothing
//! else (`reactor-without-ledger`): the process and its tree, the way into the thread that writes, the way to hear that the process is
//! over, the program's terminal feed. Whether a turn runs, what was given, what was taken and which message is answered are the run's,
//! which decides by what the program said, told to it as facts.
//!
//! **What the program says** is read here and told as it is: a child's lines through the adapter's pure function (`ChildEngine::word`), a
//! terminal's hooks through `TurnWord` from the adapter's `hear`. Nothing asks the run whether a turn runs; the words carry what the
//! program named.
//!
//! **What is written** goes through one thread that holds the pipe: a text and an interrupt are written in the order in which they were
//! begun, and a write that hangs holds no call but its own (a stop does not wait for it, and ends the process by force after its grace).
//!
//! **A start** holds the one place for the agent from its planning to its launch, so that a stop that comes meanwhile waits for the
//! process to be born and then ends it, and a second start finds the agent there.
//!
//! **A stop** ends what it finds within the grace it is given, in total: the program's own end gets half of it (the input closed, a
//! wait for the program to leave), and when the agent has not exited when the whole grace is over the tree is killed. Once the agent has
//! exited, its tree is killed all the same: what it started does not end with it.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use agent_feed_port::{AgentFeed, Gate, MessageDelivery, Recorded};
use engine_ports::{
    ChildEngine, ChildObservation, ChildSpec, EngineSettings, Exit, FailureClass, Launch,
    LaunchKind, Limits, PipedProcess, ProcessControl, ProjectSwitch, Running, Stdio, TurnOutcome,
    TurnRequest, TurnWord,
};
use worker_ports::{
    AgentBody, At, ConversationId, HandOver, MaybeGiven, Moment, NotGiven, NotTaken, Place,
    Process, Role, Seen, StartError, StartOrder, TurnEnd, Way, WorkerAt, Written,
};

use crate::equipment::{Equipment, Surrounded};
use crate::ways::ways_of;

/// Reached before the agent is launched, after the start was begun: a test holds the start here.
pub const START_BEFORE_LAUNCH: Moment = Moment::new("start-before-launch");
/// Reached by a hand-over before it writes to the agent.
pub const HAND_OVER_BEFORE_WRITE: Moment = Moment::new("hand-over-before-write");
/// Reached by a hand-over after the write, before it answers.
pub const HAND_OVER_AFTER_WRITE: Moment = Moment::new("hand-over-after-write");

/// How long a deliberate kill is waited for. A process that is not gone by then is reported.
const KILL_WAIT: Duration = Duration::from_secs(5);

/// How long, once the engine has exited, its stdout is read for: a descendant that outlives it can hold the pipe open, and is then killed.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// The most of stderr kept for the exit's detail.
const STDERR_KEPT: usize = 4096;

/// The longest line of the engine's stdout that is read: far above what a program writes in one (a tool's whole result, an image). A
/// longer line is dropped to its end, like a line that is no JSON.
const MAX_LINE: usize = 64 * 1024 * 1024;

/// What the writing thread holds: the program's input, or its terminal feed.
enum Output {
    /// A child's stdin, until it is closed.
    Pipe(Option<Box<dyn Write + Send>>),
    Terminal(Arc<dyn AgentFeed>),
}

/// One act for the thread that writes: done in the order in which it was handed over, and consumed as it is done.
type Job = Box<dyn FnOnce(&mut Output) + Send>;

/// One live agent: what ends with its process.
struct Live {
    process: Process,
    writes: Sender<Job>,
    tree: Option<Arc<dyn ProcessControl>>,
    /// Heard once when the process is over.
    gone: Mutex<Receiver<()>>,
    /// Heard once when the record has been told that the process is over (it may answer late, or never).
    told: Mutex<Receiver<()>>,
}

/// What the program does when it meets a usage limit in its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OnLimit {
    /// It waits the limit out by itself, inside its turn.
    Waits,
    /// Its turn ends at the limit (a one-off request's).
    Ends,
}

struct AgentHold {
    eq: Equipment,
    at: WorkerAt,
    on_limit: OnLimit,
    /// The one place for the agent; held while it is launched, and a hook that comes meanwhile waits for it.
    live: Mutex<Option<Arc<Live>>>,
    /// A birth that is under way, as a handle: the way to hear that the agent is there. A stop takes it and waits for it, within its time; if
    /// it gives up, the start finds nobody who waits and ends the agent itself.
    birth: Mutex<Option<Receiver<Arc<Live>>>>,
    /// Whoever serves a run that goes on after a typed clear: it takes the clear, and the record is told nothing of it.
    clear_sink: OnceLock<ClearSink>,
}

/// What is told when the person types a clear: the program's new conversation, and the process of the agent that goes on in it.
pub type ClearSink = Arc<dyn Fn(ConversationId, Process) + Send + Sync>;

/// One agent of one run, on this machine.
pub struct RunnerBody {
    shared: Arc<AgentHold>,
}

impl RunnerBody {
    /// A body for an agent that sits at `at`: a terminal, or pipes.
    pub fn new(equipment: Equipment, at: WorkerAt) -> RunnerBody {
        Self::with_limit(equipment, at, OnLimit::Waits)
    }

    /// A body for the agent of a one-off request: nothing is set that makes the program wait out a usage limit, so that the
    /// limit ends its turn and the request says so.
    pub fn one_off(equipment: Equipment) -> RunnerBody {
        Self::with_limit(equipment, WorkerAt::Pipes, OnLimit::Ends)
    }

    fn with_limit(equipment: Equipment, at: WorkerAt, on_limit: OnLimit) -> RunnerBody {
        RunnerBody {
            shared: Arc::new(AgentHold {
                eq: equipment,
                at,
                on_limit,
                live: Mutex::new(None),
                birth: Mutex::new(None),
                clear_sink: OnceLock::new(),
            }),
        }
    }

    /// Whether the agent is born: its process is there. For whoever starts it and has to know, as a test does.
    pub fn born(&self) -> bool {
        self.shared.agent().is_some()
    }

    /// A clear that the person types is given to `sink`, with the process of the agent, and the record is told nothing of it: the run that
    /// takes over begins in that process. Set once.
    pub fn when_cleared(&self, sink: ClearSink) {
        let _ = self.shared.clear_sink.set(sink);
    }

    /// What a terminal agent's hooks said of its session: that it is up, or that it began again after a clear. The turns are
    /// [`RunnerBody::word`]'s. A hook that comes while the agent is being launched waits for the launch to be done, which holds the place.
    pub fn observe(&self, observation: ChildObservation) {
        let shared = &self.shared;
        if shared.at != WorkerAt::Terminal {
            return;
        }
        match observation {
            ChildObservation::Started { native_id } => {
                if let Some(process) = shared.process() {
                    shared.tell(Seen::AgentStarted {
                        conversation: ConversationId::from(native_id),
                        process,
                        empty: false,
                    });
                }
            }
            // A clear that the person typed: the same agent goes on in a new conversation, which the record has to know, since a resume
            // after it must take that one.
            ChildObservation::Cleared {
                native_id: Some(native_id),
            } => {
                if let Some(process) = shared.process() {
                    let conversation = ConversationId::from(native_id);
                    match shared.clear_sink.get() {
                        Some(sink) => sink(conversation, process),
                        None => shared.tell(Seen::AgentStarted {
                            conversation,
                            process,
                            empty: false,
                        }),
                    }
                }
            }
            _ => {}
        }
    }

    /// What a terminal's hook said of a turn, told to the run as it is. Nobody is asked whether a turn runs: the run knows.
    pub fn word(&self, word: TurnWord) {
        self.shared.heard(word);
    }

    /// Ends the agent as a crash would: its process tree is killed outright, with no word to the program first, so that its
    /// conversation is left as a cut turn is, and the end is told as an exit that nobody asked for, so that the next agent goes on with
    /// the turn. For a run that is ended in a turn, as an upgrade does it; a stop is [`AgentBody::stop`], which asks the program to
    /// end first.
    pub fn cut(&self) {
        let shared = &self.shared;
        let Some(live) = shared.agent() else { return };
        match shared.at {
            WorkerAt::Pipes => {
                if let Some(tree) = &live.tree {
                    if let Err(error) = tree.kill() {
                        eprintln!("ctxloom: the agent could not be killed: {error}");
                    }
                }
            }
            // Through the host, by number and start, with no time for the program to answer: what it started goes with it.
            WorkerAt::Terminal => stop_terminal(shared, &live, Duration::ZERO),
        }
        live.wait_gone(KILL_WAIT);
        live.wait_told(KILL_WAIT);
    }
}

fn lock_of<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn delivery_of(way: Way) -> MessageDelivery {
    match way {
        Way::Wake => MessageDelivery::Wake,
        Way::Steer => MessageDelivery::Steer,
        Way::Urgent => MessageDelivery::Urgent,
        Way::Interrupt => MessageDelivery::Interrupt,
    }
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

/// What is made to launch, before the place is taken.
struct Plan {
    launch: Launch,
    spec: ChildSpec,
    made: Surrounded,
    empty: bool,
}

impl Live {
    /// Waits until the process is over, or `within` has passed; whether it is over.
    fn wait_gone(&self, within: Duration) -> bool {
        heard_once(&self.gone, within)
    }

    /// Waits until the record has the end, or `within` has passed: whoever stopped the agent may end this program next, and an end that is
    /// not on record then is lost. A record that hangs holds nobody longer.
    fn wait_told(&self, within: Duration) -> bool {
        heard_once(&self.told, within)
    }

    /// Hands `job` to the thread that writes; false if that thread is gone.
    fn write(&self, job: Job) -> bool {
        self.writes.send(job).is_ok()
    }
}

/// Whether the word came within `within`; a sender that is gone has said it.
fn heard_once(word: &Mutex<Receiver<()>>, within: Duration) -> bool {
    match lock_of(word).recv_timeout(within) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => true,
        Err(RecvTimeoutError::Timeout) => false,
    }
}

impl AgentHold {
    /// The live agent, if there is one. Waits for a launch that holds the place.
    fn agent(&self) -> Option<Arc<Live>> {
        lock_of(&self.live).clone()
    }

    fn process(&self) -> Option<Process> {
        self.agent().map(|live| live.process.clone())
    }

    /// Tells the record, from this thread. A refusal by the record is said on the error output: it is not kept.
    fn tell(&self, seen: Seen) {
        if let Err(error) = self.eq.runtime.block_on(self.eq.record.tell(seen)) {
            eprintln!("ctxloom: the record did not take what the agent said: {error}");
        }
    }

    fn check(&self, order: &StartOrder) -> Result<(), StartError> {
        if order.at != self.at {
            return Err(StartError::new(
                "the order is for a worker of another kind than this body serves",
            ));
        }
        // Only the request of a one-off (the body that ends at a usage limit) is started in a container so far: one's own worker and a
        // child come after it. The launcher that such a body is given puts the agent there.
        if order.role.place == Place::Container && self.on_limit != OnLimit::Ends {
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
            permissions: engine_ports::ChildPermissions::Refuse,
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
            empty: order.started_empty,
        })
    }

    /// What the program's adapter says to its launch: go on with the turn that was cut (by itself), or not; and, for a child, wait out a
    /// usage limit unattended. Never after a cut on purpose: then the variable is taken out.
    fn apply_go_on(&self, launch: &mut Launch, order: &StartOrder) {
        let go_on = order.at == WorkerAt::Pipes && order.goes_on;
        let variables = self.eq.conversations.launch_variables(go_on);
        for name in variables.unset {
            launch.env.remove(&name);
        }
        for (name, value) in variables.set {
            launch.env.insert(name, value);
        }
        if order.at == WorkerAt::Pipes {
            for (name, value) in variables.defaults {
                if self.on_limit == OnLimit::Ends || !order.waits_out_limit {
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

    /// Launches: the agent that is born, and the threads that read and write for it.
    fn launch(self: &Arc<Self>, plan: Plan) -> Result<Live, StartError> {
        match self.at {
            WorkerAt::Pipes => self.launch_pipes(&plan),
            WorkerAt::Terminal => self.launch_terminal(plan),
        }
    }

    fn launch_pipes(self: &Arc<Self>, plan: &Plan) -> Result<Live, StartError> {
        let piped = self
            .eq
            .launcher
            .start_child(&plan.launch)
            .map_err(|failure| StartError::new(failure.detail))?;
        let PipedProcess {
            stdin,
            stdout,
            stderr,
            process: tree,
        } = piped;
        let process = match self.eq.ending.identify(tree.pid()) {
            Ok(process) => process,
            // Gone already (it exited, and was reaped by its own wait, before it was looked at): it did start. The watch reads what the
            // program said and its exit; the run ends as exited with its code.
            Err(error) if error.gone => gone_process(error.pid),
            Err(error) => {
                // Launched and not known: it must not run on, unseen.
                let _ = tree.kill();
                return Err(StartError::new(error.to_string()));
            }
        };
        let (writes, jobs) = mpsc::channel::<Job>();
        spawn_thread("worker-runner-write", move || {
            let mut output = Output::Pipe(Some(stdin));
            for job in jobs {
                job(&mut output);
            }
        })?;
        let (gone, gone_heard) = mpsc::channel();
        let (told, told_heard) = mpsc::channel();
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
        let (shared, watched, empty, for_process) = (
            Arc::clone(self),
            Arc::clone(&tree),
            plan.empty,
            process.clone(),
        );
        spawn_thread("worker-runner-watch", move || {
            if let Some(native_id) = known {
                shared.tell(Seen::AgentStarted {
                    conversation: ConversationId::from(native_id),
                    process: for_process,
                    empty,
                });
            }
            shared.read(stdout, stderr, &watched, &gone);
            let _ = told.send(());
        })?;
        Ok(Live {
            process,
            writes,
            tree: Some(tree),
            gone: Mutex::new(gone_heard),
            told: Mutex::new(told_heard),
        })
    }

    fn launch_terminal(self: &Arc<Self>, mut plan: Plan) -> Result<Live, StartError> {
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
        let (writes, jobs) = mpsc::channel::<Job>();
        spawn_thread("worker-runner-write", move || {
            let mut output = Output::Terminal(feed);
            for job in jobs {
                job(&mut output);
            }
        })?;
        let (gone, gone_heard) = mpsc::channel();
        let (told, told_heard) = mpsc::channel();
        let shared = Arc::clone(self);
        spawn_thread("worker-runner-watch", move || {
            shared.wait_terminal(running, &gone);
            let _ = told.send(());
        })?;
        Ok(Live {
            process,
            writes,
            tree: None,
            gone: Mutex::new(gone_heard),
            told: Mutex::new(told_heard),
        })
    }

    /// Reads what the child says, in order, until its process is over, and tells its exit.
    fn read(
        &self,
        stdout: Box<dyn Read + Send>,
        stderr: Box<dyn Read + Send>,
        process: &Arc<dyn ProcessControl>,
        gone: &Sender<()>,
    ) {
        let (exited, status) = watch_process(Arc::clone(process));
        let kept = keep_stderr(stderr);
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        // An error of the pipe itself ends the reader; a line that is no text, or too long, says nothing.
        while let Some(text) = next_line(&mut reader, &mut line) {
            if let Some(word) = self.eq.program.word(&text) {
                self.heard(word);
            }
        }
        let _ = exited.send(());
        let (exit, failure) = match status.recv() {
            Ok(Ok(waited)) => (waited.exit, waited.detail),
            Ok(Err(engine_ports::ProcessError::Io { error })) => (no_exit(), error),
            Err(_) => (no_exit(), String::new()),
        };
        let detail = if failure.is_empty() {
            kept.recv_timeout(DRAIN_GRACE).unwrap_or_default()
        } else {
            failure
        };
        let _ = gone.send(());
        self.exited(exit, detail);
    }

    /// What a word of the program says, told to the run as a fact.
    fn heard(&self, word: TurnWord) {
        let at = self.at;
        match word {
            TurnWord::Started {
                message_ids,
                prompt_id,
                ..
            } => self.tell(Seen::TurnStarted {
                names: message_ids,
                prompt: prompt_id,
                joins: false,
            }),
            TurnWord::Echoed { message_id } => self.tell(Seen::TurnStarted {
                names: vec![message_id],
                prompt: String::new(),
                joins: true,
            }),
            TurnWord::Ended {
                message_ids,
                prompt_id,
                outcome,
                during_execution,
            } => {
                // A turn that ended at a usage limit, of a program that does not wait it out, ends the run: the run decides that, and
                // the reactor ends the program when it says so.
                let (how, text) = how_it_ended(outcome, at);
                self.tell(Seen::TurnEnded {
                    names: message_ids,
                    prompt: prompt_id,
                    how,
                    text,
                    during_execution,
                });
            }
            TurnWord::Idle { prompt_id } => self.tell(Seen::TurnEnded {
                names: Vec::new(),
                prompt: prompt_id,
                how: TurnEnd::Answered,
                text: String::new(),
                during_execution: false,
            }),
            TurnWord::Limit { resets_at } => self.tell(Seen::LimitReached {
                until: resets_at.map(|s| At::from_unix(Duration::from_secs(s))),
            }),
        }
    }

    fn wait_terminal(&self, running: Box<dyn Running>, gone: &Sender<()>) {
        let (exit, detail) = match running.finish() {
            Ok(output) => (output.exit, String::new()),
            Err(failure) => (no_exit(), failure.detail),
        };
        let _ = gone.send(());
        self.exited(exit, detail);
    }

    /// The process is over: told, once, from the process alone (the watch of a process is one thread).
    fn exited(&self, exit: Exit, detail: String) {
        self.tell(Seen::AgentExited {
            code: exit.code,
            signal: exit.signal,
            detail,
        });
    }
}

/// How a turn's end is told: the words of the program's outcome as the run has them. At a terminal the person's own Esc is an interrupt,
/// and only a child is cut.
fn how_it_ended(outcome: TurnOutcome, at: WorkerAt) -> (TurnEnd, String) {
    match outcome {
        TurnOutcome::Answered { answer, .. } => (TurnEnd::Answered, answer),
        TurnOutcome::Cut { output, .. } if at == WorkerAt::Terminal => {
            (TurnEnd::Interrupted, output)
        }
        TurnOutcome::Cut { output, .. } => (TurnEnd::Cut, output),
        TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            detail,
            ..
        } => (TurnEnd::Limit, detail),
        TurnOutcome::Failed { class, detail, .. } => {
            (TurnEnd::Failed(class.name().to_string()), detail)
        }
    }
}

/// The next line of `reader`, bytes and not text so that one bad byte does not end the reading; a line over the limit is dropped to its
/// end and the next is read. `None` at the end of the stream or of the pipe.
fn next_line(reader: &mut impl BufRead, kept: &mut Vec<u8>) -> Option<String> {
    loop {
        kept.clear();
        let mut limited = reader.by_ref().take(MAX_LINE as u64 + 1);
        let read = limited.read_until(b'\n', kept).ok()?;
        if read == 0 {
            return None;
        }
        if kept.len() > MAX_LINE {
            // Too long: skipped to its end.
            loop {
                kept.clear();
                let mut rest = reader.by_ref().take(MAX_LINE as u64);
                match rest.read_until(b'\n', kept) {
                    Ok(0) | Err(_) => return None,
                    Ok(_) if kept.last() == Some(&b'\n') => break,
                    Ok(_) => {}
                }
            }
            continue;
        }
        while matches!(kept.last(), Some(b'\n' | b'\r')) {
            kept.pop();
        }
        return Some(String::from_utf8_lossy(kept).into_owned());
    }
}

/// Waits for the engine's exit on a thread: its status, once stdout has ended; a stdout a descendant still holds DRAIN_GRACE after the
/// exit is ended by killing the tree.
fn watch_process(
    process: Arc<dyn ProcessControl>,
) -> (
    Sender<()>,
    Receiver<Result<engine_ports::Waited, engine_ports::ProcessError>>,
) {
    let (exited, read_out) = mpsc::channel::<()>();
    let (told, status) = mpsc::channel();
    // A thread that cannot be made tells nothing: the reader then finds the sender gone, and says the exit without a status.
    let _ = spawn_thread("worker-runner-wait", move || {
        let waited = process.wait();
        if let Err(RecvTimeoutError::Timeout) = read_out.recv_timeout(DRAIN_GRACE) {
            let _ = process.kill();
        }
        let _ = told.send(waited);
    });
    (exited, status)
}

/// The start of what the engine writes to stderr, read to its end on a thread so that the engine never blocks writing it.
fn keep_stderr(mut stderr: Box<dyn Read + Send>) -> Receiver<String> {
    let (told, kept) = mpsc::channel();
    let _ = spawn_thread("worker-runner-stderr", move || {
        let mut start = Vec::new();
        let mut buffer = [0u8; 4096];
        while let Ok(read) = stderr.read(&mut buffer) {
            if read == 0 {
                break;
            }
            let room = STDERR_KEPT.saturating_sub(start.len());
            start.extend_from_slice(&buffer[..read.min(room)]);
        }
        let text = String::from_utf8_lossy(&start);
        let _ = told.send(text.trim().to_string());
    });
    kept
}

fn no_exit() -> Exit {
    Exit {
        code: None,
        signal: None,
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

/// A thread of the body's own: the program's port is synchronous, and what it says is read where it blocks.
fn spawn_thread(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), StartError> {
    thread::Builder::new()
        .name(name.to_string())
        .spawn(work)
        .map(drop)
        .map_err(|e| StartError::new(format!("a thread could not be started: {e}")))
}

fn not_taken(why: &str) -> NotGiven {
    NotGiven::NotTaken(NotTaken::new(why))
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

    /// Begins the start and returns: the birth is a handle from now on, as a process is, and what comes of it is told as a fact. What can be
    /// refused at once is refused here.
    fn start(&self, order: StartOrder) -> Result<(), StartError> {
        let shared = Arc::clone(&self.shared);
        let mut birth = lock_of(&shared.birth);
        if birth.is_some() || shared.agent().is_some() {
            return Err(StartError::new("this body started an agent already"));
        }
        if let Err(error) = shared.check(&order) {
            drop(birth);
            shared.tell(Seen::CouldNotStart {
                why: error.why.clone(),
            });
            return Err(error);
        }
        let (born, coming) = mpsc::channel::<Arc<Live>>();
        *birth = Some(coming);
        drop(birth);
        let begun = Arc::clone(&shared);
        let told = spawn_thread("worker-runner-start", move || {
            let shared = begun;
            shared.eq.moments.reached(START_BEFORE_LAUNCH);
            // The moments of this worker's own: the agent is about to be given its guidance with its launch.
            for what in ["agent-receives-guidance", "before-launch"] {
                shared
                    .eq
                    .moments
                    .reached(Moment::of_worker(order.worker.as_str(), what));
            }
            let made = shared.plan(&order).and_then(|plan| {
                let mut place = lock_of(&shared.live);
                let live = Arc::new(shared.launch(plan)?);
                *place = Some(Arc::clone(&live));
                Ok(live)
            });
            match made {
                // Nobody waits for it any more (a stop gave up): the agent that appeared is ended here.
                Ok(live) => {
                    if born.send(Arc::clone(&live)).is_err() {
                        end_at_once(&shared, &live);
                    }
                }
                Err(error) => {
                    lock_of(&shared.birth).take();
                    shared.tell(Seen::CouldNotStart {
                        why: error.why.clone(),
                    });
                }
            }
        });
        if let Err(error) = told {
            lock_of(&shared.birth).take();
            shared.tell(Seen::CouldNotStart {
                why: error.why.clone(),
            });
            return Err(error);
        }
        Ok(())
    }

    fn hand_over(&self, given: HandOver) -> Written {
        let shared = Arc::clone(&self.shared);
        let Some(live) = shared.agent() else {
            return Written::done(Err(not_taken("no agent runs")));
        };
        if !self.ways().contains(&given.way) {
            return Written::done(Err(not_taken(
                "the program does not take the message in that way",
            )));
        }
        let (reply, written) = Written::pending();
        let job: Job = Box::new(move |output| {
            let worker = given.worker.as_str().to_owned();
            // A runner that is held here lets nothing be written.
            shared
                .eq
                .moments
                .reached(Moment::of_worker(&worker, "held"));
            shared.eq.moments.reached(HAND_OVER_BEFORE_WRITE);
            for what in ["handover-recorded", "agent-receives-message"] {
                shared.eq.moments.reached(Moment::of_worker(&worker, what));
            }
            let result = write_text(&shared, output, &given);
            shared.eq.moments.reached(HAND_OVER_AFTER_WRITE);
            shared
                .eq
                .moments
                .reached(Moment::of_worker(&worker, "handover-made"));
            let _ = reply.send(result);
        });
        if !live.write(job) {
            return Written::done(Err(not_taken("the agent's writer is gone")));
        }
        written
    }

    fn interrupt(&self) -> Written {
        let shared = Arc::clone(&self.shared);
        let Some(live) = shared.agent() else {
            return Written::done(Err(not_taken("no agent runs")));
        };
        if shared.at != WorkerAt::Pipes {
            return Written::done(Err(not_taken("a program at a terminal is not cut")));
        }
        let Some(line) = shared.eq.program.interrupt_line() else {
            return Written::done(Err(not_taken("the program cannot be asked to cut a turn")));
        };
        let (reply, written) = Written::pending();
        let job: Job = Box::new(move |output| {
            let _ = reply.send(write_line(output, &line));
        });
        if !live.write(job) {
            return Written::done(Err(not_taken("the agent's writer is gone")));
        }
        written
    }

    fn stop(&self, grace: Duration) {
        let shared = &self.shared;
        // A birth that is under way is waited for within the time of the stop; when that is over it is let go, and the start ends the agent
        // that appears after.
        let coming = lock_of(&shared.birth).take();
        if let Some(coming) = coming {
            let _ = coming.recv_timeout(grace);
        }
        let Some(live) = shared.agent() else { return };
        match shared.at {
            WorkerAt::Pipes => stop_pipes(&live, shared.eq.program.interrupt_line(), grace),
            WorkerAt::Terminal => stop_terminal(shared, &live, grace),
        }
        live.wait_told(grace.min(KILL_WAIT));
    }
}

/// The text of a hand-over, written in its way: a child's line under the program's id of the message, a terminal's post.
fn write_text(shared: &AgentHold, output: &mut Output, given: &HandOver) -> Result<(), NotGiven> {
    match output {
        Output::Pipe(_) => {
            let id = worker_rules::program_id(given.worker.as_str(), given.message.as_str());
            let Some(line) =
                shared
                    .eq
                    .program
                    .message_line(&id, &given.text, delivery_of(given.way))
            else {
                return Err(not_taken("the program does not take a message so"));
            };
            write_line(output, &line)
        }
        Output::Terminal(feed) => {
            let Some(recorded) = Recorded::applied(Gate::TurnQueued, true) else {
                return Err(not_taken("no right to feed was minted"));
            };
            match feed.post_wake(recorded, delivery_of(given.way), &given.text) {
                Ok(()) => match feed.unconfirmed().first() {
                    None => Ok(()),
                    Some(post) => Err(NotGiven::MaybeGiven(MaybeGiven::new(post.to_string()))),
                },
                Err(refused) => Err(not_taken(&refused)),
            }
        }
    }
}

/// One line to a child's input. A write that failed may have been part written: perhaps given.
fn write_line(output: &mut Output, line: &str) -> Result<(), NotGiven> {
    let Output::Pipe(stdin) = output else {
        return Err(not_taken("a terminal is fed by its socket"));
    };
    let Some(stdin) = stdin.as_mut() else {
        return Err(not_taken("the agent's input is closed"));
    };
    writeln!(stdin, "{line}")
        .and_then(|()| stdin.flush())
        .map_err(|error| {
            NotGiven::MaybeGiven(MaybeGiven::new(format!(
                "the write to the program failed, perhaps after part of it: {error}"
            )))
        })
}

/// Ends an agent that appeared after a stop gave up waiting for it: killed, with what it started, and its exit told as any.
fn end_at_once(shared: &AgentHold, live: &Live) {
    match shared.at {
        WorkerAt::Pipes => {
            if let Some(tree) = &live.tree {
                let _ = tree.kill();
            }
        }
        WorkerAt::Terminal => stop_terminal(shared, live, Duration::ZERO),
    }
}

/// Ends an agent on pipes: the turn it is in is cut (an interrupt that meets an idle program does nothing) and its input is closed (it ends
/// after the turn it is on), the exit awaited with half the grace, then the program is asked to leave and the exit awaited for the whole
/// grace, and the tree is killed whatever the program did.
fn stop_pipes(live: &Live, interrupt: Option<String>, grace: Duration) {
    let close: Job = Box::new(move |output| {
        if let Some(line) = interrupt {
            let _ = write_line(output, &line);
        }
        if let Output::Pipe(stdin) = output {
            *stdin = None;
        }
    });
    let _ = live.write(close);
    let (half, rest) = (grace / 2, grace - grace / 2);
    let over = live.wait_gone(half);
    if let Some(tree) = &live.tree {
        if !over {
            let _ = tree.terminate(rest);
        }
    }
    let over = over || live.wait_gone(rest);
    if let Some(tree) = &live.tree {
        // The tree goes all the same: what the agent started does not end with it. Idempotent.
        if let Err(error) = tree.kill() {
            eprintln!(
                "ctxloom: what the agent started could not be killed (pid {}): {error}",
                live.process.pid
            );
        }
    }
    if !over && !live.wait_gone(KILL_WAIT) {
        eprintln!(
            "ctxloom: the agent (pid {}) did not exit after it was killed",
            live.process.pid
        );
    }
}

/// Ends an agent on a terminal: through the host, by number and start, with what it started.
fn stop_terminal(shared: &AgentHold, live: &Live, grace: Duration) {
    if let Err(error) = shared.eq.ending.end(&live.process, grace) {
        eprintln!("ctxloom: the agent could not be ended: {error}");
        return;
    }
    live.wait_gone(KILL_WAIT);
}
