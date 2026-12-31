//! What the body saw, as facts of the run (`run-v2`): the agent's own word of itself, told to the run that decides by it. Each fact is
//! sent under an id that names it, so that a fact told twice is recorded once.
//!
//! The runner's own commands that follow from a fact are here too, since the facts' adapter is what knows the agent's turn has ended: a
//! one-off request is ended when its turn is answered, and a run whose program does not wait out a usage limit is ended at it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use futures::future::BoxFuture;
use run_v2::domain::{NotTaken, RunClient, RunRoot};
use tokio::sync::watch;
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

#[derive(Default)]
struct State {
    /// Why the agent is being ended, when the run asked for it: the exit that follows is that end.
    ending: Option<Ending>,
    /// The turn that ends next goes on for what it did not name (told just before its end).
    goes_on: bool,
    /// A turn runs: told at its start, and not yet at its end. An exit of the agent in a turn records the turn as cut first, and then the
    /// end of the run: never the end alone.
    turn_running: bool,
    /// A usage limit that the program does not wait out was seen: the exit that follows is the limit's, whichever of the end and the
    /// exit the run learns of first.
    limit_seen: bool,
    /// When the limit lifts, as far as anything said: a notice that names no time does not take it away.
    limit_until: Option<Timestamp>,
    /// What the program said of why it could not start or has gone: told to whoever asks in this process, and in no event.
    reasons: Vec<String>,
    /// Why the store would not take a fact, the first time it did not: the one thing that lasts, told once by whoever gives up waiting.
    trouble: Option<String>,
}

/// How long, on the clock, before a fact that the store refused is told again. [inferred]
const AGAIN: Duration = Duration::from_secs(1);

/// What tells whether the terminal of her command is gone.
pub type TerminalGone = Arc<dyn Fn() -> bool + Send + Sync>;

/// The signal that the system sends to what runs on a terminal that is closed.
const HANG_UP: i32 = 1;

/// The facts of one run, sent to the run's own aggregate.
pub struct Facts {
    client: RunClient,
    root: Uuid,
    run: String,
    /// A one-off request is ended by the end of its turn.
    one_off: bool,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    counter: AtomicU64,
    /// What is told, one at a time and in order: a fact that the store refuses is told again, under its first id, before any other, since
    /// the facts after it lean on it. It is not on record yet, and only whoever tells it has it.
    order: tokio::sync::Mutex<()>,
    closed: AtomicBool,
    /// Whether the terminal that her command runs on is gone: asked when the program has ended by the hang-up.
    terminal_gone: Mutex<Option<TerminalGone>>,
    /// Counts what came to the run's record through here: whoever waits for the run's end looks again when it grows.
    changed: watch::Sender<u64>,
}

impl Facts {
    /// The facts of `run`, whose stream is `root`.
    pub fn new(client: RunClient, run: &str, one_off: bool, clock: Arc<dyn Clock>) -> Facts {
        Facts {
            client,
            root: Uuid::from_bytes(worker_rules::run_root(run)),
            run: run.to_owned(),
            one_off,
            clock,
            state: Mutex::new(State::default()),
            counter: AtomicU64::new(0),
            order: tokio::sync::Mutex::new(()),
            closed: AtomicBool::new(false),
            terminal_gone: Mutex::new(None),
            changed: watch::channel(0).0,
        }
    }

    /// Her command runs on a terminal, and `gone` tells whether it is closed: a program that ends by the hang-up then was stopped by that,
    /// whether the command or the program heard the hang-up first.
    pub fn terminal_is_gone_when(&self, gone: TerminalGone) {
        *self
            .terminal_gone
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(gone);
    }

    /// What the program said of why it could not start or has gone, in this process.
    pub fn reasons(&self) -> Vec<String> {
        self.state().reasons.clone()
    }

    /// Why the record would not take what was told, as the first refusal said it; none while it took everything.
    pub fn trouble(&self) -> Option<String> {
        self.state().trouble.clone()
    }

    /// Whether the run is a one-off request's.
    pub fn one_off(&self) -> bool {
        self.one_off
    }

    /// The run's name.
    pub fn run(&self) -> &str {
        &self.run
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn root(&self) -> RunRoot {
        RunRoot::of(self.root.clone())
    }

    /// Grows by one each time something has been recorded.
    pub fn changed(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Lets whoever waits look at the record again.
    pub fn notify(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    /// Nothing is told any more: the run's application is going. What waits to be told is given up.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.notify();
    }

    /// The agent is being ended for `why`: the exit that follows is that end.
    pub fn ending(&self, why: Ending) {
        self.state().ending.get_or_insert(why);
    }

    fn id(&self, what: &str) -> String {
        format!(
            "{}/{what}/{}",
            self.run,
            self.counter.fetch_add(1, Ordering::SeqCst)
        )
    }

    fn command_id(&self, what: &str) -> Uuid {
        Uuid::from_bytes(
            *uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_OID,
                format!("{}/{what}", self.run).as_bytes(),
            )
            .as_bytes(),
        )
    }

    /// Tells one fact, until the store takes it: `attempt` is the same fact each time, under the id it first had. Nothing else is told
    /// meanwhile (a stop acts apart from the record, and so is not held up). Ends only when the facts are closed.
    pub async fn until_taken<F, Fut>(&self, mut attempt: F) -> Result<(), RecordError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<(), String>>,
    {
        let _turn = self.order.lock().await;
        loop {
            if self.closed.load(Ordering::SeqCst) {
                return Err(RecordError::new("the run's application is going"));
            }
            match attempt().await {
                Ok(()) => {
                    // A refusal that passed is no trouble: only one that lasts is told.
                    self.state().trouble = None;
                    self.notify();
                    return Ok(());
                }
                Err(why) => {
                    self.state().trouble.get_or_insert(why);
                    let now = self.clock.now();
                    self.clock
                        .sleep_until(now.checked_add(AGAIN).unwrap_or(now))
                        .await;
                }
            }
        }
    }

    /// The servers were read and compared, and `differs` names those that are not the one that was judged.
    pub async fn prepared(
        &self,
        servers: Vec<words_v2::domain::Server>,
        differs: Vec<String>,
        launch: words_v2::domain::Launch,
    ) -> Result<(), RecordError> {
        let id = format!("{}/prepared", self.run);
        self.until_taken(|| async {
            self.client
                .record_prepared(self.root())
                .servers(servers.clone())
                .differs(differs.clone())
                .launch(launch.clone())
                .send_with(angzarr_embedded::SendOptions::new(id.as_str()).within(WITHIN))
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

    /// The agent takes a prompt: what it refused is offered again.
    async fn ready(&self) -> Result<(), RecordError> {
        let fact = self.id("ready");
        self.until_taken(|| async {
            self.client
                .record_ready_for_hand_over(self.root())
                .call(String::new())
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
            && self
                .terminal_gone
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(|gone| gone())
    }

    /// How the run ends when the agent has exited: the end that was asked for, or a limit, is why it went, whichever the run learned of
    /// first; else the hang-up of her terminal, a kill, or an exit.
    fn how_it_exited(&self, code: Option<i32>, signal: Option<i32>) -> Ending {
        let asked = {
            let state = self.state();
            state.ending.or(state.limit_seen.then_some(Ending::Limit))
        };
        asked.unwrap_or_else(|| {
            if self.hung_up_with_the_terminal(code, signal) {
                Ending::Stopped
            } else if signal.is_some() {
                Ending::Killed
            } else {
                Ending::Exited
            }
        })
    }

    async fn ended(&self, how: Ending, code: i32, signal: i32) -> Result<(), RecordError> {
        // The turn that the agent was in is cut by its exit: it is recorded first, as cut, and then the end of the run.
        if std::mem::take(&mut self.state().turn_running) {
            self.record_turn_end(&TurnEnd::Cut, String::new(), Vec::new())
                .await?;
        }
        self.ended_going_on(how, code, signal, "").await
    }

    /// The person typed a clear: this run ends as cleared, and `goes_on_as` is the run that goes on in the same process. The agent is not
    /// ended.
    pub async fn cleared(&self, goes_on_as: &str) -> Result<(), RecordError> {
        self.ended_going_on(Ending::Cleared, 0, 0, goes_on_as).await
    }

    async fn ended_going_on(
        &self,
        how: Ending,
        code: i32,
        signal: i32,
        goes_on_as: &str,
    ) -> Result<(), RecordError> {
        let id = format!("{}/ended", self.run);
        self.until_taken(|| async {
            self.client
                .record_run_ended(self.root())
                .how(how)
                .code(code)
                .signal(signal)
                .goes_on_as(goes_on_as)
                .run(self.run.clone())
                .send_with(angzarr_embedded::SendOptions::new(id.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The run ends for `how`, with no exit of the agent to say it: nothing had been started, or it could not be.
    pub async fn end_now(&self, how: Ending) -> Result<(), RecordError> {
        self.ended(how, 0, 0).await
    }

    /// The run's runner is lost: its agent has been ended by whoever found it, and a turn that was running was cut. The run ends as lost.
    /// A one-off request is not ended by the turn's end here: this is the end.
    pub async fn lost(&self, turn_running: bool) -> Result<(), RecordError> {
        if turn_running {
            let fact = self.id("turn-ended");
            self.until_taken(|| async {
                self.client
                    .record_turn_ended(self.root())
                    .how(TurnHow::Cut)
                    .text(String::new())
                    .names(Vec::<String>::new())
                    .prompt(String::new())
                    .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                    .await
                    .map(drop)
                    .map_err(|e| e.to_string())
            })
            .await?;
        }
        self.ended(Ending::RunnerLost, 0, 0).await
    }

    /// The ask of `call` is overdue: the run declines it if it is open still.
    pub async fn ask_overdue(&self, call: &str) -> Result<(), RecordError> {
        let id = format!("{}/overdue/{call}", self.run);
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

    async fn turn_started(&self, took: Vec<String>) -> Result<(), RecordError> {
        self.state().turn_running = true;
        let fact = self.id("turn-started");
        self.until_taken(|| async {
            self.client
                .record_turn_started(self.root())
                .took(took.clone())
                .typed(String::new())
                .prompt(String::new())
                .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// The end of the turn, recorded: how it ended, and whether it goes on for what it did not name.
    async fn record_turn_end(
        &self,
        how: &TurnEnd,
        text: String,
        names: Vec<String>,
    ) -> Result<(), RecordError> {
        let (how_run, text) = match how {
            TurnEnd::Answered => (TurnHow::Completed, text),
            // A failed turn has a word of its own, and what the program said of it is its text, after the class of the failure. [inferred]
            TurnEnd::Failed(why) if text.is_empty() => (TurnHow::Failed, why.clone()),
            TurnEnd::Failed(why) => (TurnHow::Failed, format!("{why}: {text}")),
            // Cut on purpose: by an interrupt, an urgent message or a stop. Not a turn that the person interrupted.
            TurnEnd::Cut => (TurnHow::Cut, text),
            TurnEnd::Limit => (TurnHow::Limit, text),
        };
        let fact = self.id("turn-ended");
        self.until_taken(|| async {
            self.client
                .record_turn_ended(self.root())
                .how(how_run)
                .text(text.clone())
                .names(names.clone())
                .prompt(String::new())
                .send_with(angzarr_embedded::SendOptions::new(fact.as_str()).within(WITHIN))
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
    }

    fn turn_goes_on(&self) -> Result<(), RecordError> {
        self.state().goes_on = true;
        Ok(())
    }

    async fn turn_ended(
        &self,
        how: &TurnEnd,
        text: String,
        messages: &[worker_ports::MessageId],
    ) -> Result<(), RecordError> {
        let names = messages.iter().map(ToString::to_string).collect();
        let goes_on = std::mem::take(&mut self.state().goes_on);
        self.state().turn_running = goes_on;
        let told = self.record_turn_end(how, text, names).await;
        // A one-off request has the one turn: its end is the request's. A limit ends it by itself, with its own time.
        if self.one_off && !goes_on && !matches!(how, TurnEnd::Limit) {
            return self
                .end_run(Ending::Closed, Timestamp::UNIX_EPOCH)
                .await
                .and(told);
        }
        told
    }
}

impl RunRecord for Facts {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        Box::pin(async move {
            match seen {
                Seen::AgentStarted {
                    conversation,
                    process,
                } => {
                    let id = format!("{}/started", self.run);
                    self.until_taken(|| async {
                        self.client
                            .record_agent_started(self.root())
                            .conversation(conversation.to_string())
                            .pid(process.pid)
                            .process_started(process.started.clone())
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
                    self.state().reasons.push(why);
                    // A start that a stop or an end overtook did not fail: it was ended.
                    let how = self.state().ending.unwrap_or(Ending::CouldNotStart);
                    self.ended(how, 0, 0).await
                }
                Seen::TurnStarted { messages } => {
                    // The agent takes a prompt: what it refused is offered again, before the turn is told.
                    let ready = self.ready().await;
                    let told = self
                        .turn_started(messages.iter().map(ToString::to_string).collect())
                        .await;
                    ready.and(told)
                }
                // What the agent writes while it writes is passed on to whoever watches, and recorded nowhere.
                Seen::Wrote { .. } => Ok(()),
                Seen::TurnGoesOn => self.turn_goes_on(),
                Seen::TurnEnded {
                    messages: m,
                    how,
                    text,
                } => self.turn_ended(&how, text, &m).await,
                Seen::MessageRefused { message, .. } => {
                    self.not_taken(message.as_str(), NotTaken::Refused).await
                }
                Seen::LimitReached {
                    until,
                    waits_by_itself,
                } => {
                    // A notice that names no time does not take away the one that was named.
                    let known = {
                        let mut state = self.state();
                        if let Some(at) = until {
                            state.limit_until = Some(timestamp(at));
                        }
                        if !waits_by_itself {
                            state.limit_seen = true;
                        }
                        state.limit_until
                    };
                    let told = match known {
                        Some(until) => {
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
                    };
                    if waits_by_itself {
                        return told;
                    }
                    self.end_run(Ending::Limit, known.unwrap_or(Timestamp::UNIX_EPOCH))
                        .await
                        .and(told)
                }
                Seen::AgentExited {
                    code,
                    signal,
                    detail,
                } => {
                    if !detail.is_empty() {
                        self.state().reasons.push(detail);
                    }
                    let how = self.how_it_exited(code, signal);
                    self.ended(how, code.unwrap_or_default(), signal.unwrap_or_default())
                        .await
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "facts.test.rs"]
mod tests;
