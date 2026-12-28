//! The run's permission asks, as this process holds them for the agent's calls that wait.
//!
//! The run's record decides how an ask ends (an answer, a decline when its time is over, a close with the turn) and which comes
//! first. The [`Desk`] only lets the waiting call know: it puts the ask to the run, arms the time of the ask on the clock of this very
//! process (so that the ask is declined also while no daemon serves), and waits on the run's own end of the ask, which the reactor
//! hears and tells it. A call waits on a channel: it holds no lock and no thread of the runtime.
//!
//! What the agent's program asked to do is kept as it was sent. It is in the run's events and goes nowhere else: no log, no error.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Answer;
use run::domain::{AskEnd, RunClient, RunRoot};
use tokio::runtime::Handle;
use tokio::sync::watch;
use worker_ports::Clock;

/// How long a call to the run's own App is given: the run's store is in this process.
const WITHIN: Duration = Duration::from_secs(10);

/// How long the record of a decline is tried before the call that waits is told, in real time. [inferred]
const DECLINE_TRY: Duration = Duration::from_secs(2);
/// How long, on ctxloom's clock, before a decline that could not be recorded is tried again. [inferred]
const DECLINE_AGAIN: Duration = Duration::from_secs(1);

/// How an ask ended, as the run recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub how: AskEnd,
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
    clock: Arc<dyn Clock>,
    wait: Duration,
    runtime: Handle,
    waiting: Mutex<Waiting>,
    /// The call of the first ask whose time was over with nobody answering: a one-off request ends at it.
    declined: watch::Sender<Option<String>>,
    /// What the agent wrote before the ask is put on record first, when its text is gathered.
    before: Mutex<Option<Arc<dyn crate::Flushes>>>,
}

fn timestamp(at: worker_rules::At) -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp::UNIX_EPOCH
        .checked_add(at.since_epoch())
        .unwrap_or(angzarr_embedded::Timestamp::UNIX_EPOCH)
}

impl Desk {
    /// The desk of the run whose stream is `root`; an ask waits `wait`, by `clock`, for an answer.
    pub fn new(
        client: RunClient,
        root: Uuid,
        clock: Arc<dyn Clock>,
        wait: Duration,
        runtime: Handle,
    ) -> Desk {
        Desk {
            client,
            root,
            clock,
            wait,
            runtime,
            waiting: Mutex::new(Waiting::new()),
            declined: watch::channel(None).0,
            before: Mutex::new(None),
        }
    }

    /// Tells the call of the first ask that the run declined for want of an answer, once there is one.
    pub fn declined(&self) -> watch::Receiver<Option<String>> {
        self.declined.subscribe()
    }

    /// What must be on record before an ask is put to the run.
    pub fn flush_before_asking(&self, before: Arc<dyn crate::Flushes>) {
        *self.before.lock().unwrap_or_else(PoisonError::into_inner) = Some(before);
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The id of the command that `what` of the ask of `call` is: the same call, the same id, so that a repeat decides once.
    fn command_id(&self, what: &str, call: &str) -> Uuid {
        let name = format!("{:?}/{what}/{call}", self.root.value);
        Uuid::from_bytes(
            *uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, name.as_bytes()).as_bytes(),
        )
    }

    fn root(&self) -> RunRoot {
        use angzarr_embedded::markup::AggregateRoot as _;
        RunRoot::of(self.root.clone())
    }

    /// The channel that tells how the ask of `call` ended, made before the ask is put so that an end that comes at once is not missed.
    fn channel(&self, call: &str) -> watch::Receiver<Option<Settled>> {
        self.waiting()
            .entry(call.to_owned())
            .or_insert_with(|| watch::channel(None).0)
            .subscribe()
    }

    /// The run recorded that the ask of `call` ended. Told by the reactor, once for each ask; the first end stands.
    pub fn settle(&self, call: &str, how: AskEnd, option: &str) {
        if how == AskEnd::Declined {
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
        let before = self
            .before
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(before) = before {
            before.flush().await;
        }
        let now = self.clock.now();
        let until = now.checked_add(self.wait).unwrap_or(now);
        let recorded = self
            .client
            .ask_permission(self.root())
            .call(call)
            .tool(tool)
            .input(input)
            .options(options)
            .at(timestamp(now))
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
                () = desk.clock.sleep_until(until) => desk.decline(&call).await,
            }
        }));
    }

    /// The time is over. The call that waits is told that nobody answered whatever the record does: the run's record is tried for a
    /// short time, and when it cannot be written now the call ends as declined all the same and the record follows, tried again each
    /// [`DECLINE_AGAIN`] of the clock until the run has it. What the run recorded first (an answer) stands in the record; the call has
    /// been told what it was told.
    async fn decline(&self, call: &str) {
        let mut first = true;
        loop {
            let tried = tokio::time::timeout(
                DECLINE_TRY,
                self.client
                    .decline_permission(self.root())
                    .call(call)
                    .send(self.command_id("decline", call), WITHIN),
            )
            .await;
            if matches!(tried, Ok(Ok(_))) {
                return;
            }
            if first {
                self.settle(call, AskEnd::Declined, "");
                first = false;
            }
            let now = self.clock.now();
            self.clock
                .sleep_until(now.checked_add(DECLINE_AGAIN).unwrap_or(now))
                .await;
        }
    }
}
