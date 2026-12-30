//! What the body saw, as facts of the run (`run-v2`): the agent's own word of itself, told to the run that decides by it. Each fact is
//! sent under an id that names it, so that a fact told twice is recorded once.
//!
//! The runner's own commands that follow from a fact are here too, since the facts' adapter is what knows the agent's turn has ended: a
//! one-off request is ended when its turn is answered, and a run whose program does not wait out a usage limit is ended at it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use futures::future::BoxFuture;
use run_v2::domain::{NotTaken, RunClient, RunRoot};
use tokio::sync::watch;
use words_v2::domain::{Ending, TurnHow};
use worker_ports::{RecordError, RunRecord, Seen, TurnEnd};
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
}

/// The facts of one run, sent to the run's own aggregate.
pub struct Facts {
    client: RunClient,
    root: Uuid,
    run: String,
    /// A one-off request is ended by the end of its turn.
    one_off: bool,
    state: Mutex<State>,
    counter: AtomicU64,
    /// Counts what came to the run's record through here: whoever waits for the run's end looks again when it grows.
    changed: watch::Sender<u64>,
}

impl Facts {
    /// The facts of `run`, whose stream is `root`.
    pub fn new(client: RunClient, run: &str, one_off: bool) -> Facts {
        Facts {
            client,
            root: Uuid::from_bytes(worker_rules::run_root(run)),
            run: run.to_owned(),
            one_off,
            state: Mutex::new(State::default()),
            counter: AtomicU64::new(0),
            changed: watch::channel(0).0,
        }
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

    /// Grows by one each time something has been recorded or has failed to be.
    pub fn changed(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Lets whoever waits look at the record again.
    pub fn notify(&self) {
        self.changed.send_modify(|n| *n += 1);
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

    fn told<T, E: std::fmt::Display>(&self, sent: Result<T, E>) -> Result<(), RecordError> {
        self.notify();
        sent.map(drop).map_err(|e| RecordError::new(e.to_string()))
    }

    /// The agent has the message: it is given, once.
    pub async fn given(&self, id: &str) -> Result<(), RecordError> {
        let sent = self
            .client
            .record_message_given(self.root())
            .id(id)
            .send(&format!("{}/given/{id}", self.run), WITHIN)
            .await;
        self.told(sent)
    }

    /// The message is not taken: refused for certain, or it cannot be told.
    pub async fn not_taken(&self, id: &str, why: NotTaken) -> Result<(), RecordError> {
        let sent = self
            .client
            .record_message_not_taken(self.root())
            .id(id)
            .why(why)
            .send(&self.id(&format!("not-taken/{id}")), WITHIN)
            .await;
        self.told(sent)
    }

    async fn ended(&self, how: Ending, code: i32, signal: i32) -> Result<(), RecordError> {
        let sent = self
            .client
            .record_run_ended(self.root())
            .how(how)
            .code(code)
            .signal(signal)
            .goes_on_as(String::new())
            .run(self.run.clone())
            .send(&format!("{}/ended", self.run), WITHIN)
            .await;
        self.told(sent)
    }

    /// The run ends for `how`, with no exit of the agent to say it: nothing had been started, or it could not be.
    pub async fn end_now(&self, how: Ending) -> Result<(), RecordError> {
        self.ended(how, 0, 0).await
    }

    /// The runner asks the run to end, for `why`.
    pub async fn end_run(&self, why: Ending, until: Timestamp) -> Result<(), RecordError> {
        let sent = self
            .client
            .end_run(self.root())
            .why(why)
            .until(until)
            .send(self.command_id(&format!("end/{why:?}")), WITHIN)
            .await;
        self.told(sent)
    }

    async fn turn_ended(&self, how: &TurnEnd, text: String) -> Result<(), RecordError> {
        let goes_on = std::mem::take(&mut self.state().goes_on);
        // [inferred] A turn that failed is a turn that was cut, with what it said as its text: the run has no word for a failed one.
        let (how_run, text) = match how {
            TurnEnd::Answered => (TurnHow::Completed, text),
            TurnEnd::Failed(why) => (TurnHow::Cut, why.clone()),
            TurnEnd::Cut => (TurnHow::Interrupted, text),
            TurnEnd::Limit => (TurnHow::Limit, text),
        };
        let sent = self
            .client
            .record_turn_ended(self.root())
            .how(how_run)
            .text(text)
            .goes_on(goes_on)
            .send(&self.id("turn-ended"), WITHIN)
            .await;
        let told = self.told(sent);
        // A one-off request has the one turn: its answer is its end. A limit ends it by itself, with its own time.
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
                    let sent = self
                        .client
                        .record_agent_started(self.root())
                        .conversation(conversation.to_string())
                        .pid(process.pid)
                        .process_started(process.started)
                        .send(&format!("{}/started", self.run), WITHIN)
                        .await;
                    self.told(sent)
                }
                Seen::CouldNotStart { .. } => {
                    // A start that a stop or an end overtook did not fail: it was ended.
                    let how = self.state().ending.unwrap_or(Ending::CouldNotStart);
                    self.ended(how, 0, 0).await
                }
                Seen::TurnStarted { messages } => {
                    let sent = self
                        .client
                        .record_turn_started(self.root())
                        .took(messages.iter().map(ToString::to_string).collect())
                        .typed(String::new())
                        .send(&self.id("turn-started"), WITHIN)
                        .await;
                    self.told(sent)
                }
                // What the agent writes while it writes is passed on to whoever watches, and recorded nowhere.
                Seen::Wrote { .. } => Ok(()),
                Seen::TurnGoesOn => {
                    self.state().goes_on = true;
                    Ok(())
                }
                Seen::TurnEnded { how, text, .. } => self.turn_ended(&how, text).await,
                Seen::MessageRefused { message, .. } => {
                    self.not_taken(message.as_str(), NotTaken::Refused).await
                }
                Seen::LimitReached {
                    until,
                    waits_by_itself,
                } => {
                    let until = until.map_or(Timestamp::UNIX_EPOCH, timestamp);
                    let sent = self
                        .client
                        .record_limit_reached(self.root())
                        .until(until)
                        .send(&self.id("limit"), WITHIN)
                        .await;
                    let told = self.told(sent);
                    if waits_by_itself {
                        return told;
                    }
                    self.end_run(Ending::Limit, until).await.and(told)
                }
                Seen::AgentExited { code, signal, .. } => {
                    let how = self.state().ending.unwrap_or(match signal {
                        Some(_) => Ending::Killed,
                        None => Ending::Exited,
                    });
                    self.ended(how, code.unwrap_or_default(), signal.unwrap_or_default())
                        .await
                }
            }
        })
    }
}
