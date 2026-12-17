//! What the daemon asks of the services in its domain before it reports
//! ready (`grpc.health.v1`'s `ctxloom.v1.Ctxloom`): the list is computed once
//! at start-up from the daemon's runtime, configuration and build, run once,
//! and shown in `daemon status`.
//!
//! The event store is always in the list, probed through the store port's
//! own `head` (each adapter answers for itself) of a stream no one writes,
//! never through code that knows which adapter it is. A service the daemon will not use has no
//! entry: probing it would hold the daemon back for something it does not
//! need.

use angzarr_embedded::{EventStore, StreamRef};
use daemon_proto::v1::readiness_probe::Outcome;
use daemon_proto::v1::{self, ReadinessProbe};

use crate::foreign::notice_of;

/// The aggregate of the stream the event store probe reads the head of: one
/// no one writes, so the read of it is empty and creates nothing.
const PROBE_AGGREGATE: &str = "ctxloom-health-probe";

/// The event store's name in the list.
pub(crate) const EVENT_STORE: &str = "event-store";

/// A service the daemon probes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Probe {
    /// The event store, through the store port.
    EventStore,
}

impl Probe {
    fn service(self) -> &'static str {
        match self {
            Probe::EventStore => EVENT_STORE,
        }
    }
}

/// The probes of one daemon, in the order they run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Probes(Vec<Probe>);

impl Probes {
    /// The probes of this daemon's domain.
    pub(crate) fn computed() -> Probes {
        Probes(vec![Probe::EventStore])
    }

    /// The list before any probe ran.
    pub(crate) fn pending(&self) -> Vec<ReadinessProbe> {
        self.0
            .iter()
            .map(|probe| report(*probe, Outcome::Pending, None))
            .collect()
    }

    /// Every probe run, over the daemon's event store.
    pub(crate) async fn run<S: EventStore>(&self, store: &S) -> Vec<ReadinessProbe> {
        let mut reports = Vec::with_capacity(self.0.len());
        for probe in &self.0 {
            let asked = match probe {
                Probe::EventStore => store
                    .head(StreamRef::main(PROBE_AGGREGATE, uuid::Uuid::nil()))
                    .await
                    .map(|_| ()),
            };
            reports.push(match asked {
                Ok(()) => report(*probe, Outcome::Passed, None),
                Err(e) => report(*probe, Outcome::Failed, Some(notice_of(&e))),
            });
        }
        reports
    }
}

fn report(probe: Probe, outcome: Outcome, why: Option<v1::Notice>) -> ReadinessProbe {
    ReadinessProbe {
        service: probe.service().to_string(),
        outcome: outcome as i32,
        why,
    }
}

/// Whether every probe in `report` passed.
pub(crate) fn passed(report: &[ReadinessProbe]) -> bool {
    report
        .iter()
        .all(|probe| probe.outcome == Outcome::Passed as i32)
}

#[cfg(test)]
#[path = "probes.test.rs"]
mod tests;
