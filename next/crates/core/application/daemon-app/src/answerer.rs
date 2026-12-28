//! The runner's door: what a runner asks of its daemon over NATS (`runner-wire`), answered from the seat's events and its commands.
//! Who asks is the seat that its runner names, set into the command by the daemon, never taken from the words of the request.
//! A request that changes something is the command under the request's call id, so a repeat changes nothing twice.

use angzarr_embedded::Answer;
use futures::future::BoxFuture;
use futures::FutureExt as _;
use runner_wire::wire::{
    ChildCleared, ChildClosed, ChildOpened, ChildStopped, ClearChild, CloseChild, NothingToStart,
    OpenChild, Order, RecordDamaged, RunEndedUnrecorded, SeatInfo, Seats, SendMessage, Sent,
    StopChild, Text, TextHeld, Told, WhatToStart,
};
use runner_wire::{DaemonAnswers, Refusal, ToStart, Who};
use seat::domain::{
    Caller, ClearSeatRefuses, Origin, SeatClient, SendToSeatRefuses, StopSeatRefuses,
};
use seat_list::list;
use seat_ports::StateKind;
use words::domain::Way as WordsWay;
use words::wire::Way as WireWay;

use crate::child_told::{child_told, Works};
use crate::closing::Unclosable;
use crate::core::{agent_call, command_id, text_of, Core, Denied, Opening};
use crate::shop::{root, LIMIT};
use crate::work::{seat_of, stamp};

/// The runner's door to the daemon.
#[derive(Clone)]
pub struct Answerer {
    core: Core,
}

fn agent(seat: &str) -> Caller {
    Caller {
        origin: Origin::Agent,
        seat: seat.to_owned(),
    }
}

fn unavailable(why: impl ToString) -> Refusal {
    Refusal::Unavailable {
        why: why.to_string(),
    }
}

fn no_seat(seat: &str) -> Refusal {
    Refusal::NoSuchSeat {
        seat: seat.to_owned(),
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
            seat_ports::Refusal::NoSuchRole { role, .. } => Refusal::NoSuchRole { role },
            seat_ports::Refusal::NoContainer { role } => Refusal::NoContainer { role },
            seat_ports::Refusal::PromptsOff { role } => Refusal::PromptsOff { role },
            other => unavailable(format!("{other:?}")),
        },
        Denied::NoSuchRole(role) => Refusal::NoSuchRole { role },
        Denied::NoContainer(role) => Refusal::NoContainer { role },
        Denied::PromptsOff(role) => Refusal::PromptsOff { role },
        Denied::NoOrchestrator(seat) => Refusal::NoOrchestrator { seat },
        Denied::OrchestratorClosed(seat) => Refusal::SeatClosed { seat },
        Denied::NoWorktree(seat) => Refusal::NoWorktree { seat },
        Denied::TooLarge { what, size, limit } => Refusal::TooLarge { what, size, limit },
        Denied::IdUsed(id) => Refusal::IdUsed { id },
        Denied::Unavailable(why) => unavailable(why),
    }
}

/// What the list says of a seat, in a word.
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

/// The agent's call as the daemon holds it: the seat's own, so that no other seat's id is this one's.
fn scoped(who: Who) -> Who {
    Who {
        call: agent_call(&who.seat, &who.call),
        seat: who.seat,
    }
}

impl Answerer {
    pub fn new(core: Core) -> Answerer {
        Answerer { core }
    }

    async fn start(&self, who: Who, ask: WhatToStart) -> Result<ToStart, Refusal> {
        let seat = seat_of(&ask.run);
        if who.seat != seat {
            return Err(no_seat(&who.seat));
        }
        let nothing = |why: &str| {
            Ok(ToStart::Nothing(NothingToStart {
                why: why.to_owned(),
            }))
        };
        let facts = self.core.facts(seat).await.map_err(unavailable)?;
        if !facts.opened {
            return Err(no_seat(seat));
        }
        if facts.live() != Some(ask.run.as_str()) {
            return nothing("another run took its place, or this one has ended");
        }
        if facts.stopped || facts.closing || facts.closed {
            return nothing("the seat was stopped");
        }
        // The guidance is the role's as it is now: a seat that is resumed goes on with what the role says today.
        let mut loadout = facts.loadout.clone();
        if let Ok(admitted) = self.core.work.outside.config.admit(&loadout.role) {
            loadout.guidance = admitted.guidance;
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
            loadout.guidance = child_told(seat, &facts.orchestrator, &works, &loadout.guidance);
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
            turn_wait_seconds: times.as_ref().map_or(600, |t| t.turn_wait.as_secs()),
        }))
    }

    async fn record_damaged(&self, who: Who, ask: RecordDamaged) -> Result<Told, Refusal> {
        use words::domain::Ending;
        if who.seat != seat_of(&ask.run) {
            return Err(no_seat(&who.seat));
        }
        // What the person reads: where it is, what was said of it, and what is to be done or waited for.
        let (ending, why) = match ask.ending {
            62 => (
                Ending::OldAgentRuns,
                format!(
                    "an agent of an earlier run of {seat} still runs where ctxloom cannot end it ({place}: {problem}); {seat} goes on when it has exited, which is looked for again after a wait",
                    seat = who.seat,
                    place = ask.file,
                    problem = ask.problem
                ),
            ),
            _ => (
                Ending::RecordDamaged,
                format!(
                    "the run record of {seat} cannot be opened ({file}): {problem}; it is left as it is, and nothing starts until it is set aside: ctxloom seat set-aside-record {seat}",
                    seat = who.seat,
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
        if who.seat != seat_of(&ask.run) {
            return Err(no_seat(&who.seat));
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
            orchestrator: who.seat.clone(),
            directory: (!ask.directory.is_empty()).then(|| ask.directory.clone().into()),
            task: ask.task.clone(),
            title: title_of(&ask.task),
        };
        let task = text_of(&who.call, &ask.task, WordsWay::Wake, &who.seat);
        let opened = self
            .core
            .open(&who.call, &ask.role, opening, Some(task))
            .await
            .map_err(denied)?;
        self.core
            .tell(&who.call, &who.seat, &opened, !opened.loadout.prompts_on)
            .await;
        Ok(ChildOpened { seat: opened.name })
    }

    async fn send_message(&self, who: Who, ask: SendMessage) -> Result<Sent, Refusal> {
        let who = scoped(who);
        // [inferred] On the host an agent may write to any seat; what a contained one may reach (its orchestrator, its children and
        // whoever wrote to it first) is for the day containers can be had.
        let text = text_of(&who.call, &ask.text, way_of(ask.way), &who.seat);
        self.core.fits(&ask.to, &text).await.map_err(denied)?;
        let answer = self
            .core
            .send(&who.call, &ask.to, text, agent(&who.seat))
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(_) => Ok(Sent { message: who.call }),
            Answer::Refused(SendToSeatRefuses::NoSuchSeat(_)) => Err(no_seat(&ask.to)),
            Answer::Refused(SendToSeatRefuses::IsClosed(_)) => {
                Err(Refusal::SeatClosed { seat: ask.to })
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
        let answer = SeatClient::new(shop)
            .stop_seat(root(&ask.seat))
            .caller(agent(&who.seat))
            .stop_by(self.stop_by())
            .send(command_id(&who.call, &format!("stop/{}", ask.seat)), LIMIT)
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(_) => Ok(ChildStopped { seat: ask.seat }),
            Answer::Refused(StopSeatRefuses::NoSuchSeat(_)) => Err(no_seat(&ask.seat)),
            Answer::Refused(StopSeatRefuses::IsClosed(_)) => {
                Err(Refusal::SeatClosed { seat: ask.seat })
            }
            Answer::Refused(StopSeatRefuses::NotYourChild(_)) => {
                Err(Refusal::NotYourChild { seat: ask.seat })
            }
        }
    }

    async fn clear_child(&self, who: Who, ask: ClearChild) -> Result<ChildCleared, Refusal> {
        let who = scoped(who);
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        let answer = SeatClient::new(shop)
            .clear_seat(root(&ask.seat))
            .caller(agent(&who.seat))
            .send(command_id(&who.call, &format!("clear/{}", ask.seat)), LIMIT)
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(accepted) => {
                let run = accepted
                    .events()
                    .map_err(unavailable)?
                    .iter()
                    .find_map(|e| match e {
                        seat::domain::SeatEvent::ClearWished(c) if !c.run.is_empty() => {
                            Some(c.run.clone())
                        }
                        _ => None,
                    });
                let taken = match &run {
                    Some(run) => self.core.clear_taken(&who.call, run).await,
                    None => true,
                };
                Ok(ChildCleared {
                    seat: ask.seat,
                    waits: !taken,
                })
            }
            Answer::Refused(ClearSeatRefuses::NoSuchSeat(_)) => Err(no_seat(&ask.seat)),
            Answer::Refused(ClearSeatRefuses::IsClosed(_)) => {
                Err(Refusal::SeatClosed { seat: ask.seat })
            }
            // A seat of a person has no orchestrator: no agent's child.
            Answer::Refused(
                ClearSeatRefuses::NotYourChild(_) | ClearSeatRefuses::NotClearable(_),
            ) => Err(Refusal::NotYourChild { seat: ask.seat }),
        }
    }

    async fn close_child(&self, who: Who, ask: CloseChild) -> Result<ChildClosed, Refusal> {
        let who = scoped(who);
        let mut closed = self
            .core
            .close_family(&ask.seat, agent(&who.seat), &who.call, ask.with_children)
            .await
            .map_err(|refused| match refused {
                Unclosable::NoSuchSeat(seat) => no_seat(&seat),
                Unclosable::IsClosed(seat) => Refusal::SeatClosed { seat },
                Unclosable::NotYourChild(seat) => Refusal::NotYourChild { seat },
                Unclosable::OpenChildren { seat, children } => {
                    Refusal::HasOpenChildren { seat, children }
                }
                Unclosable::Unavailable(why) => unavailable(why),
            })?;
        // What of their worktrees was left where it is: of the seats whose run is over (a seat that is still ending has no answer yet).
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
                    seat: name.clone(),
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
        // The seat is the last of the seats that were closed; the others were its children, the deepest first.
        closed.pop();
        Ok(ChildClosed {
            seat: ask.seat,
            children: closed,
            kept,
        })
    }

    async fn seats(&self) -> Result<Seats, Refusal> {
        let rows = list(&self.core.pool).await.map_err(unavailable)?;
        Ok(Seats {
            seats: rows
                .iter()
                .filter(|r| !r.one_off)
                .map(|r| SeatInfo {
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

    fn list_seats(&self, _: Who) -> BoxFuture<'_, Result<Seats, Refusal>> {
        self.seats().boxed()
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

    /// The text of the seat's turn, held in memory for watchers. The seat is the one the runner names, and it holds only its own.
    fn text(&self, who: Who, ask: Text) -> BoxFuture<'_, Result<TextHeld, Refusal>> {
        async move {
            let held = self
                .core
                .work
                .texts
                .tell(&who.seat, &ask.run, ask.turn, ask.offset, &ask.text);
            Ok(TextHeld {
                run: held.run,
                turn: held.turn,
                have: held.text.len() as u64,
            })
        }
        .boxed()
    }
}
