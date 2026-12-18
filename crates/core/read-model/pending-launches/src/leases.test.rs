//! The open leases, by the run events that open and close them.
//! Each test names what it replaces: the lock files a
//! start-up sweep, the adoption and `ctxloom daemon stop`'s frontend scan
//! probed (`RunLocks::probe`, `RunLocks::session`, `FrontendLocks::live`).

use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, Payload};
use runs::{
    run_root, EndCause, LeaseTaken, RunEnded, RunEnqueued, RunEvent, RunMode,
    RunnerStartedRecorded, RUN_DOMAIN,
};

use crate::leases::{Leases, OpenLease};

const SESSION: &str = "01010101-0101-0101-0101-010101010101";

fn root() -> Uuid {
    run_root(SESSION, 1)
}

fn page(sequence: u64, any: Any) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(any)),
        meta: None,
    }
}

/// The run stream's pages, in order, from sequence 0.
fn run(events: Vec<RunEvent>) -> EventBook {
    let pages: Vec<EventPage> = events
        .into_iter()
        .enumerate()
        .map(|(n, event)| page(n as u64, event.to_any()))
        .collect();
    EventBook {
        cover: Some(Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(root()),
            edition: None,
        }),
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(pages.len() as u64)),
        pages,
        snapshot: None,
    }
}

fn enqueued() -> RunEvent {
    RunEvent::RunEnqueued(RunEnqueued {
        face: None,
        session: SESSION.to_string(),
        incarnation: 1,
        mode: RunMode::Interactive,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    })
}

fn taken(holder: &str) -> RunEvent {
    RunEvent::LeaseTaken(LeaseTaken {
        holder: holder.to_string(),
        ttl_seconds: 30,
        session: String::new(),
        incarnation: 1,
    })
}

fn started() -> RunEvent {
    RunEvent::RunnerStartedRecorded(RunnerStartedRecorded {
        runtime: "fake".to_string(),
        workspace: "/w".to_string(),
        pid: 7,
    })
}

fn open(events: Vec<RunEvent>) -> Vec<OpenLease> {
    let mut model = Leases::new();
    model.project(&run(events)).unwrap();
    model.open()
}

fn lease(holder: &str, started: bool) -> OpenLease {
    OpenLease {
        session: SESSION.to_string(),
        incarnation: 1,
        holder: holder.to_string(),
        ttl_seconds: 30,
        started,
    }
}

/// A run that was enqueued but never leased holds no open lease.
#[test]
fn a_run_enqueued_and_never_leased_holds_nothing() {
    assert_eq!(open(vec![enqueued()]), vec![]);
}

/// A taken lease is listed with its session, incarnation, holder and ttl, not yet marked started.
#[test]
fn a_taken_lease_is_listed_with_its_holder_and_time() {
    assert_eq!(
        open(vec![enqueued(), taken("frontend:4242")]),
        vec![lease("frontend:4242", false)]
    );
}

/// A lease on a run whose runner started is listed as started.
#[test]
fn a_lease_of_a_started_run_says_so() {
    assert_eq!(
        open(vec![enqueued(), taken("frontend:4242"), started()]),
        vec![lease("frontend:4242", true)]
    );
}

/// The run ending closes its lease.
#[test]
fn a_runs_end_closes_it() {
    let ended = vec![
        enqueued(),
        taken("frontend:4242"),
        started(),
        RunEvent::RunEnded(RunEnded {
            cause: EndCause::RunnerLoss,
            exit_code: None,
            detail: "lease expired".to_string(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            exit_status: 0,
            session: String::new(),
            stop_cause: String::new(),
            native_bound: false,
            incarnation: 1,
            unfinished: Vec::new(),
            viewed_trees: Vec::new(),

            unfinished_messages: Vec::new(),
        }),
    ];
    assert_eq!(open(ended), vec![]);
}

/// A tombstone on the run's stream drops its open lease.
#[test]
fn a_purge_forgets_the_run_and_what_follows_starts_afresh() {
    let mut model = Leases::new();
    model
        .project(&run(vec![enqueued(), taken("frontend:4242")]))
        .unwrap();
    let mut closed = run(vec![]);
    closed.pages = vec![angzarr_embedded::angzarr_ports::tombstone::page(2)];
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(3));
    model.project(&closed).unwrap();
    assert_eq!(model.open(), vec![]);
}
