//! The scheduler's clock loop.
//!
//! [`SchedulerLoop::tick`] is the unit: one step with no sleeping. It catches
//! a HELD due model up over the scheduler streams, and for every alarm armed
//! at or before `now`, in instant order, sends the scheduler the private
//! fact `RecordAlarmDue` under the deterministic id `alarm:<stream>/<alarm_id>@<at>`
//! and the arming event's correlation. The scheduler re-checks it and records
//! `AlarmFired`; the target's delivery policy then delivers the alarm to its
//! target, all inside that one call. [`SchedulerLoop::run`] repeats `tick`
//! over a [`Clock`] and a [`Wait`]; tests drive `tick`.
//!
//! The model is the loop's own ([`SchedulerLoop::new`]), or one it shares
//! with an application's kernel ([`SchedulerLoop::sharing`]), which folds
//! each commit inline as well, so an alarm armed in process is in the model
//! before the loop's next catch-up.
//!
//! Exactly once: a re-sent `RecordAlarmDue` is a DUPLICATE by its id; the
//! scheduler's own re-check covers a moved or cancelled alarm; a fresh loop
//! over the same store rebuilds its model from the streams, in which a fired
//! alarm is gone and an alarm that came due while no loop ran is simply due
//! (it fires once, late, with the instant it was armed at).

mod error;

use std::time::Duration;

use angzarr_embedded::angzarr_ports::Changes;
use angzarr_embedded::markup::pack_message;
use angzarr_embedded::v1::{event_page, Cover, FactOrigin, ReferenceBook, Uuid};
use angzarr_embedded::{
    Catalog, CatchUp, Failure, Handled, Payload, Processed, ProjectorHandler, ReadStore,
    ReferenceBookExt, Sampled, Store, Timestamp,
};
use scheduler::{alarm_external_id, stream_for, RecordAlarmDue, SchedulerEvent, SCHEDULER_DOMAIN};
use scheduler_due::{catch_up, DueAlarm, DueModel, ReadsDue};
use scheduler_ports::{Clock, Wait};
use std::convert::Infallible;

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{LoopError, EN_US};

/// Where the loop sends its clock facts: the application, which records each as a call and
/// feeds the receivers it sets off before it answers, never a bare kernel (a bare kernel's
/// call hands nothing to a policy, a process manager or a projector).
pub trait Sends: Send + Sync {
    /// The catalog of what is registered: how the due model's catch-up upcasts a stream.
    fn catalog(&self) -> &Catalog;

    /// `book`, a fact, recorded as of `sampled`; what the call answered.
    fn record(
        &self,
        book: ReferenceBook,
        sampled: &Sampled,
    ) -> impl std::future::Future<Output = Result<Handled, Failure<Infallible>>> + Send;
}

/// What the scheduler did with one alarm that was due.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sent {
    /// It recorded `AlarmFired` (and delivery ran).
    Fired,
    /// The fact's id already has events on the stream: sent before.
    Duplicate,
    /// Applied and recorded nothing, or parked by the kernel.
    Nothing,
}

/// What one tick did.
#[derive(Debug, Default)]
pub struct Tick {
    /// Each alarm that was due, earliest instant first, with what became of it.
    pub sent: Vec<(DueAlarm, Sent)>,
    /// Each alarm whose fact the kernel refused or failed, with the failure's
    /// code. The alarm stays due, so the next tick sends it again.
    pub failed: Vec<(DueAlarm, String)>,
    /// The streams the due model could not read; held where they were.
    pub unread: Vec<Cover>,
    /// The earliest armed instant after `now`: when to wake next.
    pub next: Option<Timestamp>,
}

impl Tick {
    /// The alarms that fired this tick.
    pub fn fired(&self) -> Vec<&DueAlarm> {
        self.sent
            .iter()
            .filter(|(_, sent)| *sent == Sent::Fired)
            .map(|(alarm, _)| alarm)
            .collect()
    }
}

/// The loop: a due model, held in memory, over a store.
pub struct SchedulerLoop<M = DueModel> {
    due: CatchUp<M>,
}

impl Default for SchedulerLoop {
    fn default() -> Self {
        SchedulerLoop::new()
    }
}

impl SchedulerLoop {
    /// A loop with an empty model of its own: its first tick rebuilds it
    /// from each stream's start.
    pub fn new() -> SchedulerLoop {
        SchedulerLoop { due: catch_up() }
    }
}

impl<M: ProjectorHandler + ReadsDue> SchedulerLoop<M> {
    /// A loop over `model`, a due model it shares (an application's kernel
    /// folds each commit into it too): its first tick catches it up from
    /// each stream's start, each page folded once however it arrives.
    pub fn sharing(model: M) -> SchedulerLoop<M> {
        SchedulerLoop {
            due: CatchUp::new(&[SCHEDULER_DOMAIN], model)
                .expect("a due model reads the scheduler domain"),
        }
    }

    /// One step: catch the model up, then fire every alarm armed at or before
    /// `now`. No sleeping and no clock: `now` is the caller's.
    pub async fn tick<S>(
        &mut self,
        sends: &impl Sends,
        store: &S,
        now: Timestamp,
    ) -> Result<Tick, LoopError>
    where
        S: Store + ReadStore + Processed + Changes,
    {
        let mut tick = Tick::default();
        let caught = self
            .due
            .step_if_changed(store, sends.catalog())
            .await
            .map_err(|error| LoopError::CatchUpFailed {
                reason: error.to_string(),
            })?;
        tick.unread = caught
            .map(|caught| caught.failures().iter().map(|(c, _)| c.clone()).collect())
            .unwrap_or_default();
        let due = self
            .due
            .projector()
            .read_due(move |due| due.due_at_or_before(&now))
            .await;
        for alarm in due {
            match fire(sends, &alarm, now).await {
                Ok(sent) => tick.sent.push((alarm, sent)),
                Err(code) => tick.failed.push((alarm, code)),
            }
        }
        tick.next = self
            .due
            .projector()
            .read_due(move |due| due.next_after(&now))
            .await;
        Ok(tick)
    }

    /// Tick on `clock`, then wait `pause(now, next, every)` on `wait`, again
    /// and again while `more`, asked after each tick with what it did, says
    /// so. Returns when it does not, or at an error.
    pub async fn run<S>(
        &mut self,
        sends: &impl Sends,
        store: &S,
        clock: &dyn Clock,
        wait: &dyn Wait,
        every: Duration,
        mut more: impl FnMut(&Tick) -> bool,
    ) -> Result<(), LoopError>
    where
        S: Store + ReadStore + Processed + Changes,
    {
        loop {
            let now = clock.now();
            let tick = self.tick(sends, store, now).await?;
            if !more(&tick) {
                return Ok(());
            }
            wait.wait(pause(&now, tick.next.as_ref(), every)).await;
        }
    }
}

/// How long to wait after a tick at `now`: until the next armed instant, but
/// never longer than `every`, the poll that bounds how late a newly armed,
/// earlier alarm is noticed.
pub fn pause(now: &Timestamp, next: Option<&Timestamp>, every: Duration) -> Duration {
    let Some(next) = next else {
        return every;
    };
    let seconds = u64::try_from(next.seconds.saturating_sub(now.seconds)).unwrap_or(0);
    let nanos = i64::from(next.nanos) - i64::from(now.nanos);
    let until = Duration::from_secs(seconds)
        .saturating_add(Duration::from_nanos(nanos.max(0).unsigned_abs()))
        .saturating_sub(Duration::from_nanos(nanos.min(0).unsigned_abs()));
    until.min(every)
}

/// The clock's fact for `alarm`, sent to the application; what it came to, or the
/// failure's code.
async fn fire(sends: &impl Sends, alarm: &DueAlarm, now: Timestamp) -> Result<Sent, String> {
    let external_id = alarm_external_id(&alarm.target, &alarm.alarm_id, &alarm.at);
    let cover = Cover {
        aggregate: SCHEDULER_DOMAIN.to_string(),
        root: Some(stream_for(&alarm.target)),
        edition: alarm.target.edition.clone(),
    };
    let due = RecordAlarmDue {
        alarm_id: alarm.alarm_id.clone(),
        at: alarm.at,
    };
    let mut book = ReferenceBook::fact(
        cover.clone(),
        pack_message(&due),
        FactOrigin {
            external_id: external_id.clone(),
            description: String::new(),
        },
    );
    if let Some(page) = book.page.as_mut() {
        page.correlation_id = alarm.correlation.clone();
    }
    // A fact's id is the kernel's derivation from its external id; the sample's command id
    // is unused for it.
    let sampled = Sampled {
        now,
        command_id: Uuid::default(),
    };
    match sends.record(book, &sampled).await {
        Ok(Handled::Applied(recorded)) => {
            let root = cover.root.as_ref();
            let fired = recorded
                .books()
                .iter()
                .filter(|book| {
                    book.cover.as_ref().map(|c| (&c.aggregate, c.root.as_ref()))
                        == Some((&cover.aggregate, root))
                })
                .flat_map(|book| &book.pages)
                .filter_map(|page| match &page.body {
                    Some(event_page::Body::Event(event)) => Some(event),
                    _ => None,
                })
                .any(|payload| {
                    matches!(
                        SchedulerEvent::from_any(payload),
                        Ok(SchedulerEvent::AlarmFired(_))
                    )
                });
            Ok(if fired { Sent::Fired } else { Sent::Nothing })
        }
        Ok(Handled::Duplicate(..)) => Ok(Sent::Duplicate),
        Err(failure) => Err(failure_code(&failure)),
    }
}

fn failure_code(failure: &Failure<Infallible>) -> String {
    use coded_diagnostic::Diagnostic as _;
    failure.code().to_string()
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
