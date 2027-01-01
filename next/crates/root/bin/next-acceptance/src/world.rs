//! The world of a scenario: its test home, the workers it made, and the few things a step does and checks. A step says what a
//! person or an agent does or sees; the means (the commands of the program, the stand-in agent, the processes) are here.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::agent_handle::AgentHandle;
use crate::driver::layout::RoleSpec;
use crate::driver::{Driver, Ran, Started, Terminal};
use crate::reasons::{expect, no_daemon, undecided, wrong, Check, Failure, Why};

/// A worker the scenario made.
pub struct Worker {
    pub own: bool,
    pub orchestrator: Option<String>,
    pub role: String,
    pub terminal: Option<Terminal>,
}

/// One life of an agent, as the agent says it: its process, and what it was given.
#[derive(Clone, Debug, Default)]
pub struct Run {
    pub pid: u64,
    pub args: Vec<String>,
    /// The words of each message the agent was given, without the tag that says who sent it.
    pub received: Vec<String>,
    /// The same messages with what their tags say: who sent them, and whether they are given again.
    pub messages: Vec<crate::said::Given>,
    pub guidance: Vec<String>,
    pub given_by_hook: Vec<String>,
    pub turns: Vec<Vec<String>>,
    /// The messages of each turn that the agent took up by itself when it was resumed: a cut turn it went on with.
    pub continued: Vec<Vec<String>>,
    pub exited: bool,
    /// The agent said that it is ready (a conversation that began by a clear typed to the same agent is ready as it begins).
    pub ready: bool,
}

/// What the scenarios that look at the library keep between their steps: the kind and name of the item they are about, and the answers
/// of the commands that looked, each with the words it was asked in.
#[derive(Default)]
pub struct Looking {
    pub item: Option<(String, String)>,
    pub answers: Vec<(String, Ran)>,
}

pub struct World {
    pub d: Driver,
    pub looking: Looking,
    pub workers: BTreeMap<String, Worker>,
    plans: BTreeMap<String, Value>,
    pub last: Option<Ran>,
    /// Whether a step has read the last command's answer (`last`, `said`): a command read was a command meant to say it.
    last_read: std::cell::Cell<bool>,
    pub started: Vec<Started>,
    /// Moments the scenario armed (held or to kill at), so "all that was held is let go" can let them go.
    pub armed: Vec<String>,
    /// A prompt of her terminal was blocked by a hook of her own, and the program has yet to say that it is idle: the minute that it waits at
    /// its prompt passes on ctxloom's clock before the next thing is looked for.
    pub idle_due: bool,
    /// Tags of the scenario, as the runner gave them.
    pub tags: Vec<String>,
    /// The worker the last sentence spoke of: what "its agent" and "the child" mean.
    pub cur: String,
    /// More terminals of Alice's than a worker has (two resumes at once).
    pub extra_terminals: Vec<Terminal>,
    /// How many messages the last check of what an agent received named: "and nothing else" counts against it.
    pub expected_messages: usize,
    /// How many agents had been started when the scenario last looked, for "no agent was started".
    pub runs_before: usize,
    /// The group of the scenario that runs, for a sentence that has no step yet: where it is not written it is said so.
    pub group: Option<crate::groups::Group>,
    /// How long "has exited" waits for a process that still runs; a backstop, since an exit is waited for by its process file.
    pub exit_wait: Duration,
    /// How long a step waits for the lists, which are projections that may be behind the record by a moment, to say what it expects.
    pub list_wait: Duration,
    /// The daemon processes that served when the scenario last said "a daemon that serves": "the same daemon" is these.
    pub daemon_pids: Vec<u32>,
    /// The time on ctxloom's clock, in seconds, at which the provider said that a usage limit lifts.
    pub limit_lifts_at: Option<u64>,
    /// How long, in seconds on ctxloom's clock, each wait before a new start was, and whether the list showed the worker at its usage
    /// limit after each.
    pub limit_waits: Vec<u64>,
    pub limit_listed: Vec<bool>,
    /// What the orchestrator's agent was answered to its last launch of a child: the tool's answer, which may be a refusal.
    pub last_launch: Option<Value>,
    /// The folder and the branch of a child, as they were when the scenario looked first.
    pub folders: BTreeMap<String, (std::path::PathBuf, String)>,
    /// The next child's start is held before its agent is launched: what is waited for is the start reaching the moment, not the agent.
    pub start_held: bool,
    /// A command of Alice's whose editor is held open: the program, and the pipe that lets the editor go.
    /// The library that a command of Alice's is to change: its folder, and how many commits it had.
    pub changing: Option<(std::path::PathBuf, usize)>,
    /// How many changes the daemon's record of the library held when a scenario last looked.
    pub record_before: usize,
    pub held_edit: Option<crate::sentences::files::HeldEdit>,
    /// The worker whose agent sent a message that claims another's name.
    pub forger: Option<String>,
    /// The runners that stood when a moment was armed to kill at, for a scenario in which another runner follows the killed one.
    pub armed_runners: Vec<u32>,
    /// A compaction in this scenario removes no guidance: the child is the one that has only what stands in its system prompt.
    pub only_the_prompt: bool,
    /// The run records the scenario made unreadable, by worker: where each lay, and its bytes, which must come back as they were.
    pub damaged: BTreeMap<String, Damaged>,
    /// The workers whose old agent runs where ctxloom cannot end it, until it exits.
    pub old_agents: std::collections::BTreeSet<String>,
    /// What `worker set-aside-record` said, which is where Alice is told the record went.
    pub aside_said: String,
    /// The request of the one-off request that was started last, as its command line gave it.
    pub one_off_request: Option<String>,
    /// The files of the project's library as the scenario wrote them, to see that nothing changed them.
    pub library_before: Vec<(std::path::PathBuf, Vec<u8>)>,
    /// A bundle that travels: its files as they were before, and the project it was sent to.
    pub travelled: Option<(
        std::collections::BTreeMap<String, Vec<u8>>,
        std::path::PathBuf,
    )>,
}

/// A run record that the scenario spoilt.
#[derive(Clone, Debug)]
pub struct Damaged {
    pub file: std::path::PathBuf,
    pub bytes: Vec<u8>,
}

/// The agent's tool that opens a child is refused on the new core until the children are built (F2), and a refused launch is waited for
/// until the backstop runs out: the scenarios that need a child are pending, and say so at once. Taken out with F2.
fn children_not_built() -> Check {
    Err(Failure::new(
        Why::OutOfSlice,
        "the agent's tool that opens a child is not built yet (F2)".to_owned(),
    ))
}

impl World {
    pub fn new() -> World {
        let mut world = World {
            d: Driver::new(),
            looking: Looking::default(),
            workers: BTreeMap::new(),
            plans: BTreeMap::new(),
            last: None,
            last_read: std::cell::Cell::new(true),
            started: Vec::new(),
            armed: Vec::new(),
            idle_due: false,
            tags: Vec::new(),
            cur: String::new(),
            extra_terminals: Vec::new(),
            expected_messages: 0,
            runs_before: 0,
            group: None,
            exit_wait: crate::driver::deadline(),
            list_wait: crate::driver::deadline(),
            daemon_pids: Vec::new(),
            limit_lifts_at: None,
            start_held: false,
            held_edit: None,
            record_before: 0,
            changing: None,
            forger: None,
            armed_runners: Vec::new(),
            only_the_prompt: false,
            damaged: BTreeMap::new(),
            old_agents: std::collections::BTreeSet::new(),
            aside_said: String::new(),
            one_off_request: None,
            library_before: Vec::new(),
            travelled: None,
            last_launch: None,
            folders: BTreeMap::new(),
            limit_waits: Vec::new(),
            limit_listed: Vec::new(),
        };
        world.role("developer").default = true;
        world
    }

    /// What the steps ahead need set before the first of them runs: a guidance that the library changes later is what the worker is
    /// launched with, and the worker is launched by an earlier step.
    pub fn prime<'a>(&mut self, steps: impl Iterator<Item = &'a str>) {
        for step in steps {
            if step.ends_with("which removes no guidance") {
                self.only_the_prompt = true;
            }
            let launched = step
                .split_once(" was launched with the guidance \"")
                .and_then(|(_, rest)| {
                    rest.split_once("\", which the library has since changed to")
                });
            if let Some((guidance, _)) = launched {
                self.role("developer").guidance = vec![guidance.to_string()];
            }
        }
    }

    // --- what the scenario sets ----------------------------------------------------------------------------------

    /// The role of that name, made at the stand-in agent if the scenario has not said otherwise.
    pub fn role(&mut self, name: &str) -> &mut RoleSpec {
        if !self.d.roles.iter().any(|r| r.name == name) {
            let role = RoleSpec::new(name, &self.d.agent_program_for(name));
            self.d.roles.push(role);
        }
        self.d
            .roles
            .iter_mut()
            .find(|r| r.name == name)
            .expect("just made")
    }

    pub fn set_setting(&mut self, key: &str, value: impl ToString) {
        self.d.settings.insert(key.into(), value.to_string());
    }

    /// The names the program is to give the workers it makes, in the order of the scenario.
    pub fn name_worker(&mut self, name: &str) {
        if !self.d.names.iter().any(|n| n == name) {
            self.d.names.push(name.to_string());
            self.d.write_names();
        }
    }

    /// What the stand-in agent of `worker` is at its start. Flushed to its file before the program runs.
    pub fn plan(&mut self, worker: &str) -> &mut Value {
        self.plans
            .entry(worker.to_string())
            .or_insert_with(|| json!({}))
    }

    pub fn agent(&self, worker: &str) -> AgentHandle {
        AgentHandle::new(&self.d.test, worker)
    }

    pub fn flush_plan(&mut self, worker: &str) -> Check {
        let plan = self.plan(worker).clone();
        self.agent(worker)
            .configure(&plan)
            .map_err(|e| wrong(e.to_string()))
    }

    // --- waiting -------------------------------------------------------------------------------------------------

    /// Waits for `count` events of kind `ev` from the agent of `worker`. A home in which nothing runs ends the wait at once.
    pub fn wait_event(
        &self,
        worker: &str,
        ev: &'static str,
        count: usize,
    ) -> Result<Vec<Value>, Failure> {
        self.wait_agent(worker, ev, move |events| {
            events.iter().filter(|e| e["ev"] == ev).count() >= count
        })
    }

    /// A command of the scenario that has ended with an error, when what is waited for was to come of it: one started and gone on,
    /// one on a terminal, or the last one run whose answer no step has read. The exit code of 3 is the answer of a one-off request
    /// whose ask nobody answered, and no error. General: every wait for what a command brings about asks this, and ends at once.
    pub fn failed_command(&self) -> Option<Ran> {
        let terminals = self
            .workers
            .values()
            .filter_map(|s| s.terminal.as_ref())
            .chain(self.extra_terminals.iter());
        let unread = self.last.clone().filter(|_| !self.last_read.get());
        self.started
            .iter()
            .filter_map(Started::peek)
            .chain(terminals.filter_map(Terminal::peek))
            .chain(unread)
            .find(|ran| {
                ran.code.is_some_and(|c| {
                    ![
                        0,
                        crate::said::CODE_UNANSWERED_ASK,
                        crate::said::CODE_USAGE_LIMIT,
                    ]
                    .contains(&c)
                })
            })
    }

    /// Whether a command of the scenario that was started, or is on a terminal, still runs: while one does, "nothing runs" is not
    /// so, whatever the lists of processes show of it in the middle of its start.
    fn a_command_runs(&self) -> bool {
        let terminals = self
            .workers
            .values()
            .filter_map(|s| s.terminal.as_ref())
            .chain(self.extra_terminals.iter());
        self.started
            .iter()
            .any(|s| crate::driver::is_running(s.pid()))
            || terminals.into_iter().any(Terminal::busy)
    }

    /// The failure that `ran` is for a wait that was for `what`: it quotes the command, its exit code and what it said.
    pub fn failure_of(ran: &Ran, what: &str) -> Failure {
        let text = format!(
            "`{}` ended with exit code {} before {what} could come of it; it said: {}",
            ran.line,
            ran.code.unwrap_or(-1),
            ran.said().trim_end()
        );
        // On a terminal both streams are one, so the words are looked for in what was said as a whole.
        let said = ran.said();
        let why =
            if said.contains("unrecognized subcommand") || said.contains("unexpected argument") {
                Why::NotBuilt
            } else {
                Why::Wrong
            };
        Failure::new(why, text)
    }

    pub fn wait_agent(
        &self,
        worker: &str,
        what: &str,
        ready: impl Fn(&[Value]) -> bool,
    ) -> Result<Vec<Value>, Failure> {
        self.agent(worker)
            .wait_checked(what, ready, || {
                // Looked at in this order: one that ends between the two looks was running at the first, and is seen ended at the second.
                let running = self.a_command_runs();
                if let Some(ran) = self.failed_command() {
                    return Some(Self::failure_of(&ran, what).to_string());
                }
                if running {
                    return None;
                }
                self.d
                    .assert_something_runs(what)
                    .err()
                    .map(|f| f.to_string())
            })
            .map_err(|text| match Why::of_message(&text) {
                Some(why) => Failure::new(
                    why,
                    text.split_once("] ")
                        .map_or(text.clone(), |(_, rest)| rest.to_string()),
                ),
                None => wrong(text),
            })
    }

    // --- workers ---------------------------------------------------------------------------------------------------

    /// Alice starts a worker of her own: `ctxloom-next run ROLE` in a terminal, and waits for the agent to be ready.
    pub fn start_own(&mut self, name: &str, role: &str) -> Check {
        self.name_worker(name);
        self.role(role);
        self.flush_plan(name)?;
        let terminal = self.d.terminal(&["run".into(), role.into()])?;
        let worker = Worker {
            own: true,
            orchestrator: None,
            role: role.into(),
            terminal: Some(terminal),
        };
        // The worker is in the world while its agent is waited for, so that the wait sees the terminal's command end.
        self.workers.insert(name.into(), worker);
        let ready = self.wait_event(name, "ready", self.runs_of(name).len() + 1);
        if ready.is_err() {
            self.workers.remove(name);
        }
        ready.map(|_| ())
    }

    /// As [`World::start_own`], for a run that may be refused: the terminal is kept when its command ends before the agent is
    /// ready, so that what it said is there to read, and the wait ends at once with no error. A refusal is a check's, not a step's.
    pub fn start_own_asking(&mut self, name: &str, role: &str) -> Check {
        self.start_own_with(name, role, &[])
    }

    /// As [`World::start_own_asking`], with the options `flags` after the role (`--degraded`).
    pub fn start_own_with(&mut self, name: &str, role: &str, flags: &[&str]) -> Check {
        self.name_worker(name);
        self.role(role);
        self.flush_plan(name)?;
        let mut words: Vec<String> = vec!["run".into(), role.into()];
        words.extend(flags.iter().map(|f| (*f).to_owned()));
        let terminal = self.d.terminal(&words)?;
        self.workers.insert(
            name.into(),
            Worker {
                own: true,
                orchestrator: None,
                role: role.into(),
                terminal: Some(terminal),
            },
        );
        match self.wait_event(name, "ready", self.runs_of(name).len() + 1) {
            Ok(_) => Ok(()),
            Err(failure) => {
                let ended = self
                    .workers
                    .get(name)
                    .and_then(|s| s.terminal.as_ref())
                    .is_some_and(|t| t.peek().is_some());
                if ended {
                    Ok(())
                } else {
                    Err(failure)
                }
            }
        }
    }

    /// Alice resumes a worker in a terminal of her own that is not the worker's: the command is waited for to its end, and what it said and
    /// how it ended is the last command's, as a refusal is read. A resume that was not refused does not end: its agent runs on the
    /// terminal, which is kept, and the last command says it had not ended.
    pub fn resume_from_another_terminal(&mut self, name: &str) -> Check {
        self.cur = name.to_string();
        let terminal = self
            .d
            .terminal(&["worker".into(), "resume".into(), name.into()])?;
        let pid = terminal.child.id();
        let ended = self.d.wait_gone(pid, crate::agent_handle::deadline());
        let ran = ended
            .then(|| terminal.ended(crate::agent_handle::deadline()))
            .flatten()
            .unwrap_or_else(|| crate::driver::Ran {
                line: terminal.line.clone(),
                code: None,
                signal: None,
                stdout: terminal.screen(),
                stderr: String::new(),
            });
        if !ended {
            self.extra_terminals.push(terminal);
        }
        // A terminal shows what a command prints on both streams on one screen: a refusal is read where a refusal is printed.
        self.last = Some(crate::driver::Ran {
            stderr: ran.stdout,
            stdout: String::new(),
            ..ran
        });
        self.last_read.set(false);
        Ok(())
    }

    /// T4. A check that something happened once, and not twice, cannot see a repeat that is still on its way: this gives one the time that
    /// a retry of the program takes to come (its first wait after a lost report is a second). `[inferred]` There is no event to wait
    /// for the absence of one: this is the one wait of the harness that is a time.
    pub fn settle(&self) {
        std::thread::sleep(Duration::from_millis(1500));
    }

    /// The worker that stands for "an orchestrator" when a scenario names none.
    pub fn some_orchestrator(&mut self) -> Result<String, Failure> {
        if let Some((name, _)) = self.workers.iter().find(|(_, s)| s.own) {
            return Ok(name.clone());
        }
        // Not the default role: a scenario about a role's rules (its prompts off) must not meet them in the orchestrator.
        let name = "calm-amber-wren".to_string();
        self.start_own(&name, "planner")?;
        Ok(name)
    }

    /// An orchestrator's agent launches a child with its tool, and the child's agent comes up. `of` is the orchestrator.
    pub fn launch_child(&mut self, name: &str, of: Option<&str>, role: &str, task: &str) -> Check {
        self.launch_child_with(name, of, role, task, true)
    }

    /// As [`World::launch_child`]; `wait_ready` is false for a child whose agent is meant never to say that it is ready.
    pub fn launch_child_with(
        &mut self,
        name: &str,
        of: Option<&str>,
        role: &str,
        task: &str,
        wait_ready: bool,
    ) -> Check {
        children_not_built()?;
        self.role(role);
        let orchestrator = match of {
            Some(o) if self.workers.contains_key(o) => o.to_string(),
            Some(o) => {
                self.start_own(o, "developer")?;
                o.to_string()
            }
            None => self.some_orchestrator()?,
        };
        // After the orchestrator's: the program gives the names in the order the workers are made, and the orchestrator's came first.
        self.name_worker(name);
        self.flush_plan(name)?;
        let before = self.runs_of(name).len();
        self.agent(&orchestrator)
            .order(&json!({"op":"mcp","server":"","tool":"child_launch","args":{"role":role,"task":task},"label":format!("launch-{name}")}))
            .map_err(|e| wrong(e.to_string()))?;
        self.wait_agent(&orchestrator, "have the answer to child_launch", |ev| {
            ev.iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == format!("launch-{name}"))
        })?;
        if std::mem::take(&mut self.start_held) {
            self.d
                .wait_held(&crate::driver::layout::moments::before_launch(name), 1)?;
        } else if wait_ready {
            self.wait_event(name, "ready", before + 1)?;
        } else {
            self.wait_event(name, "start", before + 1)?;
        }
        self.workers.insert(
            name.into(),
            Worker {
                own: false,
                orchestrator: Some(orchestrator),
                role: role.into(),
                terminal: None,
            },
        );
        Ok(())
    }

    /// As [`World::launch_child`], for a launch that may be refused: the tool's answer is kept in `last_launch`, and the child's
    /// agent is waited for only when the answer is no refusal.
    pub fn try_launch_child(&mut self, name: &str, role: &str, task: &str) -> Check {
        children_not_built()?;
        self.role(role);
        let orchestrator = self.some_orchestrator()?;
        self.name_worker(name);
        self.flush_plan(name)?;
        // "No agent was started" is of what this ask brought about: the orchestrator's own is not.
        self.runs_before = self.workers.keys().map(|s| self.runs_of(s).len()).sum();
        let label = format!("launch-{name}");
        self.agent(&orchestrator)
            .order(&json!({"op":"mcp","server":"","tool":"child_launch","args":{"role":role,"task":task},"label":label}))
            .map_err(|e| wrong(e.to_string()))?;
        let wanted = label.clone();
        let events = self.wait_agent(
            &orchestrator,
            "have the answer to child_launch",
            move |ev| {
                ev.iter()
                    .any(|e| e["ev"] == "mcp-answered" && e["label"] == wanted)
            },
        )?;
        let answer = events
            .into_iter()
            .rev()
            .find(|e| e["ev"] == "mcp-answered" && e["label"] == label)
            .unwrap_or_default();
        let refused = answer["is_error"] == true || answer.get("error").is_some();
        self.last_launch = Some(answer);
        self.cur = orchestrator.clone();
        if !refused {
            self.wait_event(name, "ready", 1)?;
            self.workers.insert(
                name.into(),
                Worker {
                    own: false,
                    orchestrator: Some(orchestrator),
                    role: role.into(),
                    terminal: None,
                },
            );
        }
        Ok(())
    }

    /// The folder the newest agent of `worker` works in, as it says.
    pub fn folder_of(&self, worker: &str) -> Option<std::path::PathBuf> {
        self.agent(worker)
            .events_of("start")
            .last()
            .and_then(|e| e["cwd"].as_str().map(std::path::PathBuf::from))
    }

    // --- commands ------------------------------------------------------------------------------------------------

    /// Runs a command as a scenario writes it: `ctxloom ...` is the program under test.
    pub fn cmd(&mut self, line: &str) -> Check {
        let words = split_words(line).ok_or_else(|| wrong(format!("not a command: {line}")))?;
        let args = match words.split_first() {
            Some((first, rest)) if first == "ctxloom" => rest.to_vec(),
            _ => return Err(wrong(format!("not a command of ctxloom: {line}"))),
        };
        // A stop of the daemon is what makes the daemon that serves now a daemon that was seen: what has exited is the one that did.
        if args.starts_with(&["daemon".to_owned(), "stop".to_owned()])
            && self.daemon_pids.is_empty()
        {
            self.daemon_pids = self.d.daemons().into_iter().map(|p| p.pid).collect();
        }
        let ran = self.d.run(&with_text(args))?;
        self.last = Some(ran);
        self.last_read.set(false);
        Ok(())
    }

    pub fn start_cmd(&mut self, line: &str) -> Check {
        let words = split_words(line).ok_or_else(|| wrong(format!("not a command: {line}")))?;
        let args = words.get(1..).unwrap_or_default().to_vec();
        let started = self.d.start(&with_text(args))?;
        self.started.push(started);
        Ok(())
    }

    /// Until the command that was started last has ended, or `within` has passed.
    pub fn wait_last_started_ended(&self, within: Duration) {
        let began = Instant::now();
        while began.elapsed() < within && self.started.last().is_some_and(|s| s.peek().is_none()) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn last(&self) -> Result<&Ran, Failure> {
        self.last_read.set(true);
        self.last
            .as_ref()
            .ok_or_else(|| wrong("no command was run"))
    }

    /// The last command, which said something: a command that printed nothing at all is one the program does not have yet.
    pub fn said(&self) -> Result<&Ran, Failure> {
        let ran = self.last()?;
        if crate::said::not_a_command(ran) {
            return Err(Failure::new(
                Why::NotBuilt,
                format!(
                    "`{}` printed nothing that is its own (code {:?}): the program has no such command yet: {}",
                    ran.line,
                    ran.code,
                    ran.stderr.lines().next().unwrap_or_default()
                ),
            ));
        }
        Ok(ran)
    }

    // --- what an agent saw ---------------------------------------------------------------------------------------

    /// The lives of the agent of `worker`, in the order they began.
    pub fn runs_of(&self, worker: &str) -> Vec<Run> {
        runs_from(&self.agent(worker).events())
    }

    // --- time, and what lives -----------------------------------------------------------------------------------

    /// Time passes on ctxloom's clock, when something sleeps on it. Nothing asleep, or nothing running, is a missing daemon.
    pub fn pass(&self, by: Duration) -> Check {
        self.d
            .assert_something_runs(&format!("a sleeper on the clock to pass {by:?}"))?;
        let clock = self.d.clock.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(clock.wait_for_sleepers(1));
        });
        match rx.recv_timeout(crate::agent_handle::deadline()) {
            Ok(Ok(())) => {}
            _ => {
                return Err(no_daemon(
                    "nothing sleeps on ctxloom's clock, so no time can be waited out",
                ))
            }
        }
        self.d
            .clock
            .advance(by)
            .map(|_| ())
            .map_err(|e| wrong(e.to_string()))
    }

    /// As [`World::pass`], for a step that follows one that returned on an agent's event (an ask, a limit): the program may not have
    /// recorded yet what the time is to pass for, and another sleeper on the clock is no proof that it has. The clock moves when a
    /// sleeper waits for a moment that the move reaches or falls one second short of (the alarm of what was recorded), and the wait for
    /// it is bounded by the lists' deadline.
    pub fn pass_asleep(&mut self, by: Duration) -> Check {
        use worker_ports::Clock;
        let until = Instant::now() + self.list_wait;
        loop {
            let now = self.d.clock.now();
            let reach = now.since_epoch() + by + Duration::from_secs(1);
            if self
                .d
                .clock
                .dues()
                .iter()
                .any(|due| due.since_epoch() > now.since_epoch() && due.since_epoch() <= reach)
            {
                return self.pass(by);
            }
            if Instant::now() >= until {
                return Err(wrong(format!(
                    "nothing sleeps on ctxloom's clock for the time that was to pass ({by:?}): the program has not set the alarm that it is for"
                )));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The clock moves to the moment that the program says it starts the agent of `worker` again (the list's "starts again"), passing
    /// any sleeper that is earlier on the way, and to no other: until `done`, or until the lists' deadline, which leaves what is not
    /// there unstarted. Nothing moves while the program has said no moment.
    pub fn pass_to_said_start(&mut self, worker: &str, done: impl Fn(&World) -> bool) -> Check {
        use worker_ports::Clock;
        let until = Instant::now() + self.list_wait;
        loop {
            if done(self) {
                return Ok(());
            }
            let row = self.worker_row(worker)?;
            if let (true, Some(at)) = (row.kind == "starts-again", row.at) {
                let said = Duration::from_secs(at);
                if said <= self.d.clock.now().since_epoch() {
                    return Ok(());
                }
                let due = self
                    .d
                    .clock
                    .next_due()
                    .filter(|due| due.since_epoch() < said + Duration::from_secs(1));
                if let Some(due) = due {
                    self.d.clock.set(due).map_err(|e| wrong(e.to_string()))?;
                    continue;
                }
            }
            if Instant::now() >= until {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Time passes on ctxloom's clock to each moment at which the program says it starts the worker's agent again, one after the other,
    /// until `total` has passed: the waits of a program that is tried again are then its own, and not the size of a step of the
    /// scenario. Nothing moves the clock before the program has recorded the crash that the next wait follows (the worker list says
    /// `starts again` for a moment later than the one before): a crash that is recorded later is recorded at a later moment, and the wait that
    /// follows it is that much longer. The moment is the program's own, to the millisecond, as the sleeper it set for it shows on the
    /// clock; a sleeper that is earlier (the alarm clock's own pause) is passed first, and a clock that is not moved past what the
    /// program said is not moved to the wrong one.
    pub fn pass_each_wait(&mut self, worker: &str, total: Duration) -> Check {
        use worker_ports::Clock;
        self.d
            .assert_something_runs(&format!("a sleeper on the clock to pass {total:?}"))?;
        let end = self
            .d
            .clock
            .now()
            .checked_add(total)
            .ok_or_else(|| wrong("the time overflows"))?;
        let mut last_said = 0;
        loop {
            let now = self.d.clock.now();
            if now >= end {
                return Ok(());
            }
            // What the program says: when it will start the agent again, after a crash it has recorded.
            let looked = Instant::now();
            let row = loop {
                let row = self.worker_row(worker)?;
                if row.kind == "given-up" {
                    return self.pass(end.since_epoch().saturating_sub(now.since_epoch()));
                }
                if row.kind == "starts-again" && row.at.is_some_and(|at| at > last_said) {
                    break row;
                }
                // After a restart: when the program has recorded the end of every run of the worker and has set the alarm for giving the
                // worker up, no start is due (the worker is given up when the time comes, which the clock's own moving brings): the rest
                // of the time passes at once.
                let started = self.agent(worker).events_of("start").len();
                if last_said > 0 && {
                    let runs = self.worker_info(worker)?.runs;
                    runs.len() >= started && runs.iter().all(|r| r.until.is_some())
                } {
                    let row = self.worker_row(worker)?;
                    if row.kind == "starts-again" && row.at.is_some_and(|at| at > last_said) {
                        break row;
                    }
                    // A run's end and the restart that follows it are written one after the other: lists that show every run ended and
                    // no start due may be between the two. What says that none is due is the program's alarm for giving the worker up,
                    // which is on the clock within a second of the end of the time (the scenarios end the time just before it, or just
                    // after it). [inferred]
                    let near = end.since_epoch().saturating_sub(Duration::from_secs(1));
                    if self
                        .d
                        .clock
                        .dues()
                        .iter()
                        .any(|due| due.since_epoch() >= near)
                    {
                        return self.pass(end.since_epoch().saturating_sub(now.since_epoch()));
                    }
                }
                if looked.elapsed() > crate::agent_handle::deadline() {
                    return Err(wrong(format!(
                        "{worker} does not say when it starts again: its state is {}",
                        row.state
                    )));
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            let said = Duration::from_secs(row.at.unwrap_or(0));
            let before = self.agent(worker).events_of("start").len();
            runs_within_bounds(worker, before)?;
            // The sleeper that is the program's own for this moment is waited for, and an earlier one is passed on the way.
            let to = loop {
                let due = self.d.clock.next_due();
                if let Some(due) = due.filter(|d| d.since_epoch() < said + Duration::from_secs(1)) {
                    break due;
                }
                if looked.elapsed() > crate::agent_handle::deadline() {
                    return Err(wrong(format!(
                        "nothing sleeps on the clock for the time {worker} says it starts again"
                    )));
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let to = if to < end { to } else { end };
            self.d.clock.set(to).map_err(|e| wrong(e.to_string()))?;
            if to.since_epoch() >= said {
                if to >= end {
                    return Ok(());
                }
                self.wait_event(worker, "start", before + 1)?;
                last_said = said.as_secs();
            }
        }
    }

    /// The processes of the worker's runner: `ctxloom-next runner <worker> ...`.
    pub fn runner_of(&self, worker: &str) -> Vec<u32> {
        let named: Vec<u32> = self
            .d
            .runs("runner")
            .into_iter()
            .filter(|p| p.argv.iter().any(|a| a == worker))
            .map(|p| p.pid)
            .collect();
        if named.is_empty() {
            // A worker that Alice types into has its runner in the process of her terminal, which names no worker: it is the one that
            // holds the worker's lock; failing that, her own terminal's process.
            let held = crate::places::runner_lock(self, worker)
                .map(|lock| lock_holders(&lock))
                .unwrap_or_default();
            if !held.is_empty() {
                return held;
            }
            if let Some(terminal) = self.workers.get(worker).and_then(|s| s.terminal.as_ref()) {
                let own = terminal.child.id();
                if crate::driver::is_running(own) {
                    return vec![own];
                }
            }
        }
        named
    }

    pub fn signal(pids: &[u32], signal: i32) {
        for pid in pids {
            // SAFETY: a plain signal to a process of this test home, found by its environment or its command.
            unsafe { libc::kill(i32::try_from(*pid).unwrap_or(0), signal) };
        }
    }

    pub fn require_runner(&self, worker: &str) -> Result<Vec<u32>, Failure> {
        let pids = self.runner_of(worker);
        if pids.is_empty() {
            return Err(no_daemon(format!("no runner of {worker} runs: `ctxloom-next runner {worker} ...` is not in the process list")));
        }
        Ok(pids)
    }

    /// The time on ctxloom's clock, in whole seconds.
    pub fn now_secs(&self) -> u64 {
        use worker_ports::Clock;
        self.d.clock.now().since_epoch().as_secs()
    }

    pub fn check_that(&self, holds: bool, what: impl FnOnce() -> String) -> Check {
        expect(holds, what)
    }

    pub fn undecided(&self, what: &str) -> Check {
        Err(undecided(what))
    }
}

impl Default for World {
    fn default() -> Self {
        World::new()
    }
}

/// The lives of an agent from its events: a `start` begins one, each later event of that process belongs to it.
/// The most runs of one worker that a scenario that moves the clock may see: a worker that is started over and over while time passes
/// (688 once; the rows that give a worker up after growing waits start 21) is a program that crashes in a loop, and the scenario ends instead of waiting out every wait.
const MOST_RUNS: usize = 40;

fn runs_within_bounds(worker: &str, runs: usize) -> Check {
    expect(runs <= MOST_RUNS, || {
        format!("{runs} runs of {worker} were started while time passed, more than the {MOST_RUNS} that a scenario may see: its agent is started over and over")
    })
}

pub fn runs_from(events: &[Value]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for event in events {
        let pid = event["pid"].as_u64().unwrap_or(0);
        if event["ev"] == "start" {
            runs.push(Run {
                pid,
                args: event["args"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default(),
                ..Run::default()
            });
            continue;
        }
        if event["ev"] == "cleared" {
            // A clear that was typed: the same process goes on in a new conversation, which is a life of its own here.
            if let Some(old) = runs.iter().rev().find(|r| r.pid == pid) {
                let next = Run {
                    pid,
                    args: old.args.clone(),
                    ready: true,
                    ..Run::default()
                };
                runs.push(next);
            }
            continue;
        }
        let Some(run) = runs.iter_mut().rev().find(|r| r.pid == pid) else {
            continue;
        };
        let text = event["text"].as_str().map(String::from);
        match event["ev"].as_str().unwrap_or("") {
            "received" => {
                for message in text.iter().flat_map(|t| crate::said::given(t)) {
                    run.received.push(message.body.clone());
                    run.messages.push(message);
                }
            }
            "guidance" => run.guidance.extend(text),
            "given" => run.given_by_hook.extend(text),
            "turn-begun" => run.turns.push(
                event["texts"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            "turn-continued" => run.continued.push(
                event["texts"]
                    .as_array()
                    .map(|a| {
                        // What the agent was given is a message in a tag; what the scenario says is the words in it.
                        a.iter()
                            .filter_map(Value::as_str)
                            .flat_map(|t| match crate::said::given(t).as_slice() {
                                [] => vec![t.to_owned()],
                                found => found.iter().map(|m| m.body.clone()).collect(),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            "exiting" => run.exited = true,
            "ready" => run.ready = true,
            _ => {}
        }
    }
    runs
}

/// A command line split into words as a shell does: single and double quotes group, nothing else is special.
pub fn split_words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let (mut current, mut quote, mut any) = (String::new(), None, false);
    for c in line.chars() {
        match (quote, c) {
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (Some(q), c) if c == q => quote = None,
            (None, c) if c.is_whitespace() => {
                if any {
                    words.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            (_, c) => {
                current.push(c);
                any = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    if any {
        words.push(current);
    }
    Some(words)
}

#[cfg(test)]
#[path = "world.test.rs"]
mod tests;

/// A command that a scenario runs is one whose words it reads (what it reads as data it asks for with `json`, which sets the
/// format itself): where the scenario gave no `--format`, it is given `--format text`, since standard output is no terminal
/// here, and json is what the program then prints.
fn with_text(mut args: Vec<String>) -> Vec<String> {
    if !args
        .iter()
        .any(|a| a == "--format" || a.starts_with("--format="))
    {
        args.extend(["--format".into(), "text".into()]);
    }
    args
}

/// The processes that hold a lock on `file`, by the system's own list of locks.
fn lock_holders(file: &std::path::Path) -> Vec<u32> {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(inode) = std::fs::metadata(file).map(|m| m.ino()) else {
        return Vec::new();
    };
    let wanted = format!(":{inode} ");
    std::fs::read_to_string("/proc/locks")
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(&wanted))
        .filter_map(|line| line.split_whitespace().nth(4)?.parse::<u32>().ok())
        .collect()
}
