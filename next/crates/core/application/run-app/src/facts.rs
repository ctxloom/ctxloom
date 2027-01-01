//! What the body saw, as facts of the run (`run-v2`): the agent's own word of itself, told to the run that decides by it. Each fact is
//! sent under an id that names it, so that a fact told twice is recorded once.
//!
//! The runner's own commands that follow from a fact are here too, since the facts' adapter is what knows the agent's turn has ended: a
//! one-off request is ended when its turn is answered, and a run whose program does not wait out a usage limit is ended at it.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use futures::future::BoxFuture;
use run_v2::domain::{NotTaken, RunClient, RunRoot};
use tokio::sync::{watch, Semaphore};
use words_v2::domain::{Ending, TurnHow};
use worker_ports::{Clock, RecordError, RunRecord, Seen, TurnEnd};
use worker_rules::At;

/// How long a call to the run's own App is given: its store is in this process.
const WITHIN: Duration = Duration::from_secs(10);

/// The time as the run's events spell it.
pub fn timestamp(at: At) -> Timestamp {
    Timestamp::UNIX_EPOCH
        .checked_add(at.since_epoch())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// How long, on the clock, before a fact that the store refused is told again. [inferred]
const AGAIN: Duration = Duration::from_secs(1);

/// What a hook asks of the run about guidance (`RecordGuidanceAsked`).
pub struct GuidanceAsk {
    pub call: String,
    pub mid_turn: bool,
    pub blocks: Vec<words_v2::domain::Piece>,
    pub out: Vec<String>,
    pub room: u32,
}

/// What tells whether the terminal of her command is gone.
pub type TerminalGone = Arc<dyn Fn() -> bool + Send + Sync>;

/// The signal that the system sends to what runs on a terminal that is closed.
const HANG_UP: i32 = 1;

/// What a run is, given when its facts are made and never changed: its name, its stream, whether it is a one-off request's.
pub struct RunOwn {
    root: Uuid,
    run: String,
    /// A one-off request is ended by the end of its turn.
    one_off: bool,
}

/// The facts of one run, sent to the run's own aggregate. It keeps no record of the run: what the agent said is told as it is, and the run
/// decides (what a turn is, what is answered, why the run ends).
pub struct Facts {
    client: RunClient,
    own: RunOwn,
    clock: Arc<dyn Clock>,
    /// What is told, one at a time and in order: a fact that the store refuses is told again, under its first id, before any other, since
    /// the facts after it lean on it. It is not on record yet, and only whoever tells it has it.
    order: tokio::sync::Mutex<()>,
    /// Closed when the run's application is going: nothing is told any more.
    closed: Semaphore,
    /// Whether the terminal that her command runs on is gone: asked when the program has ended by the hang-up. Set once.
    terminal_gone: OnceLock<TerminalGone>,
    /// Lets whoever waits for the run's end look again when something has come to the run's record through here.
    changed: watch::Sender<()>,
}

impl Facts {
    /// The facts of `run`, whose stream is `root`.
    pub fn new(client: RunClient, run: &str, one_off: bool, clock: Arc<dyn Clock>) -> Facts {
        Facts {
            client,
            own: RunOwn {
                root: Uuid::from_bytes(worker_rules::run_root(run)),
                run: run.to_owned(),
                one_off,
            },
            clock,
            order: tokio::sync::Mutex::new(()),
            closed: Semaphore::new(0),
            terminal_gone: OnceLock::new(),
            changed: watch::channel(()).0,
        }
    }

    /// Her command runs on a terminal, and `gone` tells whether it is closed: a program that ends by the hang-up then was stopped by that,
    /// whether the command or the program heard the hang-up first. Set once.
    pub fn terminal_is_gone_when(&self, gone: TerminalGone) {
        let _ = self.terminal_gone.set(gone);
    }

    /// Whether the run is a one-off request's.
    pub fn one_off(&self) -> bool {
        self.own.one_off
    }

    /// The run's name.
    pub fn run(&self) -> &str {
        &self.own.run
    }

    fn root(&self) -> RunRoot {
        RunRoot::of(self.own.root.clone())
    }

    /// Changes each time something has been recorded.
    pub fn changed(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// Lets whoever waits look at the record again.
    pub fn notify(&self) {
        self.changed.send_modify(|()| {});
    }

    /// Nothing is told any more: the run's application is going. What waits to be told is given up.
    pub fn close(&self) {
        self.closed.close();
        self.notify();
    }

    /// An id for one fact, which stays the same while that fact is told again and is never another fact's.
    fn id(&self, what: &str) -> String {
        format!("{}/{what}/{}", self.own.run, uuid::Uuid::now_v7())
    }

    fn command_id(&self, what: &str) -> Uuid {
        Uuid::from_bytes(
            *uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_OID,
                format!("{}/{what}", self.own.run).as_bytes(),
            )
            .as_bytes(),
        )
    }

    /// Tells one fact, until the store takes it: `attempt` is the same fact each time, under the id it first had. Nothing else is told
    /// meanwhile (a stop acts apart from the record, and so is not held up). Ends only when the facts are closed. What the store refuses is
    /// said once on the error output, and not kept.
    pub async fn until_taken<F, Fut>(&self, mut attempt: F) -> Result<(), RecordError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<(), String>>,
    {
        let _turn = self.order.lock().await;
        let mut said = false;
        loop {
            if self.closed.is_closed() {
                return Err(RecordError::new("the run's application is going"));
            }
            match attempt().await {
                Ok(()) => {
                    self.notify();
                    return Ok(());
                }
                Err(why) => {
                    if !std::mem::replace(&mut said, true) {
                        eprintln!("ctxloom: the run's record did not take a fact ({why}); it is tried again");
                    }
                    let now = self.clock.now();
                    self.clock
                        .sleep_until(now.checked_add(AGAIN).unwrap_or(now))
                        .await;
                }
            }
        }
    }

    /// The servers of the launch were read: what the start needs to start.
    pub async fn prepared(
        &self,
        servers: Vec<words_v2::domain::Server>,
        holds: crate::Holds,
    ) -> Result<(), RecordError> {
        let id = format!("{}/prepared", self.own.run);
        let held = |list: &[(String, String)]| -> Vec<run_v2::domain::Held> {
            list.iter()
                .map(|(name, id)| run_v2::domain::Held {
                    name: name.clone(),
                    id: id.clone(),
                })
                .collect()
        };
        self.until_taken(|| async {
            self.client
                .record_prepared(self.root())
                .servers(servers.clone())
                .from_conversation(holds.from_conversation)
                .from_start(held(&holds.from_start))
                .by_hooks(held(&holds.by_hooks))
                .gone(holds.gone.clone())
                .send_with(angzarr_embedded::SendOptions::new(id.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The library is not the one that was judged: nothing is started, and the run ends, with the names of what changed as its reason.
    pub async fn server_differs(&self, names: &[String]) -> Result<(), RecordError> {
        self.ended_going_on(Ending::ServerDiffers, 0, 0, "", &names.join("; "), names)
            .await
    }

    /// A prompt's hook, or one after a tool's call, asks what guidance is due: the blocks of the role as they are now, and which of those that
    /// the run holds are out. The answer is the text that the run recorded for the call: a repeat of the call is answered with the same
    /// (the fact's id is the call's, so that the record knows it), none if nothing is due. It is asked once and not told again: a record
    /// that does not take it in the time leaves it due at the next prompt.
    pub async fn guidance_asked(
        &self,
        ask: GuidanceAsk,
        within: Duration,
    ) -> Result<Option<String>, RecordError> {
        let id = format!("{}/guidance/{}", self.own.run, ask.call);
        let answered = self
            .client
            .record_guidance_asked(self.root())
            .call(ask.call)
            .mid_turn(ask.mid_turn)
            .blocks(ask.blocks)
            .out(ask.out)
            .room(ask.room)
            .send_with(angzarr_embedded::SendOptions::new(id.as_str()).within(within))
            .await
            .map_err(|e| RecordError::new(e.to_string()))?;
        let events = answered
            .events()
            .map_err(|e| RecordError::new(e.to_string()))?;
        Ok(events.into_iter().find_map(|event| match event {
            run_v2::domain::RunEvent::MessageHandedOver(h) if h.item.guidance => Some(h.item.text),
            _ => None,
        }))
    }

    /// The agent's program has done a compaction: what hooks gave into the conversation is gone from it.
    pub async fn conversation_shortened(&self) -> Result<(), RecordError> {
        let fact = self.id("shortened");
        self.until_taken(|| async {
            self.client
                .record_conversation_shortened(self.root())
                .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The agent has the message: it is given. Each telling is a fact of its own, under an id of its own: a late one that follows an
    /// interrupt does not use up the id of the next.
    pub async fn given(&self, id: &str) -> Result<(), RecordError> {
        self.given_found(id, false, false).await
    }

    /// The agent has the message, and the conversation held it already (`held`), and had answered it too (`answered`): it was not given.
    pub async fn given_found(
        &self,
        id: &str,
        held: bool,
        answered: bool,
    ) -> Result<(), RecordError> {
        let fact = self.id(&format!("given/{id}"));
        self.until_taken(|| async {
            self.client
                .record_message_given(self.root())
                .id(id)
                .held(held)
                .answered(answered)
                .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The message is not taken: refused for certain, or it cannot be told.
    pub async fn not_taken(&self, id: &str, why: NotTaken) -> Result<(), RecordError> {
        let fact = self.id(&format!("not-taken/{id}"));
        self.until_taken(|| async {
            self.client
                .record_message_not_taken(self.root())
                .id(id)
                .why(why)
                .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// Whether the program went by the hang-up (the signal, or the code that a program leaves with for it) of a terminal that is gone.
    fn hung_up_with_the_terminal(&self, code: Option<i32>, signal: Option<i32>) -> bool {
        (signal == Some(HANG_UP) || code == Some(128 + HANG_UP))
            && self.terminal_gone.get().is_some_and(|gone| gone())
    }

    /// How the agent's exit is told: the hang-up of her terminal, a kill, or an exit. If a stop or an end was asked, the run says that it
    /// was that: it knows, and here nothing is kept of it.
    fn how_it_exited(&self, code: Option<i32>, signal: Option<i32>) -> Ending {
        if self.hung_up_with_the_terminal(code, signal) {
            Ending::Stopped
        } else if signal.is_some() {
            Ending::Killed
        } else {
            Ending::Exited
        }
    }

    /// The run has ended: one fact, and the run records the turn that was cut first if one ran.
    async fn ended(&self, how: Ending, code: i32, signal: i32) -> Result<(), RecordError> {
        self.ended_going_on(how, code, signal, "", "", &[]).await
    }

    /// As [`Facts::ended`], with what the program said of why: the words stay in the fact, for whoever waits for the end.
    async fn ended_because(
        &self,
        how: Ending,
        code: i32,
        signal: i32,
        reason: &str,
    ) -> Result<(), RecordError> {
        self.ended_going_on(how, code, signal, "", reason, &[])
            .await
    }

    /// The person typed a clear: this run ends as cleared, and `goes_on_as` is the run that goes on in the same process. The agent is not
    /// ended.
    pub async fn cleared(&self, goes_on_as: &str) -> Result<(), RecordError> {
        self.ended_going_on(Ending::Cleared, 0, 0, goes_on_as, "", &[])
            .await
    }

    /// As [`Facts::cleared`], for a clear into the program's conversation `conversation`: whether the run recorded it. One that is in that
    /// conversation already (the same clear told again) records nothing, and is no clear.
    pub async fn cleared_into(
        &self,
        goes_on_as: &str,
        conversation: &str,
    ) -> Result<bool, RecordError> {
        let id = format!("{}/ended", self.own.run);
        let recorded = std::sync::atomic::AtomicBool::new(false);
        self.until_taken(|| async {
            let answer = self
                .client
                .record_run_ended(self.root())
                .how(Ending::Cleared)
                .code(0)
                .signal(0)
                .goes_on_as(goes_on_as)
                .reason("")
                .differs(Vec::new())
                .conversation(conversation)
                .run(self.own.run.clone())
                .send_with(angzarr_embedded::SendOptions::new(id.as_str()).within(WITHIN))
                .await
                .map_err(|e| e.to_string())?;
            recorded.store(
                answer.events().is_ok_and(|events| !events.is_empty()),
                std::sync::atomic::Ordering::SeqCst,
            );
            Ok(())
        })
        .await?;
        Ok(recorded.load(std::sync::atomic::Ordering::SeqCst))
    }

    async fn ended_going_on(
        &self,
        how: Ending,
        code: i32,
        signal: i32,
        goes_on_as: &str,
        reason: &str,
        differs: &[String],
    ) -> Result<(), RecordError> {
        let id = format!("{}/ended", self.own.run);
        self.until_taken(|| async {
            self.client
                .record_run_ended(self.root())
                .how(how)
                .code(code)
                .signal(signal)
                .goes_on_as(goes_on_as)
                .reason(reason)
                .differs(differs.to_vec())
                .conversation("")
                .run(self.own.run.clone())
                .send_with(angzarr_embedded::SendOptions::new(id.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The run ends for `how`, with no exit of the agent to say it (a signal was heard while the run that goes on was made).
    pub async fn end_now(&self, how: Ending) -> Result<(), RecordError> {
        self.ended(how, 0, 0).await
    }

    /// The run's runner is lost: its agent has been ended by whoever found it. The run ends as lost, and records the turn that was running
    /// as cut first.
    pub async fn lost(&self) -> Result<(), RecordError> {
        self.ended(Ending::RunnerLost, 0, 0).await
    }

    /// The ask of `call` is overdue: the run declines it if it is open still.
    pub async fn ask_overdue(&self, call: &str) -> Result<(), RecordError> {
        let id = format!("{}/overdue/{call}", self.own.run);
        self.until_taken(|| async {
            self.client
                .record_ask_overdue(self.root())
                .call(call)
                .send_with(angzarr_embedded::SendOptions::new(id.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The runner asks the run to end, for `why`.
    pub async fn end_run(&self, why: Ending, until: Timestamp) -> Result<(), RecordError> {
        let id = self.command_id(&format!("end/{why:?}"));
        self.until_taken(|| async {
            self.client
                .end_run(self.root())
                .why(why)
                .until(until)
                .send_with(angzarr_embedded::SendOptions::new(id.clone()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    async fn turn_started(
        &self,
        took: Vec<String>,
        prompt: String,
        joins: bool,
    ) -> Result<(), RecordError> {
        let fact = self.id("turn-started");
        self.until_taken(|| async {
            self.client
                .record_turn_started(self.root())
                .took(took.clone())
                .typed(String::new())
                .prompt(prompt.clone())
                .joins(joins)
                .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The end of the turn, recorded as the program said it. Whether it is the end of a one-off request's run, of a usage limit, and of
    /// a program that was cut, the run decides.
    async fn turn_ended(
        &self,
        how: &TurnEnd,
        text: String,
        names: Vec<String>,
        prompt: String,
        during_execution: bool,
    ) -> Result<(), RecordError> {
        let (how_run, text) = match how {
            TurnEnd::Answered => (TurnHow::Completed, text),
            // A failed turn has a word of its own, and what the program said of it is its text, after the class of the failure. [inferred]
            TurnEnd::Failed(why) if text.is_empty() => (TurnHow::Failed, why.clone()),
            TurnEnd::Failed(why) => (TurnHow::Failed, format!("{why}: {text}")),
            // Cut on purpose: by an interrupt, an urgent message or a stop. Not a turn that the person interrupted.
            TurnEnd::Cut => (TurnHow::Cut, text),
            TurnEnd::Limit => (TurnHow::Limit, text),
            TurnEnd::Interrupted => (TurnHow::Interrupted, text),
        };
        let fact = self.id("turn-ended");
        self.until_taken(|| async {
            self.client
                .record_turn_ended(self.root())
                .how(how_run)
                .text(text.clone())
                .names(names.clone())
                .prompt(prompt.clone())
                .during_execution(during_execution)
                .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }
}

/// An agent in a container is known by the container's name, in place of the runtime's process and its start.
fn known_by(process: &worker_ports::Process) -> (u32, String, String) {
    match process.container() {
        Some(name) => (0, String::new(), name.to_owned()),
        None => (process.pid, process.started.clone(), String::new()),
    }
}

impl RunRecord for Facts {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        Box::pin(async move {
            match seen {
                Seen::AgentStarted {
                    conversation,
                    process,
                    empty,
                } => {
                    let id = format!("{}/started", self.own.run);
                    let (pid, started, container) = known_by(&process);
                    self.until_taken(|| async {
                        self.client
                            .record_agent_started(self.root())
                            .conversation(conversation.to_string())
                            .pid(pid)
                            .process_started(started.clone())
                            .container(container.clone())
                            .empty(empty)
                            .send_with(
                                angzarr_embedded::SendOptions::new(id.as_str()).within(WITHIN),
                            )
                            .await
                            .map(drop)
                            .map_err(|e| e.to_string())
                    })
                    .await
                }
                Seen::CouldNotStart { why } => {
                    // A start that a stop or an end overtook did not fail: the run says it was ended.
                    self.ended_because(Ending::CouldNotStart, 0, 0, &why).await
                }
                Seen::TurnStarted {
                    names,
                    prompt,
                    joins,
                } => self.turn_started(names, prompt, joins).await,
                Seen::TurnEnded {
                    names,
                    prompt,
                    how,
                    text,
                    during_execution,
                } => {
                    self.turn_ended(&how, text, names, prompt, during_execution)
                        .await
                }
                Seen::LimitReached { until } => match until {
                    // A notice that names no time says only that the limit came: the run has the time that was named before, if any.
                    Some(at) => {
                        let until = timestamp(at);
                        let fact = self.id("limit");
                        self.until_taken(|| async {
                            self.client
                                .record_limit_reached(self.root())
                                .until(until)
                                .send_with(
                                    angzarr_embedded::SendOptions::new(fact.as_str())
                                        .within(WITHIN),
                                )
                                .await
                                .map(drop)
                                .map_err(|e| e.to_string())
                        })
                        .await
                    }
                    None => Ok(()),
                },
                Seen::AgentExited {
                    code,
                    signal,
                    detail,
                } => {
                    let how = self.how_it_exited(code, signal);
                    let said = if code == Some(0) && signal.is_none() {
                        ""
                    } else {
                        detail.as_str()
                    };
                    self.ended_because(
                        how,
                        code.unwrap_or_default(),
                        signal.unwrap_or_default(),
                        said,
                    )
                    .await
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "facts.test.rs"]
mod tests;
