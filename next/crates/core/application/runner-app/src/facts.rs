//! What the body saw, as facts of the run.
//!
//! Every fact is sent under an id (its sender's name for it), so that a fact told twice records once. The id is made when
//! the report is first told and kept when the record refuses it, so that the telling again (the runner's, from the body's
//! `Trouble`) is the same fact: a run's end that the record refused is not recorded twice when it is sent again.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use angzarr_embedded::v1::Uuid;
use futures::future::BoxFuture;
use run::domain::{RunClient, RunRoot};
use words::domain::{Ending, TurnEnd};
use worker_ports::{RecordError, RunRecord, Seen};

/// How long a fact is given to be recorded: the run's own store is in this process.
const WITHIN: Duration = Duration::from_secs(10);

/// The prefix of the detail of a run's end by a usage limit that does not lift by itself, and the seconds since the epoch at
/// which it lifts, when the provider said. [inferred] The run's end holds no field for it; the policy reads it from here.
pub const LIMIT_UNTIL: &str = "limit-until:";

/// How long before a write that the record refused is tried again. [inferred]
const AGAIN: Duration = Duration::from_secs(1);

/// Tries `attempt` until it is recorded, or `over` says the run is, with `pause` between the tries.
pub async fn tried_until_recorded<F, Fut>(mut attempt: F, over: impl Fn() -> bool, pause: Duration)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<(), RecordError>>,
{
    while attempt().await.is_err() && !over() {
        tokio::time::sleep(pause).await;
    }
}

#[derive(Default)]
struct State {
    next: u64,
    /// What the record refused, with the id it was told under: a repeat of it is the same fact.
    refused: Vec<(Told, String)>,
    /// The turn that ends next goes on for what it did not name (told just before its end).
    goes_on: bool,
    /// The hang-up of a closed terminal was seen: the end that follows is the stop's, whether or not the stop is recorded yet.
    hung_up: bool,
    /// The runner ended the agent because the daemon speaks a protocol it cannot talk to: the exit that follows is the upgrade's.
    upgrading: bool,
    /// The run's end was recorded: nothing is told again to be recorded.
    over: bool,
    /// A limit that the program does not wait out, seen and not yet followed by the program's exit.
    limit: Option<Option<Duration>>,
}

/// What can be told: the body's reports, and the one thing that is not a report of the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Told {
    Seen(Seen),
    MaybeGiven {
        message: String,
        why: String,
    },
    /// The runner can take a hand-over: the run decides which of what waits goes now.
    Ready,
    /// The run's end, as it was decided when it was first told (a limit seen before it is part of it).
    Over {
        ending: Ending,
        code: Option<i32>,
        signal: Option<i32>,
        detail: String,
    },
}

/// The facts of one run, sent to the run's own aggregate.
pub struct RunFacts {
    client: RunClient,
    root: Uuid,
    state: Mutex<State>,
    /// How many tellings have come to an end, recorded or refused: what a wait for the record watches, so that nothing polls.
    told: tokio::sync::watch::Sender<u64>,
}

impl RunFacts {
    pub fn new(client: RunClient, root: Uuid) -> RunFacts {
        RunFacts {
            client,
            root,
            state: Mutex::new(State::default()),
            told: tokio::sync::watch::channel(0).0,
        }
    }

    /// The hang-up of the terminal was seen. An exit that is told from now on is a stop, since the agent hangs on the same
    /// terminal and ends with it: the stop that is being recorded may not be there when the exit is. An exit that was told before
    /// is the agent's own and stands (what is true then: the agent ended first).
    pub fn hung_up(&self) {
        self.state().hung_up = true;
    }

    /// A stop was asked, and the agent is being ended whether or not the record of the asking could be made: an exit that is told
    /// from now on is the stop's. The same as a hang-up of the terminal, which is a stop too.
    pub fn stop_asked(&self) {
        self.hung_up();
    }

    /// The end of the run that the record refused and has not taken since, as it is to be told to the worker by another way: how it ended
    /// (the words' number), its code and its signal.
    pub fn unrecorded_end(&self) -> Option<(i32, i32, i32)> {
        let state = self.state();
        state.refused.iter().find_map(|(told, _)| match told {
            Told::Over {
                ending,
                code,
                signal,
                ..
            } => Some((
                match ending {
                    Ending::Exited => 1,
                    Ending::Killed => 2,
                    Ending::Stopped => 3,
                    _ => return None,
                },
                code.unwrap_or_default(),
                signal.unwrap_or_default(),
            )),
            _ => None,
        })
    }

    /// The agent is ended now because the daemon speaks another protocol: an exit that is told from now on is the upgrade's, unless a
    /// stop was asked (the run itself makes that one a stop) or the program was at a usage limit.
    pub fn upgrading(&self) {
        self.state().upgrading = true;
    }

    /// The number of tellings that have come to an end. It only grows.
    pub fn told(&self) -> tokio::sync::watch::Receiver<u64> {
        self.told.subscribe()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn root(&self) -> RunRoot {
        use angzarr_embedded::markup::AggregateRoot as _;
        RunRoot::of(self.root.clone())
    }

    /// The id that `told` goes under: the one it went under when the record refused it, else a new one.
    fn id_of(&self, told: &Told) -> String {
        let mut state = self.state();
        if let Some(at) = state.refused.iter().position(|(was, _)| was == told) {
            return state.refused.remove(at).1;
        }
        state.next += 1;
        format!("{}-{}", kind(told), state.next)
    }

    fn refused(&self, told: Told, id: String) {
        self.state().refused.push((told, id));
    }

    /// A message that perhaps reached the agent: not offered again as new.
    pub fn maybe_given(
        &self,
        message: String,
        why: String,
    ) -> BoxFuture<'_, Result<(), RecordError>> {
        Box::pin(self.send(Told::MaybeGiven { message, why }))
    }

    /// The runner can take a hand-over now: the run hands over what may go, the most urgent first. Said when a message was posted
    /// (and once the runner is not held), not decided when it was posted, so that a more urgent message passes one that waits.
    pub fn ready_for_hand_over(&self) -> BoxFuture<'_, Result<(), RecordError>> {
        Box::pin(self.send(Told::Ready))
    }

    /// The hand-over is asked for until the record has it, or the run is over: a refused write is no reason for an idle agent to
    /// wait for ever for a message that no next report will bring.
    pub async fn ready_until_recorded(&self) {
        tried_until_recorded(|| self.ready_for_hand_over(), || self.state().over, AGAIN).await;
    }

    async fn send(&self, told: Told) -> Result<(), RecordError> {
        let id = self.id_of(&told);
        let done = self.deliver(&told, &id).await;
        if done.is_ok() && matches!(told, Told::Over { .. }) {
            self.state().over = true;
        }
        if done.is_err() {
            self.refused(told, id);
        }
        self.told.send_modify(|n| *n += 1);
        done
    }

    async fn deliver(&self, told: &Told, id: &str) -> Result<(), RecordError> {
        let failed = |e: angzarr_embedded::KernelError| RecordError::new(e.to_string());
        let root = self.root();
        match told {
            Told::MaybeGiven { message, why } => self
                .client
                .record_message_maybe_given(root)
                .message(message.clone())
                .why(why.clone())
                .send(id, WITHIN)
                .await
                .map(drop)
                .map_err(failed),
            Told::Ready => self
                .client
                .record_ready_for_hand_over(root)
                .send(id, WITHIN)
                .await
                .map(drop)
                .map_err(failed),
            Told::Over {
                ending,
                code,
                signal,
                detail,
            } => self
                .over(root, id, *ending, *code, *signal, detail.clone())
                .await
                .map_err(failed),
            Told::Seen(seen) => self.deliver_seen(seen, root, id).await.map_err(failed),
        }
    }

    async fn deliver_seen(
        &self,
        seen: &Seen,
        root: RunRoot,
        id: &str,
    ) -> Result<(), angzarr_embedded::KernelError> {
        match seen {
            Seen::AgentStarted {
                conversation,
                process,
            } => self
                .client
                .record_agent_started(root)
                .conversation(conversation.as_str())
                .pid(process.pid)
                .process_started(process.started.clone())
                .send(id, WITHIN)
                .await
                .map(drop),
            Seen::TurnStarted { messages } => self
                .client
                .record_turn_started(root)
                .messages(messages.iter().map(ToString::to_string).collect::<Vec<_>>())
                .send(id, WITHIN)
                .await
                .map(drop),
            Seen::TurnEnded {
                messages,
                how,
                text,
            } => {
                let (how, text) = match how {
                    worker_ports::TurnEnd::Answered => (TurnEnd::Answered, text.clone()),
                    worker_ports::TurnEnd::Failed(why) if text.is_empty() => {
                        (TurnEnd::Failed, why.clone())
                    }
                    worker_ports::TurnEnd::Failed(_) => (TurnEnd::Failed, text.clone()),
                    worker_ports::TurnEnd::Cut => (TurnEnd::Cut, text.clone()),
                    worker_ports::TurnEnd::Limit => (TurnEnd::Limit, text.clone()),
                };
                let goes_on = std::mem::take(&mut self.state().goes_on);
                self.client
                    .record_turn_ended(root)
                    .messages(messages.iter().map(ToString::to_string).collect::<Vec<_>>())
                    .how(how)
                    .text(text)
                    .goes_on(goes_on)
                    .send(id, WITHIN)
                    .await
                    .map(drop)
            }
            Seen::Wrote { text } => self
                .client
                .record_text(root)
                .text(text.as_str())
                .send(id, WITHIN)
                .await
                .map(drop),
            Seen::MessageRefused { message, why } => self
                .client
                .record_message_refused(root)
                .message(message.to_string())
                .why(why.clone())
                .send(id, WITHIN)
                .await
                .map(drop),
            // A program that waits out its limit stays in its run: the run records that it waits, and until when it said.
            Seen::LimitReached {
                until,
                waits_by_itself: true,
            } => self
                .client
                .record_limit_waiting(root)
                .until(until.map_or(0, |at| {
                    i64::try_from(at.since_epoch().as_secs()).unwrap_or(0)
                }))
                .send(id, WITHIN)
                .await
                .map(drop),
            // Not recorded by itself, and the end is told as `Told::Over`.
            Seen::TurnGoesOn
            | Seen::LimitReached { .. }
            | Seen::CouldNotStart { .. }
            | Seen::AgentExited { .. } => Ok(()),
        }
    }

    async fn over(
        &self,
        root: RunRoot,
        id: &str,
        ending: Ending,
        code: Option<i32>,
        signal: Option<i32>,
        detail: String,
    ) -> Result<(), angzarr_embedded::KernelError> {
        self.client
            .record_run_over(root)
            .ending(ending)
            .code(code.unwrap_or_default())
            .signal(signal.unwrap_or_default())
            .detail(detail)
            .send(id, WITHIN)
            .await
            .map(drop)
    }

    /// The run ended without its agent's own say (the next runner's, of a run that was lost).
    pub async fn lost(&self, detail: String) -> Result<(), RecordError> {
        self.send(Told::Over {
            ending: Ending::Lost,
            code: None,
            signal: None,
            detail,
        })
        .await
    }
}

fn limit_detail(until: Option<Duration>, detail: &str) -> String {
    match until {
        Some(at) => format!("{LIMIT_UNTIL}{} {detail}", at.as_secs()),
        None => detail.to_owned(),
    }
}

fn kind(told: &Told) -> &'static str {
    match told {
        Told::MaybeGiven { .. } => "maybe-given",
        Told::Ready => "ready",
        Told::Seen(Seen::AgentStarted { .. }) => "agent-started",
        Told::Seen(Seen::TurnStarted { .. }) => "turn-started",
        Told::Seen(Seen::TurnEnded { .. }) => "turn-ended",
        Told::Seen(Seen::Wrote { .. }) => "text",
        Told::Seen(Seen::MessageRefused { .. }) => "message-refused",
        Told::Seen(Seen::LimitReached { .. } | Seen::TurnGoesOn) => "limit-waiting",
        Told::Seen(Seen::CouldNotStart { .. } | Seen::AgentExited { .. }) | Told::Over { .. } => {
            "run-over"
        }
    }
}

impl RunRecord for RunFacts {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        Box::pin(async move {
            let told = match seen {
                Seen::TurnGoesOn => {
                    self.state().goes_on = true;
                    return Ok(());
                }
                Seen::LimitReached {
                    until,
                    waits_by_itself,
                } => {
                    if waits_by_itself {
                        // Recorded as it is: a program that waits is at its limit, and its run goes on.
                        Told::Seen(Seen::LimitReached {
                            until,
                            waits_by_itself,
                        })
                    } else {
                        // Told twice (the stream's notice names the time, the turn's end names none): the time is kept.
                        let mut state = self.state();
                        let time = until.map(worker_ports::At::since_epoch);
                        state.limit = Some(match (state.limit.flatten(), time) {
                            (Some(known), None) => Some(known),
                            (_, time) => time,
                        });
                        return Ok(());
                    }
                }
                Seen::CouldNotStart { why } => Told::Over {
                    ending: Ending::CouldNotStart,
                    code: None,
                    signal: None,
                    detail: why,
                },
                Seen::AgentExited {
                    code,
                    signal,
                    detail,
                } => {
                    let (limit, hung_up, upgrading) = {
                        let mut state = self.state();
                        (state.limit.take(), state.hung_up, state.upgrading)
                    };
                    let (ending, detail) = match (limit, signal) {
                        (None, _) if hung_up => (Ending::Stopped, detail),
                        (Some(until), _) => (Ending::Limit, limit_detail(until, &detail)),
                        (None, _) if upgrading => (Ending::Upgrade, detail),
                        (None, Some(_)) => (Ending::Killed, detail),
                        (None, None) => (Ending::Exited, detail),
                    };
                    Told::Over {
                        ending,
                        code,
                        signal,
                        detail,
                    }
                }
                other => Told::Seen(other),
            };
            self.send(told).await
        })
    }
}
