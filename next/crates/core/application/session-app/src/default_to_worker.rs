//! DefaultToWorker: what the session records that its worker decides by is told to the worker. A one-off request has none, and nothing
//! is sent. The policy sees the event alone: the worker's name is in the name of the session or of the run (`<worker>.<n>`,
//! `<worker>.<n>.<m>`), and a worker's name has no dot.

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use session::domain::{
    ModelChosen, RunEnded, RunTakenOver, SessionEnded, SessionGivenUp, StartMade, StartRefused,
};
use words_v2::domain::Setup;
use worker_v2::domain::{
    RecordSessionEnded, RecordSessionGivenUp, RecordStartRefused, RecordStoreDamaged,
    RecordWorkerSetUp, WorkerRoot,
};

use crate::domain::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultToWorker;

type Said = Result<Outputs<ToWorkerSends>, Bug>;

/// How long a question for the host stays open, in seconds. [inferred] The setting `ask.wait` has five minutes; the policy reads no setting.
const ASK_WAIT: u64 = 300;

/// The worker of a session (`<worker>.<n>`) or of a run (`<worker>.<n>.<m>`), or none: a one-off request's names have no worker.
pub fn worker_of_session(session: &str) -> Option<&str> {
    let (worker, number) = session.rsplit_once('.')?;
    (!worker.contains('.') && number.parse::<u32>().is_ok()).then_some(worker)
}

pub fn worker_of_run(run: &str) -> Option<&str> {
    worker_of_session(run.rsplit_once('.')?.0)
}

/// The number of a session, from its name.
pub fn number_of(session: &str) -> u32 {
    session
        .rsplit('.')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn root(worker: &str) -> WorkerRoot {
    WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(worker)))
}

fn setup_of(e: &StartMade) -> Setup {
    Setup {
        program: e.launch.program.clone(),
        model: e.launch.model.clone(),
        effort: e.launch.effort.clone(),
    }
}

impl ToWorker for DefaultToWorker {
    fn start_made(&self, e: &StartMade, _: &PolicyContext) -> Said {
        // Once more, with only the later end: nothing to tell the worker (SESSION-START-001).
        if e.again {
            return Ok(Outputs::new());
        }
        let Some(worker) = worker_of_run(&e.launch.run) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            root(worker),
            RecordWorkerSetUp {
                run: e.launch.run.clone(),
                setup: setup_of(e),
                image: e.launch.place.image.clone(),
            },
        ))
    }

    /// A run that goes on after a typed clear: the worker hears of its name, with the run alone. It keeps it until the end of the session
    /// before is known, and only then passes on what is owed.
    fn run_taken_over(&self, e: &RunTakenOver, _: &PolicyContext) -> Said {
        let Some(worker) = worker_of_run(&e.run) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            root(worker),
            RecordWorkerSetUp {
                run: e.run.clone(),
                setup: Setup::default(),
                image: String::new(),
            },
        ))
    }

    fn model_chosen(&self, e: &ModelChosen, _: &PolicyContext) -> Said {
        let Some(worker) = worker_of_run(&e.run) else {
            return Ok(Outputs::new());
        };
        // With the model alone: the rest is empty and stays.
        Ok(Outputs::new().send_to(
            root(worker),
            RecordWorkerSetUp {
                run: e.run.clone(),
                setup: Setup {
                    program: String::new(),
                    model: e.model.clone(),
                    effort: e.effort.clone(),
                },
                image: String::new(),
            },
        ))
    }

    fn run_ended(&self, e: &RunEnded, _: &PolicyContext) -> Said {
        let Some(worker) = worker_of_run(&e.run).filter(|_| e.store_damaged) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            root(worker),
            RecordStoreDamaged {
                run: e.run.clone(),
                unreadable: e.unreadable.clone(),
                problem: e.problem.clone(),
            },
        ))
    }

    fn start_refused(&self, e: &StartRefused, ctx: &PolicyContext) -> Said {
        let Some(worker) = worker_of_run(&e.run) else {
            return Ok(Outputs::new());
        };
        let until = ctx
            .recorded_at()
            .checked_add(std::time::Duration::from_secs(ASK_WAIT))
            .unwrap_or(Timestamp::MAX);
        Ok(Outputs::new().send_to(
            root(worker),
            RecordStartRefused {
                run: e.run.clone(),
                why: e.why,
                detail: e.detail.clone(),
                yes_would_allow: e.yes_would_allow,
                until,
            },
        ))
    }

    fn session_given_up(&self, e: &SessionGivenUp, _: &PolicyContext) -> Said {
        let Some(worker) = worker_of_run(&e.run) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            root(worker),
            RecordSessionGivenUp {
                run: e.run.clone(),
                since: e.since,
                tries: e.tries,
                cause: format!("{:?}", e.cause),
                unsettled: e.why == session::domain::GiveUpWhy::OldAgentRuns,
                r#where: e.r#where.clone(),
            },
        ))
    }

    fn session_ended(&self, e: &SessionEnded, _: &PolicyContext) -> Said {
        let Some(worker) = worker_of_session(&e.session) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(
            root(worker),
            RecordSessionEnded {
                session: number_of(&e.session),
                run_goes_on: e.run_goes_on.clone(),
            },
        ))
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}

#[cfg(test)]
#[path = "default_to_worker.test.rs"]
mod tests;
