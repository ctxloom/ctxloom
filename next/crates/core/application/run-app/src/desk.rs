//! The run's permission asks, as this process holds them for the agent's calls that wait.
//!
//! The run's record decides how an ask ends (an answer, a decline when its time is over, a close with the turn) and which comes first.
//! The [`Desk`] lets the waiting call know: it puts the ask to the run, arms the time of the ask on the clock of this very process (so
//! that the ask is declined also while no daemon serves), and waits for the end of the ask, which the reactor hears in the run's events
//! and tells it. A call waits on a channel: it holds no lock and no thread of the runtime.
//!
//! What the agent's program asked to do is kept as it was sent. It is in the run's events and goes nowhere else: no log, no error.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Answer;
use run_v2::domain::{AskHow, RunClient, RunRoot};
use tokio::runtime::Handle;
use tokio::sync::watch;
use worker_ports::Clock;

use crate::facts::{timestamp, Facts};

/// How long a call to the run's own App is given: the run's store is in this process.
const WITHIN: Duration = Duration::from_secs(10);

/// How long the record is given to take the end of an ask, once its time is over, before the call is told that nobody answered.
const DECLINE_TRY: Duration = Duration::from_secs(1);

/// How an ask ended, as the run recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub how: AskHow,
    /// The option that answered it, when it was answered.
    pub option: String,
}

/// Why an ask could not be put or waited for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unasked {
    /// The run is over: there is no turn to wait in.
    RunOver,
    /// The record did not take the ask now; the agent's call is the same call when it is repeated.
    NotRecorded(String),
}

type OpenCalls = BTreeMap<String, watch::Sender<Option<Settled>>>;

/// How long an ask waits, as the run's own record says it: read at each ask from the launch of the run's start, so that the desk keeps none.
pub trait AskTime: Send + Sync {
    /// The time that the start was judged with; none if the record says none.
    fn of_the_start(&self) -> futures::future::BoxFuture<'_, Option<Duration>>;

    /// How the ask of `call` ended, as the run's record has it; none if it has not ended or the record cannot be read. A call that comes
    /// again after its answer is told from this, so that the desk holds nothing of an ask that is over.
    fn of_the_end(&self, call: &str) -> futures::future::BoxFuture<'_, Option<Settled>>;
}

/// What an ask waits when the record of the start says nothing, given when the desk is made.
struct AskWait(Duration);

/// The asks of one run that this process holds.
pub struct Desk {
    client: RunClient,
    /// What tells the run that an ask is overdue, until the store takes it.
    facts: Arc<Facts>,
    clock: Arc<dyn Clock>,
    /// What an ask waits when the record of the start says nothing: given when the desk is made.
    wait: AskWait,
    times: Arc<dyn AskTime>,
    runtime: Handle,
    waiting: Mutex<OpenCalls>,
}

impl Desk {
    /// The desk of `run`; an ask waits `wait`, by `clock`, for an answer.
    pub fn new(
        client: RunClient,
        facts: Arc<Facts>,
        clock: Arc<dyn Clock>,
        wait: Duration,
        times: Arc<dyn AskTime>,
        runtime: Handle,
    ) -> Desk {
        Desk {
            client,
            facts,
            clock,
            wait: AskWait(wait),
            times,
            runtime,
            waiting: Mutex::new(OpenCalls::new()),
        }
    }

    fn waiting(&self) -> MutexGuard<'_, OpenCalls> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many calls wait for the end of their ask now: a call that has its answer is let go.
    pub fn open_calls(&self) -> usize {
        self.waiting().len()
    }

    /// The call has its answer, or gives up: it is let go of. The run's record holds what it was told, for a repeat of the call.
    fn release(&self, call: &str) {
        self.waiting().remove(call);
    }

    /// The id of the command that `what` of the ask of `call` is: the same call, the same id, so that a repeat decides once.
    fn command_id(&self, what: &str, call: &str) -> Uuid {
        Uuid::from_bytes(
            *uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_OID,
                format!("{}/{what}/{call}", self.facts.run()).as_bytes(),
            )
            .as_bytes(),
        )
    }

    fn root(&self) -> RunRoot {
        RunRoot::of(Uuid::from_bytes(worker_rules::run_root(self.facts.run())))
    }

    fn channel(&self, call: &str) -> watch::Receiver<Option<Settled>> {
        self.waiting()
            .entry(call.to_owned())
            .or_insert_with(|| watch::channel(None).0)
            .subscribe()
    }

    /// The run recorded that the ask of `call` ended. Told by the reactor, once for each ask; the first end stands.
    pub fn settle(&self, call: &str, how: AskHow, option: &str) {
        // A call that does not wait has nothing to be told: the run's record has the end, for a call that comes again.
        let Some(sender) = self.waiting().get(call).cloned() else {
            return;
        };
        sender.send_if_modified(|settled| {
            settled
                .is_none()
                .then(|| {
                    *settled = Some(Settled {
                        how,
                        option: option.to_owned(),
                    });
                })
                .is_some()
        });
    }

    /// Puts the ask to the run and waits until it has ended. The same call again is the same ask and gets the same answer.
    pub async fn ask(
        self: &Arc<Self>,
        call: &str,
        tool: &str,
        input: Vec<u8>,
        options: Vec<String>,
    ) -> Result<Settled, Unasked> {
        let mut told = self.channel(call);
        let now = self.clock.now();
        let wait = self.times.of_the_start().await.unwrap_or(self.wait.0);
        let until = now.checked_add(wait).unwrap_or(now);
        let recorded = self
            .client
            .ask_permission(self.root())
            .call(call)
            .tool(tool)
            .input(String::from_utf8_lossy(&input).into_owned())
            .options(options)
            .when(timestamp(now))
            .until(timestamp(until))
            .send_with(
                angzarr_embedded::SendOptions::new(self.command_id("ask", call)).within(WITHIN),
            )
            .await
            .map_err(|e| Unasked::NotRecorded(e.to_string()))?;
        self.facts.notify();
        match recorded {
            Answer::Refused(_) => return Err(Unasked::RunOver),
            Answer::Accepted(accepted) => {
                // The same call again, after its ask has ended (a repeat of a command is answered with what it recorded first): the
                // record has the answer, and the desk holds nothing of it.
                if let Some(settled) = self.times.of_the_end(call).await {
                    self.release(call);
                    return Ok(settled);
                }
                if accepted.events().is_ok_and(|events| !events.is_empty()) {
                    self.arm(call, until, told.clone());
                }
            }
        }
        loop {
            if let Some(settled) = told.borrow_and_update().clone() {
                self.release(call);
                return Ok(settled);
            }
            if told.changed().await.is_err() {
                return Err(Unasked::NotRecorded("the desk was closed".to_owned()));
            }
        }
    }

    /// The time of the ask: when it is over and the ask is still open, the run declines it. The run decides which comes first.
    fn arm(
        self: &Arc<Self>,
        call: &str,
        until: worker_rules::At,
        mut told: watch::Receiver<Option<Settled>>,
    ) {
        let (desk, call) = (Arc::clone(self), call.to_owned());
        drop(self.runtime.spawn(async move {
            let ended = async {
                while told.borrow_and_update().is_none() {
                    if told.changed().await.is_err() {
                        return;
                    }
                }
            };
            tokio::select! {
                () = ended => {}
                () = desk.clock.sleep_until(until) => desk.overdue(&call).await,
            }
        }));
    }

    /// The time is over: the run is told, until the store takes it, and it declines the ask if it is open still; the reactor then tells
    /// the call that waits, and for a one-off request only after the end of the request is on record, so that its agent cannot go on and
    /// answer first. For a person's own worker the call is told nothing before the run has it on record, unless the record cannot be
    /// written within a short time: then it is told that nobody answered all the same, and the run is still told until it has it. What the
    /// run recorded first (an answer) stands in the record; an answer recorded after the time of the ask is too late, whatever the call
    /// was told.
    async fn overdue(&self, call: &str) {
        let told = self.facts.ask_overdue(call);
        tokio::pin!(told);
        if self.facts.one_off() {
            let _ = told.await;
            return;
        }
        match tokio::time::timeout(DECLINE_TRY, &mut told).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => self.settle(call, AskHow::Declined, ""),
            Err(_) => {
                self.settle(call, AskHow::Declined, "");
                let _ = told.await;
            }
        }
    }
}
