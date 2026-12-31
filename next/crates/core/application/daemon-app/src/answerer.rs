//! The runner's door: what a runner asks of its daemon over NATS (`runner-wire`), answered from the worker's events and its commands.
//! Who asks is the worker that its runner names, set into the command by the daemon, never taken from the words of the request.
//! A request that changes something is the command under the request's call id, so a repeat changes nothing twice.

use angzarr_embedded::Answer;
use futures::future::BoxFuture;
use futures::FutureExt as _;
use runner_wire::wire::{
    ChildCleared, ChildClosed, ChildOpened, ChildStopped, ClearChild, CloseChild, NothingToStart,
    OpenChild, Order, RecordDamaged, RunEndedUnrecorded, SendMessage, Sent, StopChild, Text,
    TextHeld, Told, WhatToStart, WorkerInfo, Workers,
};
use runner_wire::{DaemonAnswers, Refusal, ToStart, Who};
use words::domain::Way as WordsWay;
use words::wire::Way as WireWay;
use worker::domain::{
    Caller, ClearWorkerRefuses, Origin, SendToWorkerRefuses, StopWorkerRefuses, WorkerClient,
};
use worker_list::list;
use worker_ports::StateKind;

use crate::child_told::{child_told, Works};
use crate::closing::Unclosable;
use crate::core::{agent_call, command_id, text_of, Core, Denied, Opening};
use crate::shop::{root, LIMIT};
use crate::work::{stamp, worker_of};

/// The runner's door to the daemon.
#[derive(Clone)]
pub struct Answerer {
    core: Core,
}

fn agent(worker: &str) -> Caller {
    Caller {
        origin: Origin::Agent,
        worker: worker.to_owned(),
    }
}

fn unavailable(why: impl ToString) -> Refusal {
    Refusal::Unavailable {
        why: why.to_string(),
    }
}

fn no_worker(worker: &str) -> Refusal {
    Refusal::NoSuchWorker {
        worker: worker.to_owned(),
    }
}

fn way_of(way: i32) -> WordsWay {
    match WireWay::try_from(way).unwrap_or(WireWay::Wake) {
        WireWay::Steer => WordsWay::Steer,
        WireWay::Urgent => WordsWay::Urgent,
        WireWay::Interrupt => WordsWay::Interrupt,
        WireWay::Unspecified | WireWay::Wake => WordsWay::Wake,
    }
}

/// The first words of a task, as the title of the child that does it: no more than eight words and sixty characters.
fn title_of(task: &str) -> String {
    let words: Vec<&str> = task.split_whitespace().take(8).collect();
    words.join(" ").chars().take(60).collect()
}

fn denied(denied: Denied) -> Refusal {
    match denied {
        Denied::Config(refusal) => match refusal {
            worker_ports::Refusal::NoSuchRole { role, .. } => Refusal::NoSuchRole { role },
            worker_ports::Refusal::NoContainer { role } => Refusal::NoContainer { role },
            worker_ports::Refusal::PromptsOff { role } => Refusal::PromptsOff { role },
            other => unavailable(format!("{other:?}")),
        },
        Denied::NoSuchRole(role) => Refusal::NoSuchRole { role },
        Denied::NoContainer(role) => Refusal::NoContainer { role },
        Denied::PromptsOff(role) => Refusal::PromptsOff { role },
        Denied::NoOrchestrator(worker) => Refusal::NoOrchestrator { worker },
        Denied::OrchestratorClosed(worker) => Refusal::WorkerClosed { worker },
        Denied::NoWorktree(worker) => Refusal::NoWorktree { worker },
        Denied::TooLarge { what, size, limit } => Refusal::TooLarge { what, size, limit },
        Denied::IdUsed(id) => Refusal::IdUsed { id },
        Denied::Unavailable(why) => unavailable(why),
    }
}

/// What the list says of a worker, in a word.
fn said(kind: StateKind) -> &'static str {
    match kind {
        StateKind::Starting => "starting",
        StateKind::Working => "working",
        StateKind::Idle => "idle",
        StateKind::WaitsForYou => "waits for you",
        StateKind::StartsAgain => "starts again",
        StateKind::UsageLimit => "usage limit",
        StateKind::Stopping => "stopping",
        StateKind::Stopped => "stopped",
        StateKind::GivenUp => "given up",
        StateKind::NotReachable => "not reachable",
    }
}

/// The agent's call as the daemon holds it: the worker's own, so that no other worker's id is this one's.
fn scoped(who: Who) -> Who {
    Who {
        call: agent_call(&who.worker, &who.call),
        worker: who.worker,
    }
}

impl Answerer {
    pub fn new(core: Core) -> Answerer {
        Answerer { core }
    }

    async fn start(&self, who: Who, ask: WhatToStart) -> Result<ToStart, Refusal> {
        let worker = worker_of(&ask.run);
        if who.worker != worker {
            return Err(no_worker(&who.worker));
        }
        let nothing = |why: &str| {
            Ok(ToStart::Nothing(NothingToStart {
                why: why.to_owned(),
            }))
        };
        let facts = self.core.facts(worker).await.map_err(unavailable)?;
        if !facts.opened {
            return Err(no_worker(worker));
        }
        if facts.live() != Some(ask.run.as_str()) {
            return nothing("another run took its place, or this one has ended");
        }
        if facts.stopped || facts.closing || facts.closed {
            return nothing("the worker was stopped");
        }
        // The guidance is the role's as it is now: a worker that is resumed goes on with what the role says today.
        let mut loadout = facts.loadout.clone();
        // Whether the person has agreed to the project is the daemon's to say, at every start: a role that cannot be read now is not
        // trusted, whatever it was at the opening.
        loadout.trusted = false;
        match self.core.judge_start(&facts).await {
            Ok(admitted) => {
                loadout.guidance = admitted.guidance;
                loadout.fragments = admitted.fragments;
                // What the role gave when the worker was opened and does not give now: the person's inbox says that it goes on without
                // it. A change that loses nothing is not said.
                let lost = crate::items::lost_since(&loadout.items, &admitted.items);
                if !lost.is_empty() {
                    let changes = crate::items::changed_since(&loadout.items, &admitted.items);
                    let said = [lost, changes].concat().join("; ");
                    let text = format!(
                        "{worker} goes on without what it was opened with: {said}. Put it back in the library, or close the worker and open it again; resume it to have what the role gives now"
                    );
                    if let Err(e) = self.core.work.tell_start_noted(&ask.run, &text).await {
                        self.core.work.log(
                            "a start that goes on without something could not be told",
                            &e,
                        );
                    }
                }
                loadout.items = admitted.items.iter().map(crate::items::record).collect();
                loadout.trusted = admitted.trusted;
                // What the worker runs is what it was opened with, but for a project's permissions, which count only while she trusts it.
                loadout.settings = admitted.role.settings.clone().unwrap_or_default();
                loadout.prompts_on = !admitted.prompts_off;
            }
            // Nothing starts that the role does not allow now: the person is told why, and what to do.
            Err(refusal) => {
                let (ending, why) = refused_words(worker, &refusal);
                if let Err(e) = self
                    .core
                    .work
                    .tell_never_began(&ask.run, ending, &why)
                    .await
                {
                    self.core
                        .work
                        .log("a start that did not go on could not be told", &e);
                }
                return nothing(match ending {
                    words::domain::Ending::GuardLost => "a guard cannot be carried by the program",
                    _ => "the role is refused now",
                });
            }
        }
        if facts.child {
            let (folder, branch) = (facts.folder(), loadout.branch.clone());
            let works = match branch.is_empty() {
                true => Works::SameFolder { folder: &folder },
                false => Works::OwnTree {
                    folder: &folder,
                    branch: &branch,
                },
            };
            loadout.guidance = child_told(worker, &facts.orchestrator, &works, &loadout.guidance);
        }
        let texts = facts
            .texts_for(&ask.run)
            .iter()
            .map(crate::default_post_to_run::wire_text)
            .collect();
        let times = self.core.work.outside.config.times();
        Ok(ToStart::Order(Order {
            loadout: Some(words::wire::Loadout::from(loadout)),
            resume: facts.resume.get(&ask.run).cloned().unwrap_or_default(),
            texts,
            cut: facts.cut_for(&ask.run),
            ask_wait_seconds: times.as_ref().map_or(300, |t| t.ask_wait.as_secs()),
            // The old runner reads it, and the old core goes: ten minutes, as its setting was.
            turn_wait_seconds: 600,
        }))
    }

    async fn record_damaged(&self, who: Who, ask: RecordDamaged) -> Result<Told, Refusal> {
        use words::domain::Ending;
        if who.worker != worker_of(&ask.run) {
            return Err(no_worker(&who.worker));
        }
        // What the person reads: where it is, what was said of it, and what is to be done or waited for.
        let (ending, why) = match ask.ending {
            62 => (
                Ending::OldAgentRuns,
                format!(
                    "an agent of an earlier run of {worker} still runs where ctxloom cannot end it ({place}: {problem}); {worker} goes on when it has exited, which is looked for again after a wait",
                    worker = who.worker,
                    place = ask.file,
                    problem = ask.problem
                ),
            ),
            63 => (
                Ending::GuardLost,
                format!(
                    "{worker} did not go on, because a hook that can forbid something, brought by a companion, cannot be carried by its program ({problem}). Change the companion, or allow it for this role in your own settings (guards.allow-lost-for), and resume the worker",
                    worker = who.worker,
                    problem = ask.problem
                ),
            ),
            64 => (
                Ending::StartRefused,
                format!(
                    "{worker} did not go on, because what its role brings changed after ctxloom judged it, each time it was judged again ({problem}). Put the files as they should be, and resume the worker",
                    worker = who.worker,
                    problem = ask.problem
                ),
            ),
            _ => (
                Ending::RecordDamaged,
                format!(
                    "the run record of {worker} cannot be opened ({file}): {problem}; it is left as it is, and nothing starts until it is set aside: ctxloom worker set-aside-record {worker}",
                    worker = who.worker,
                    file = ask.file,
                    problem = ask.problem
                ),
            ),
        };
        self.core
            .work
            .tell_never_began(&ask.run, ending, &why)
            .await
            .map_err(unavailable)?;
        Ok(Told {})
    }

    async fn run_ended_unrecorded(
        &self,
        who: Who,
        ask: RunEndedUnrecorded,
    ) -> Result<Told, Refusal> {
        use words::domain::Ending;
        if who.worker != worker_of(&ask.run) {
            return Err(no_worker(&who.worker));
        }
        // What a run can end as when it cannot say so itself: only what an agent's exit and a stop are.
        let ending = match ask.ending {
            1 => Ending::Exited,
            2 => Ending::Killed,
            3 => Ending::Stopped,
            _ => return Err(unavailable("an end that a run cannot tell by this")),
        };
        self.core
            .work
            .tell_run_ended_unrecorded(&ask.run, ending, ask.code, ask.signal)
            .await
            .map_err(unavailable)?;
        Ok(Told {})
    }

    async fn open_child(&self, who: Who, ask: OpenChild) -> Result<ChildOpened, Refusal> {
        let who = scoped(who);
        let opening = Opening::Child {
            orchestrator: who.worker.clone(),
            directory: (!ask.directory.is_empty()).then(|| ask.directory.clone().into()),
            task: ask.task.clone(),
            title: title_of(&ask.task),
        };
        let task = text_of(&who.call, &ask.task, WordsWay::Wake, &who.worker);
        let opened = self
            .core
            .open(&who.call, &ask.role, opening, Some(task))
            .await
            .map_err(denied)?;
        // What the orchestrator is told of how the child was opened is in the answer of its tool, which it reads in the turn it is in:
        // no message of its own, and no turn that it did not ask for.
        Ok(ChildOpened {
            worker: opened.name,
            notes: opened.loadout.notes,
        })
    }

    async fn send_message(&self, who: Who, ask: SendMessage) -> Result<Sent, Refusal> {
        let who = scoped(who);
        // [inferred] On the host an agent may write to any worker; what a contained one may reach (its orchestrator, its children and
        // whoever wrote to it first) is for the day containers can be had.
        let text = text_of(&who.call, &ask.text, way_of(ask.way), &who.worker);
        self.core.fits(&ask.to, &text).await.map_err(denied)?;
        let answer = self
            .core
            .send(&who.call, &ask.to, text, agent(&who.worker))
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(_) => Ok(Sent { message: who.call }),
            Answer::Refused(SendToWorkerRefuses::NoSuchWorker(_)) => Err(no_worker(&ask.to)),
            Answer::Refused(SendToWorkerRefuses::IsClosed(_)) => {
                Err(Refusal::WorkerClosed { worker: ask.to })
            }
        }
    }

    fn stop_by(&self) -> angzarr_embedded::Timestamp {
        let now = self.core.work.outside.clock.now();
        stamp(now.checked_add(self.core.work.stop_wait()).unwrap_or(now))
    }

    async fn stop_child(&self, who: Who, ask: StopChild) -> Result<ChildStopped, Refusal> {
        let who = scoped(who);
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        let answer = WorkerClient::new(shop)
            .stop_worker(root(&ask.worker))
            .caller(agent(&who.worker))
            .stop_by(self.stop_by())
            .send(
                command_id(&who.call, &format!("stop/{}", ask.worker)),
                LIMIT,
            )
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(accepted) => {
                // Told when the run has taken the stop, so that nothing after the answer can overtake it.
                let wished = accepted
                    .events()
                    .map_err(unavailable)?
                    .iter()
                    .find_map(|e| match e {
                        worker::domain::WorkerEvent::StopWished(s) => Some(s.run.clone()),
                        _ => None,
                    });
                if let Some(run) = wished {
                    self.core.stop_taken(&run).await;
                }
                Ok(ChildStopped { worker: ask.worker })
            }
            Answer::Refused(StopWorkerRefuses::NoSuchWorker(_)) => Err(no_worker(&ask.worker)),
            Answer::Refused(StopWorkerRefuses::IsClosed(_)) => {
                Err(Refusal::WorkerClosed { worker: ask.worker })
            }
            Answer::Refused(StopWorkerRefuses::NotYourChild(_)) => {
                Err(Refusal::NotYourChild { worker: ask.worker })
            }
        }
    }

    async fn clear_child(&self, who: Who, ask: ClearChild) -> Result<ChildCleared, Refusal> {
        let who = scoped(who);
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        let answer = WorkerClient::new(shop)
            .clear_worker(root(&ask.worker))
            .caller(agent(&who.worker))
            .send(
                command_id(&who.call, &format!("clear/{}", ask.worker)),
                LIMIT,
            )
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(accepted) => {
                let run = accepted
                    .events()
                    .map_err(unavailable)?
                    .iter()
                    .find_map(|e| match e {
                        worker::domain::WorkerEvent::ClearWished(c) if !c.run.is_empty() => {
                            Some(c.run.clone())
                        }
                        _ => None,
                    });
                let taken = match &run {
                    Some(run) => self.core.clear_taken(run).await,
                    None => true,
                };
                Ok(ChildCleared {
                    worker: ask.worker,
                    waits: !taken,
                })
            }
            Answer::Refused(ClearWorkerRefuses::NoSuchWorker(_)) => Err(no_worker(&ask.worker)),
            Answer::Refused(ClearWorkerRefuses::IsClosed(_)) => {
                Err(Refusal::WorkerClosed { worker: ask.worker })
            }
            // A worker of a person has no orchestrator: no agent's child.
            Answer::Refused(
                ClearWorkerRefuses::NotYourChild(_) | ClearWorkerRefuses::NotClearable(_),
            ) => Err(Refusal::NotYourChild { worker: ask.worker }),
        }
    }

    async fn close_child(&self, who: Who, ask: CloseChild) -> Result<ChildClosed, Refusal> {
        let who = scoped(who);
        let mut closed = self
            .core
            .close_family(
                &ask.worker,
                agent(&who.worker),
                &who.call,
                ask.with_children,
            )
            .await
            .map_err(|refused| match refused {
                Unclosable::NoSuchWorker(worker) => no_worker(&worker),
                Unclosable::IsClosed(worker) => Refusal::WorkerClosed { worker },
                Unclosable::NotYourChild(worker) => Refusal::NotYourChild { worker },
                Unclosable::OpenChildren { worker, children } => {
                    Refusal::HasOpenChildren { worker, children }
                }
                Unclosable::Unavailable(why) => unavailable(why),
            })?;
        // The answer is made when the run of each closed worker has ended, as the person's is, bounded by the stop's own force: told
        // "closed" while the agent still works, the agent would go on to use a folder that is being judged for removal.
        for name in &closed {
            let _ = self.core.run_over(name).await;
        }
        // What of their worktrees was left where it is: of the workers whose run is over (one that lives still after the stop's force
        // has no answer yet).
        let mut kept = Vec::new();
        for name in &closed {
            let Ok(facts) = self.core.facts(name).await else {
                continue;
            };
            if facts.live().is_some() {
                continue;
            }
            let tree = self.core.kept_tree(name, &facts).await;
            if tree.folder.is_some() || tree.not_removed.is_some() {
                kept.push(runner_wire::wire::KeptTree {
                    worker: name.clone(),
                    folder: tree
                        .folder
                        .as_ref()
                        .map(|f| f.display().to_string())
                        .unwrap_or_default(),
                    ignored: tree.ignored,
                    not_removed_why: tree.not_removed.map(|n| n.why).unwrap_or_default(),
                });
            }
        }
        // The worker is the last of the workers that were closed; the others were its children, the deepest first.
        closed.pop();
        Ok(ChildClosed {
            worker: ask.worker,
            children: closed,
            kept,
        })
    }

    async fn workers(&self) -> Result<Workers, Refusal> {
        let rows = list(&self.core.pool).await.map_err(unavailable)?;
        Ok(Workers {
            workers: rows
                .iter()
                .filter(|r| !r.one_off)
                .map(|r| WorkerInfo {
                    name: r.name.clone(),
                    role: r.role.clone(),
                    orchestrator: r.orchestrator.clone(),
                    state: said(r.state().kind).to_owned(),
                })
                .collect(),
        })
    }
}

impl DaemonAnswers for Answerer {
    fn what_to_start(&self, who: Who, ask: WhatToStart) -> BoxFuture<'_, Result<ToStart, Refusal>> {
        self.start(who, ask).boxed()
    }

    fn open_child(&self, who: Who, ask: OpenChild) -> BoxFuture<'_, Result<ChildOpened, Refusal>> {
        self.open_child(who, ask).boxed()
    }

    fn send_message(&self, who: Who, ask: SendMessage) -> BoxFuture<'_, Result<Sent, Refusal>> {
        self.send_message(who, ask).boxed()
    }

    fn stop_child(&self, who: Who, ask: StopChild) -> BoxFuture<'_, Result<ChildStopped, Refusal>> {
        self.stop_child(who, ask).boxed()
    }

    fn clear_child(
        &self,
        who: Who,
        ask: ClearChild,
    ) -> BoxFuture<'_, Result<ChildCleared, Refusal>> {
        self.clear_child(who, ask).boxed()
    }

    fn close_child(
        &self,
        who: Who,
        ask: CloseChild,
    ) -> BoxFuture<'_, Result<ChildClosed, Refusal>> {
        self.close_child(who, ask).boxed()
    }

    fn list_workers(&self, _: Who) -> BoxFuture<'_, Result<Workers, Refusal>> {
        self.workers().boxed()
    }

    fn record_damaged(&self, who: Who, ask: RecordDamaged) -> BoxFuture<'_, Result<Told, Refusal>> {
        self.record_damaged(who, ask).boxed()
    }

    fn run_ended_unrecorded(
        &self,
        who: Who,
        ask: RunEndedUnrecorded,
    ) -> BoxFuture<'_, Result<Told, Refusal>> {
        self.run_ended_unrecorded(who, ask).boxed()
    }

    /// The text of the worker's turn, held in memory for watchers. The worker is the one the runner names, and it holds only its own.
    fn text(&self, who: Who, ask: Text) -> BoxFuture<'_, Result<TextHeld, Refusal>> {
        async move {
            let held =
                self.core
                    .work
                    .texts
                    .tell(&who.worker, &ask.run, ask.turn, ask.offset, &ask.text);
            Ok(TextHeld {
                run: held.run,
                turn: held.turn,
                have: held.text.len() as u64,
            })
        }
        .boxed()
    }
}

/// The refusal's own words about the guard: the sentence after its code.
fn guard_words(refusal: &worker_ports::Refusal) -> String {
    match refusal {
        worker_ports::Refusal::RoleInvalid { problem, .. } => problem
            .strip_prefix(worker_ports::GUARD_LOST)
            .map_or(problem.as_str(), |rest| rest.trim_start_matches(": "))
            .to_owned(),
        _ => String::new(),
    }
}

/// What the person reads of a start that does not go on: how it ended and what to do about it. A lost guard has its own ending; every
/// other refusal is one that fits it, never told as a guard.
fn refused_words(worker: &str, refusal: &worker_ports::Refusal) -> (words::domain::Ending, String) {
    use words::domain::Ending;
    if refusal.is_guard_lost() {
        return (
            Ending::GuardLost,
            format!(
                "{worker} did not go on, because a hook that can forbid something cannot be carried by its program ({}). Change the role, or allow it for this role in your own settings (guards.allow-lost-for), and resume the worker",
                guard_words(refusal)
            ),
        );
    }
    let why = match refusal {
        worker_ports::Refusal::PromptsOff { role } => format!(
            "{worker} did not go on, because its role {role} runs with the program's prompts off and your settings do not allow that on this machine now. Allow it again (allow-prompts-off-on-host), or close the worker and open it with a role that keeps its prompts on, and resume the worker"
        ),
        worker_ports::Refusal::NoSuchRole { role, .. } => format!(
            "{worker} did not go on, because its role {role} cannot be found now. Put the role back in the library, or close the worker, and resume the worker"
        ),
        worker_ports::Refusal::NoContainer { role } => format!(
            "{worker} did not go on, because its role {role} wants a container, which this version cannot give. Change the role, or close the worker"
        ),
        worker_ports::Refusal::RoleInvalid { role, file, problem, .. } => format!(
            "{worker} did not go on, because its role {role} cannot be read now ({file}: {problem}), also after trying again. Put the file right, and resume the worker"
        ),
        other => format!(
            "{worker} did not go on, because its role is refused now ({other:?}). Change the role, or close the worker, and resume the worker"
        ),
    };
    (Ending::StartRefused, why)
}
