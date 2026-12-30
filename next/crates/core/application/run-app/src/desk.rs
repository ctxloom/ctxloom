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

use crate::facts::timestamp;

/// How long a call to the run's own App is given: the run's store is in this process.
const WITHIN: Duration = Duration::from_secs(10);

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

type Waiting = BTreeMap<String, watch::Sender<Option<Settled>>>;

/// The asks of one run that this process holds.
pub struct Desk {
    client: RunClient,
    root: Uuid,
    run: String,
    clock: Arc<dyn Clock>,
    wait: Duration,
    runtime: Handle,
    waiting: Mutex<Waiting>,
    /// What a one-off request does when its ask was declined for want of an answer: the call of the first one.
    declined: watch::Sender<Option<String>>,
}

impl Desk {
    /// The desk of `run`; an ask waits `wait`, by `clock`, for an answer.
    pub fn new(
        client: RunClient,
        run: &str,
        clock: Arc<dyn Clock>,
        wait: Duration,
        runtime: Handle,
    ) -> Desk {
        Desk {
            client,
            root: Uuid::from_bytes(worker_rules::run_root(run)),
            run: run.to_owned(),
            clock,
            wait,
            runtime,
            waiting: Mutex::new(Waiting::new()),
            declined: watch::channel(None).0,
        }
    }

    /// Tells the call of the first ask that was declined for want of an answer, once there is one.
    pub fn declined(&self) -> watch::Receiver<Option<String>> {
        self.declined.subscribe()
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The id of the command that `what` of the ask of `call` is: the same call, the same id, so that a repeat decides once.
    fn command_id(&self, what: &str, call: &str) -> Uuid {
        Uuid::from_bytes(
            *uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_OID,
                format!("{}/{what}/{call}", self.run).as_bytes(),
            )
            .as_bytes(),
        )
    }

    fn root(&self) -> RunRoot {
        RunRoot::of(self.root.clone())
    }

    fn channel(&self, call: &str) -> watch::Receiver<Option<Settled>> {
        self.waiting()
            .entry(call.to_owned())
            .or_insert_with(|| watch::channel(None).0)
            .subscribe()
    }

    /// The run recorded that the ask of `call` ended. Told by the reactor, once for each ask; the first end stands.
    pub fn settle(&self, call: &str, how: AskHow, option: &str) {
        if how == AskHow::Declined {
            self.declined.send_if_modified(|first| {
                first
                    .is_none()
                    .then(|| *first = Some(call.to_owned()))
                    .is_some()
            });
        }
        let sender = self
            .waiting()
            .entry(call.to_owned())
            .or_insert_with(|| watch::channel(None).0)
            .clone();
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
        let until = now.checked_add(self.wait).unwrap_or(now);
        let recorded = self
            .client
            .ask_permission(self.root())
            .call(call)
            .tool(tool)
            .input(String::from_utf8_lossy(&input).into_owned())
            .options(options)
            .when(timestamp(now))
            .until(timestamp(until))
            .send(self.command_id("ask", call), WITHIN)
            .await
            .map_err(|e| Unasked::NotRecorded(e.to_string()))?;
        match recorded {
            Answer::Refused(_) => return Err(Unasked::RunOver),
            Answer::Accepted(accepted) => {
                let first = accepted.events().is_ok_and(|events| !events.is_empty());
                if first {
                    self.arm(call, until, told.clone());
                }
            }
        }
        loop {
            if let Some(settled) = told.borrow_and_update().clone() {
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

    /// The time is over: the run is told, and it declines the ask if it is open still; the reactor then tells the call that waits.
    /// A record that cannot take it now is tried again after the same time the ask was given, on the same clock.
    async fn overdue(&self, call: &str) {
        loop {
            let sent = self
                .client
                .record_ask_overdue(self.root())
                .call(call)
                .send(&format!("{}/overdue/{call}", self.run), WITHIN)
                .await;
            if sent.is_ok() {
                return;
            }
            // The call that waits is told that nobody answered whatever the record does.
            self.settle(call, AskHow::Declined, "");
            let now = self.clock.now();
            self.clock
                .sleep_until(now.checked_add(Duration::from_secs(1)).unwrap_or(now))
                .await;
        }
    }
}
