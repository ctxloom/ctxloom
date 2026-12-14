//! A test-only domain that consumes the scheduler. `dummy` records a deadline
//! ([`SetDeadline`] -> [`DeadlineSet`]) and closes ([`Close`] -> [`DummyClosed`]); the
//! wiring crate's `ArmsDeadlinePolicy` asks the scheduler for an alarm at the deadline and
//! withdraws it on close, and its `SchedulerDummyDeliveryPolicy` hands the dummy
//! [`RecordDeadlineAlarmReached`], which it re-checks against its own deadline and records
//! as [`DeadlinePassed`] only if it still matches.

use angzarr_embedded::markup::{Context, Failed, PageContext, Report, Unrefusable};
use angzarr_embedded::Timestamp;

/// The generated wire types, as the domain layer names them. The anchor
/// message (`DummyState`) is a declaration only, never constructed.
#[allow(dead_code)]
mod wire {
    include!(concat!(
        env!("OUT_DIR"),
        "/io.angzarr.scheduler.fixture.v1.rs"
    ));
}
/// The domain layer, public: the wiring crate reads the dummy's types and roots here.
pub mod domain {
    include!(concat!(
        env!("OUT_DIR"),
        "/io.angzarr.scheduler.fixture.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_dummy {
    pub use crate::DummyAggregate as DefaultDummy;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

pub use domain::*;

/// The domain's name.
pub const DUMMY_DOMAIN: &str = "dummy";
/// The one alarm id the dummy arms.
pub const DEADLINE_ALARM: &str = "deadline";

/// The dummy, folded from its stream.
#[derive(Clone, Debug, Default)]
pub struct DummyAggregate {
    pub deadline: Option<Timestamp>,
    pub closed: bool,
    pub passed: bool,
}

impl crate::domain::Dummy for DummyAggregate {
    fn set_deadline(
        &self,
        cmd: &SetDeadline,
        _ctx: &Context,
    ) -> Result<SetDeadlineEmits<Self>, Failed<Unrefusable>> {
        Ok(DeadlineSet {
            deadline: cmd.deadline,
        }
        .into())
    }

    fn close(&self, _cmd: &Close, _ctx: &Context) -> Result<CloseEmits<Self>, Failed<Unrefusable>> {
        Ok(DummyClosed {}.into())
    }

    /// The scheduler says the deadline is reached: re-checked against this
    /// dummy's own arming, recorded only if it is still the deadline and the
    /// dummy is still open and has not passed yet.
    fn record_deadline_alarm_reached(
        &self,
        fact: &RecordDeadlineAlarmReached,
        _ctx: &Context,
    ) -> Result<RecordDeadlineAlarmReachedEmits, Bug> {
        let live = !self.closed && !self.passed;
        let matches = fact.alarm_id == DEADLINE_ALARM && self.deadline == Some(fact.at);
        Ok(if live && matches {
            DeadlinePassed { at: fact.at }.into()
        } else {
            RecordDeadlineAlarmReachedEmits::none()
        })
    }

    fn apply_deadline_set(state: &mut Self, event: &DeadlineSet, _page: &PageContext<'_>) {
        state.deadline = Some(event.deadline);
    }

    fn apply_dummy_closed(state: &mut Self, _event: &DummyClosed, _page: &PageContext<'_>) {
        state.closed = true;
    }

    fn apply_deadline_passed(state: &mut Self, _event: &DeadlinePassed, _page: &PageContext<'_>) {
        state.passed = true;
    }

    /// Snapshots the folded dummy as its anchor, which holds every field of it.
    fn snapshot(&self) -> Option<DummyState> {
        Some(DummyState {
            deadline: self.deadline,
            closed: self.closed,
            passed: self.passed,
        })
    }

    fn restore(&mut self, anchor: DummyState) -> Result<(), Report> {
        self.deadline = anchor.deadline;
        self.closed = anchor.closed;
        self.passed = anchor.passed;
        Ok(())
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
