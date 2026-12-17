use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, Payload, ProjectorHandler};
use runs::{
    run_root, EndCause, RunEnded, RunEnqueued, RunEvent, RunMode, RunnerAttachedRecorded,
    RunnerStartedRecorded, TurnStartedRecorded, RUN_DOMAIN,
};
use sessions::{IncarnationOwed, SessionEvent, SESSION_DOMAIN};

use crate::{catch_up, Owed, Pending, PendingLaunch, PendingLaunches, StartedRun};

/// The session stream root `n`, and its text as a run names its session.
fn session_root(n: u8) -> (Uuid, String) {
    let id = uuid::Uuid::from_bytes([n; 16]);
    (Uuid::from_bytes([n; 16]), id.hyphenated().to_string())
}

fn page(sequence: u64, any: Any) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(any)),
        meta: None,
    }
}

fn book(domain: &str, root: Uuid, pages: Vec<EventPage>) -> EventBook {
    let next = pages
        .last()
        .map_or(0, |p| p.sequence.map_or(0, |at| at.sequence) + 1);
    EventBook {
        cover: Some(Cover {
            aggregate: domain.to_string(),
            root: Some(root),
            edition: None,
        }),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
    }
}

/// A purge's tombstone at `at` on the stream `root`, then `pages`.
fn closed(domain: &str, root: Uuid, at: u64, pages: Vec<EventPage>) -> EventBook {
    let mut all = vec![angzarr_embedded::angzarr_ports::tombstone::page(at)];
    all.extend(pages);
    book(domain, root, all)
}

fn owed(n: u8, incarnation: u32) -> EventBook {
    let (root, _) = session_root(n);
    let event = SessionEvent::IncarnationOwed(IncarnationOwed {
        incarnation,
        reason: "new".to_string(),
        runtime: String::new(),
    });
    book(SESSION_DOMAIN, root, vec![page(0, event.to_any())])
}

fn enqueued(n: u8, incarnation: u32, mode: RunMode) -> EventBook {
    let (_, session) = session_root(n);
    let root = run_root(&session, incarnation);
    let event = RunEvent::RunEnqueued(RunEnqueued {
        face: None,
        session,
        incarnation,
        mode,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    });
    book(RUN_DOMAIN, root, vec![page(0, event.to_any())])
}

/// A later event of the run of session `n`'s `incarnation`, at `sequence`.
fn later(n: u8, incarnation: u32, sequence: u64, event: RunEvent) -> EventBook {
    let (_, session) = session_root(n);
    book(
        RUN_DOMAIN,
        run_root(&session, incarnation),
        vec![page(sequence, event.to_any())],
    )
}

fn attached() -> RunEvent {
    RunEvent::RunnerAttachedRecorded(RunnerAttachedRecorded {
        runner_id: "r".to_string(),
        protocol: "v1".to_string(),
    })
}

fn ended_by(cause: EndCause) -> RunEvent {
    RunEvent::RunEnded(RunEnded {
        cause,
        exit_code: None,
        detail: String::new(),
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
    })
}

fn pending(model: &Pending) -> Vec<(u8, u32, RunMode)> {
    model
        .launches()
        .into_iter()
        .map(|l| (l.session.as_bytes()[1] - b'0', l.incarnation, l.mode))
        .collect()
}

fn fold(books: &[EventBook]) -> Pending {
    let mut model = Pending::new();
    for b in books {
        model.project(b).unwrap();
    }
    model
}

/// A run that has been enqueued and not started is listed as a pending launch with its session, incarnation and mode, and no place or spec until the session's mint is seen.
#[test]
fn an_enqueued_run_is_owed_a_runner() {
    let model = fold(&[enqueued(1, 1, RunMode::OneShot)]);
    let launches = model.launches();
    assert_eq!(launches.len(), 1);
    let (_, session) = session_root(1);
    assert_eq!(
        launches[0],
        PendingLaunch {
            run: run_root(&session, 1),
            session,
            incarnation: 1,
            mode: RunMode::OneShot,
            project_dir: String::new(),
            project_id: String::new(),
            harp: String::new(),
            spec: None,
            grant: None,
            engine: String::new(),
            workspace: None,
            agent: String::new(),
            resume: None,
        }
    );
}

/// A run owed a runner carries its session's project directory and harp once the session's mint is folded, so an adopting daemon can let its checkout go in that project.
#[test]
fn a_run_owed_a_runner_is_listed_with_its_sessions_place() {
    let model = fold(&[
        minted(1, "amber-swift-owl"),
        enqueued(1, 1, RunMode::Interactive),
    ]);
    let launches = model.launches();
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0].project_dir, "/work/p1");
    assert_eq!(launches[0].harp, "amber-swift-owl");
}

/// An incarnation a session is owed is listed until its run is enqueued; it is not yet a launch because no run exists.
#[test]
fn an_incarnation_owed_is_listed_until_its_run_is_enqueued() {
    let mut model = fold(&[owed(1, 1)]);
    let (_, session) = session_root(1);
    assert_eq!(
        model.owed(),
        vec![Owed {
            session: session.clone(),
            incarnation: 1
        }]
    );
    assert!(model.launches().is_empty(), "no run yet: nothing to launch");
    model.project(&enqueued(1, 1, RunMode::OneShot)).unwrap();
    assert!(model.owed().is_empty());
    assert_eq!(model.launches().len(), 1);
}

/// The run and session streams arrive in no order across each other, so an owed incarnation that arrives after its run was enqueued is not owed again.
#[test]
fn an_incarnation_owed_after_its_run_was_enqueued_is_not_owed_again() {
    // The streams of two domains arrive in no order across each other.
    let model = fold(&[enqueued(1, 1, RunMode::OneShot), owed(1, 1)]);
    assert!(model.owed().is_empty());
    assert_eq!(model.launches().len(), 1);
}

fn started() -> RunEvent {
    RunEvent::RunnerStartedRecorded(RunnerStartedRecorded {
        runtime: "claude-code".to_string(),
        workspace: "/w".to_string(),
        pid: 7,
    })
}

/// A run whose runner start was recorded is no longer owed a runner, and only the other, unstarted run stays pending.
#[test]
fn a_run_whose_runner_was_started_is_no_longer_owed() {
    let model = fold(&[
        enqueued(1, 1, RunMode::OneShot),
        enqueued(2, 1, RunMode::Structured),
        later(1, 1, 1, started()),
    ]);
    assert_eq!(pending(&model), vec![(2, 1, RunMode::Structured)]);
}

/// A runner recorded as started that has said nothing since is not launched again; waiting for a first sign of life would double-launch a silent turn.
#[test]
fn a_started_runner_that_says_nothing_is_not_owed_again() {
    let silent = fold(&[enqueued(1, 1, RunMode::OneShot), later(1, 1, 1, started())]);
    assert!(silent.launches().is_empty());
}

/// An attach or a turn start with no recorded runner start does not clear the launch: by this model's reckoning the run was never launched, so it is still owed.
#[test]
fn a_sign_of_life_without_a_start_does_not_clear_the_launch() {
    let model = fold(&[
        enqueued(1, 1, RunMode::OneShot),
        enqueued(2, 1, RunMode::Structured),
        later(1, 1, 1, attached()),
        later(
            2,
            1,
            1,
            RunEvent::TurnStartedRecorded(TurnStartedRecorded {
                turn: 1,
                message_ids: Vec::new(),
            }),
        ),
    ]);
    assert_eq!(
        pending(&model),
        vec![(1, 1, RunMode::OneShot), (2, 1, RunMode::Structured)]
    );
}

/// A run that ended before its runner started owes no launch.
#[test]
fn a_run_that_ended_before_it_started_is_no_longer_owed() {
    let model = fold(&[
        enqueued(1, 1, RunMode::OneShot),
        later(1, 1, 1, ended_by(EndCause::LaunchFailed)),
    ]);
    assert!(model.launches().is_empty());
}

/// Pending launches are listed in a stable order, by session and then incarnation.
#[test]
fn launches_are_ordered_by_session_then_incarnation() {
    let model = fold(&[
        enqueued(2, 1, RunMode::OneShot),
        enqueued(1, 2, RunMode::OneShot),
        enqueued(1, 1, RunMode::OneShot),
    ]);
    assert_eq!(
        pending(&model),
        vec![
            (1, 1, RunMode::OneShot),
            (1, 2, RunMode::OneShot),
            (2, 1, RunMode::OneShot)
        ]
    );
}

/// A run stream purged and enqueued again is folded afresh after its tombstone and owes a launch once more, and the same session's owed event replayed does not double.
#[test]
fn a_stream_closed_by_a_tombstone_is_folded_afresh_after_it() {
    let mut model = fold(&[enqueued(1, 1, RunMode::OneShot), later(1, 1, 1, started())]);
    assert!(model.launches().is_empty());
    // The run's stream purged and enqueued again: its events are deleted,
    // a tombstone stands at 2, and the new enqueue follows it.
    let (_, session) = session_root(1);
    let event = RunEvent::RunEnqueued(RunEnqueued {
        face: None,
        session: session.clone(),
        incarnation: 1,
        mode: RunMode::OneShot,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    });
    model
        .project(&closed(
            RUN_DOMAIN,
            run_root(&session, 1),
            2,
            vec![page(3, event.to_any())],
        ))
        .unwrap();
    assert_eq!(model.launches().len(), 1);
    // And the same session's owed, replayed, does not double.
    model.project(&owed(4, 1)).unwrap();
    model.project(&owed(4, 1)).unwrap();
    assert_eq!(model.owed().len(), 1);
}

/// A tombstone on a run stream drops its pending launch and a tombstone on a session stream drops what it owed.
#[test]
fn a_purged_stream_leaves_the_model() {
    let mut model = fold(&[enqueued(1, 1, RunMode::OneShot), owed(2, 1)]);
    let (_, session) = session_root(1);
    let gone = closed(RUN_DOMAIN, run_root(&session, 1), 1, vec![]);
    model.project(&gone).unwrap();
    assert!(model.launches().is_empty());
    let (root, _) = session_root(2);
    model
        .project(&closed(SESSION_DOMAIN, root, 1, vec![]))
        .unwrap();
    assert!(model.owed().is_empty());
}

/// A meta page with no event body is skipped and a book from an unknown domain is ignored.
#[test]
fn another_domains_event_is_not_this_models() {
    // A meta page (no event body) is skipped, an unknown domain ignored.
    let (root, _) = session_root(1);
    let meta = EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
        body: None,
        meta: None,
    };
    let mut model = Pending::new();
    model
        .project(&book(RUN_DOMAIN, root.clone(), vec![meta]))
        .unwrap();
    model
        .project(&book("elsewhere", root, vec![page(0, Any::default())]))
        .unwrap();
    assert!(model.launches().is_empty() && model.owed().is_empty());
}

/// The model is a projector named `pending-launches` that folds books handed to it, from both the run and session domains.
#[test]
fn the_model_is_a_projector_that_reads_both_domains() {
    let model = PendingLaunches::default();
    assert_eq!(model.name(), "pending-launches");
    let request = ProjectRequest {
        resequenced: false,
        events: Some(enqueued(1, 1, RunMode::OneShot)),
    };
    ready(model.dispatch(&request)).unwrap();
    assert_eq!(model.pending().launches().len(), 1);
    let _ = catch_up();
}

/// An event the model cannot read fails the projector with a coded error that names the offending type url.
#[test]
fn an_unreadable_event_fails_the_projector_with_a_code_and_the_type_url() {
    let model = PendingLaunches::default();
    let (root, _) = session_root(1);
    let stranger = page(
        0,
        Any {
            type_url: "/toy.v1.Stranger".to_string(),
            value: vec![].into(),
        },
    );
    let error = ready(model.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(RUN_DOMAIN, root, vec![stranger])),
    }))
    .unwrap_err();
    assert!(!error.code.is_empty());
    assert!(
        error.extras.values().any(|v| v.contains("toy.v1.Stranger")),
        "{:?}",
        error.extras
    );
}

/// Only a book from sequence 0 starts a stream afresh; a later page leaves what the model already holds of the run and the session.
#[test]
fn a_book_after_the_first_page_does_not_start_its_stream_afresh() {
    let failed = RunEvent::TurnFailedRecorded(runs::TurnFailedRecorded {
        turn: 1,
        class: runs::TurnFailureClass::RateLimited,
        detail: String::new(),
        message_ids: Vec::new(),
        harp: String::new(),
        owner: None,
        session: String::new(),
        engine: String::new(),
        incarnation: 0,
    });
    let model = fold(&[enqueued(1, 1, RunMode::OneShot), later(1, 1, 1, failed)]);
    assert_eq!(
        pending(&model),
        vec![(1, 1, RunMode::OneShot)],
        "the run is still owed its runner"
    );
    let (root, _) = session_root(3);
    let second = {
        let event = SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "again".to_string(),
            runtime: String::new(),
        });
        book(SESSION_DOMAIN, root, vec![page(1, event.to_any())])
    };
    let model = fold(&[owed(3, 1), second]);
    assert_eq!(model.owed().len(), 2);
}

/// A tombstone replaces what the model held of a session stream, so only what follows it is owed.
#[test]
fn a_book_after_a_tombstone_replaces_what_the_session_owed() {
    let mut model = fold(&[owed(3, 1)]);
    let (root, _) = session_root(3);
    let event = SessionEvent::IncarnationOwed(IncarnationOwed {
        incarnation: 2,
        reason: "new".to_string(),
        runtime: String::new(),
    });
    model
        .project(&closed(
            SESSION_DOMAIN,
            root,
            1,
            vec![page(2, event.to_any())],
        ))
        .unwrap();
    let incarnations: Vec<u32> = model.owed().iter().map(|o| o.incarnation).collect();
    assert_eq!(incarnations, vec![2]);
}

/// Session `n` minted as `harp` in `/work/p{n}`, as its stream's book.
fn minted(n: u8, harp: &str) -> EventBook {
    let (root, _) = session_root(n);
    let pages = vec![page(
        0,
        SessionEvent::SessionMinted(sessions::SessionMinted {
            harp: harp.to_string(),
            project_id: "p".to_string(),
            project_dir: format!("/work/p{n}"),
            output_dir: String::new(),
            engine: "fake".to_string(),
            origin: sessions::Origin::Session,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: "none".to_string(),
            title: None,
            runtime: String::new(),
        })
        .to_any(),
    )];
    book(SESSION_DOMAIN, root, pages)
}

/// A run started and not ended is listed with its session's project and harp (its lock's place), which a host holding the lock for the run's life lets go only when the run ends.
#[test]
fn a_started_run_is_listed_with_its_sessions_lock_until_it_ends() {
    let (_, session) = session_root(1);
    let run = run_root(&session, 1);
    let mut model = fold(&[
        minted(1, "amber-swift-owl"),
        enqueued(1, 1, RunMode::Interactive),
        later(1, 1, 1, started()),
    ]);
    assert_eq!(
        model.started(),
        [StartedRun {
            run,
            session,
            incarnation: 1,
            project_dir: "/work/p1".to_string(),
            harp: "amber-swift-owl".to_string(),
        }]
    );
    assert!(
        model.launches().is_empty(),
        "started: no longer owed a runner"
    );
    model
        .project(&later(1, 1, 2, ended_by(EndCause::RunnerExit)))
        .unwrap();
    assert!(model.started().is_empty(), "ended: no longer started");
}

/// A run still owed a runner is not listed as started.
#[test]
fn a_run_owed_a_runner_is_not_started() {
    let model = fold(&[
        minted(1, "amber-swift-owl"),
        enqueued(1, 1, RunMode::OneShot),
    ]);
    assert!(model.started().is_empty());
    assert_eq!(model.launches().len(), 1);
}

#[path = "bus.test.rs"]
mod bus;

// P3 (owner ruling 2026-11-25): the launcher acts only once the run's session
// has its mint AND its loadout recorded, and angzarr orders events within a
// stream only (decision 14.35), so the condition is on FOLDED STATE and every
// interleaving of the run's stream and the session's is forced here, never
// waited for.

/// The loadout the run of session `n`'s `incarnation` records, as the daemon
/// does once it enqueued the run.
fn loadout(n: u8, incarnation: u32, sequence: u64) -> EventBook {
    let (_, session) = session_root(n);
    let root = run_root(&session, incarnation);
    let event = RunEvent::LoadoutRecorded(runs::LoadoutRecorded {
        epoch: 0,
        loadout: runs::Loadout {
            agent: "reviewer".to_string(),
            ..Default::default()
        },
        session,
    });
    book(RUN_DOMAIN, root, vec![page(sequence, event.to_any())])
}

fn mint_page_after(n: u8) -> EventBook {
    // The mint is the session stream's first page; a loadout follows it.
    minted(n, "kid")
}

fn launchable(model: &Pending) -> Vec<(u8, u32)> {
    model
        .launchable()
        .into_iter()
        .map(|l| (l.session.as_bytes()[1] - b'0', l.incarnation))
        .collect()
}

/// A run enqueued before its session's mint and loadout is owed a runner but not launchable yet.
#[test]
fn a_run_enqueued_before_its_sessions_mint_and_loadout_waits() {
    let model = fold(&[enqueued(1, 1, RunMode::Structured)]);
    assert_eq!(pending(&model).len(), 1, "it is still owed a runner");
    assert_eq!(launchable(&model), Vec::<(u8, u32)>::new());
}

/// A minted session with no loadout recorded does not make its run launchable.
#[test]
fn a_run_whose_session_is_minted_but_has_no_loadout_waits() {
    let model = fold(&[enqueued(1, 1, RunMode::Structured), mint_page_after(1)]);
    assert_eq!(launchable(&model), Vec::<(u8, u32)>::new());
}

/// Angzarr orders events within a stream only, so the run is launchable once the enqueue, mint and loadout are all folded, whichever order the two streams' books arrive in.
#[test]
fn a_run_is_launchable_once_mint_and_loadout_are_folded_in_any_cross_stream_order() {
    let run = || enqueued(1, 1, RunMode::Structured);
    let session_first = || mint_page_after(1);
    let orders: Vec<Vec<EventBook>> = vec![
        vec![run(), session_first(), loadout(1, 1, 1)],
        vec![session_first(), run(), loadout(1, 1, 1)],
        vec![session_first(), loadout(1, 1, 1), run()],
    ];
    for books in orders {
        let model = fold(&books);
        assert_eq!(launchable(&model), vec![(1, 1)]);
    }
}

/// A loadout belongs to an incarnation: the first incarnation's loadout does not launch the second's run.
#[test]
fn a_loadout_of_another_incarnation_does_not_launch_the_run() {
    let model = fold(&[
        mint_page_after(1),
        loadout(1, 1, 1),
        enqueued(1, 2, RunMode::Structured),
    ]);
    assert_eq!(launchable(&model), Vec::<(u8, u32)>::new());
    let model = fold(&[
        mint_page_after(1),
        loadout(1, 1, 1),
        loadout(1, 2, 2),
        enqueued(1, 2, RunMode::Structured),
    ]);
    assert_eq!(launchable(&model), vec![(1, 2)]);
}

/// The launcher acts on the record alone, so a launchable run carries the launch spec its enqueue recorded.
#[test]
fn a_launchable_run_carries_the_spec_its_enqueue_recorded() {
    let (_, session) = session_root(1);
    let spec = runs::LaunchSpec {
        model: "claude-sonnet-5".to_string(),
        session_home: "session".to_string(),
        context: "FRAGMENT-BODY-testing".to_string(),
        ..Default::default()
    };
    let event = RunEvent::RunEnqueued(RunEnqueued {
        face: None,
        session: session.clone(),
        incarnation: 1,
        mode: RunMode::Structured,
        grant: None,
        spec: Some(spec.clone()),
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    });
    let enqueue = book(
        RUN_DOMAIN,
        run_root(&session, 1),
        vec![page(0, event.to_any())],
    );
    let model = fold(&[mint_page_after(1), loadout(1, 1, 1), enqueue]);
    let launches = model.launchable();
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0].spec, Some(spec));
}

/// A purged session loses its mint and loadout, so its run is no longer launchable.
#[test]
fn a_session_stream_closed_by_a_purge_forgets_its_mint_and_loadout() {
    let mut model = fold(&[
        mint_page_after(1),
        loadout(1, 1, 1),
        enqueued(1, 1, RunMode::Structured),
    ]);
    assert_eq!(launchable(&model), vec![(1, 1)]);
    let (root, _) = session_root(1);
    model
        .project(&closed(SESSION_DOMAIN, root, 2, vec![]))
        .unwrap();
    assert_eq!(launchable(&model), Vec::<(u8, u32)>::new());
}

/// A launchable run carries the mint's engine, the loadout's agent, the enqueue's grant and, for a later incarnation, the engine session id to resume; the first incarnation resumes nothing.
#[test]
fn a_launchable_run_carries_what_the_sessions_events_say_of_the_launch() {
    let (root, session) = session_root(1);
    let bound = SessionEvent::EngineSessionBound(sessions::EngineSessionBound {
        native_id: "native-1".to_string(),
        transcript_path: String::new(),
        engine_version: String::new(),
        displaced: None,
    });
    let grant = runs::Grant {
        mcp_servers: vec!["ctxloom".to_string()],
        permissions: "{\"defaultMode\":\"plan\"}".to_string(),
        footprint: None,
        ..Default::default()
    };
    let run = |incarnation| {
        let event = RunEvent::RunEnqueued(RunEnqueued {
            face: None,
            session: session.clone(),
            incarnation,
            mode: RunMode::Structured,
            grant: Some(grant.clone()),
            spec: None,
            harp: String::new(),
            owner: None,
            engine: String::new(),
            location: None,
        });
        book(
            RUN_DOMAIN,
            run_root(&session, incarnation),
            vec![page(0, event.to_any())],
        )
    };
    let first = fold(&[mint_page_after(1), loadout(1, 1, 1), run(1)]);
    let launch = &first.launchable()[0];
    assert_eq!(launch.engine, "fake");
    assert_eq!(launch.agent, "reviewer");
    assert_eq!(launch.grant, Some(grant.clone()));
    assert_eq!(launch.resume, None, "the first incarnation resumes nothing");
    let later = fold(&[
        mint_page_after(1),
        book(SESSION_DOMAIN, root, vec![page(1, bound.to_any())]),
        loadout(1, 2, 2),
        run(2),
    ]);
    assert_eq!(later.launchable()[0].resume.as_deref(), Some("native-1"));
}

// ------------------------------------------------ the pending launches kept in their projection

mod kept {
    use std::sync::Arc;

    use projection_ports::MemoryProjection;

    use super::*;
    use crate::OpenLease;

    fn projection() -> Arc<MemoryProjection> {
        Arc::new(MemoryProjection::new(
            <Pending as held_projection::Model>::SHAPE.expect("the launches keep a projection"),
        ))
    }

    /// The launches started over `store`: what a daemon start does.
    fn opened(store: &Arc<MemoryProjection>) -> PendingLaunches {
        PendingLaunches::stored(None, store.clone()).unwrap()
    }

    fn hand(launches: &PendingLaunches, books: &[EventBook]) {
        for one in books {
            ready(launches.dispatch(&ProjectRequest {
                resequenced: false,
                events: Some(one.clone()),
            }))
            .unwrap();
        }
    }

    fn taken() -> RunEvent {
        RunEvent::LeaseTaken(runs::LeaseTaken {
            holder: "frontend:4242".to_string(),
            ttl_seconds: 30,
        })
    }

    /// Session 2 owes an incarnation no run took yet; session 1 is minted, has its loadout, an
    /// enqueued run and a lease on it; session 4's run was started.
    fn story() -> Vec<EventBook> {
        vec![
            owed(2, 1),
            minted(1, "brisk"),
            enqueued(1, 1, RunMode::OneShot),
            loadout(1, 1, 1),
            later(1, 1, 2, taken()),
            enqueued(4, 1, RunMode::Interactive),
            later(4, 1, 1, started()),
        ]
    }

    /// What came after: needs the run's key, its lease, its stage and the owed incarnation
    /// restored.
    fn afterwards() -> Vec<EventBook> {
        vec![
            later(1, 1, 3, started()),
            enqueued(2, 1, RunMode::OneShot),
            later(4, 1, 2, ended_by(EndCause::RunnerExit)),
        ]
    }

    type Answers = (
        Vec<PendingLaunch>,
        Vec<PendingLaunch>,
        Vec<StartedRun>,
        Vec<Owed>,
        Vec<OpenLease>,
    );

    fn answers(launches: &PendingLaunches) -> Answers {
        let model = launches.pending();
        (
            model.launches(),
            model.launchable(),
            model.started(),
            model.owed(),
            model.leases(),
        )
    }

    /// A restart restores the model from its rows, and its catch-up resumes from the marks.
    #[test]
    fn test_a_restart_restores_the_launches_without_a_refold_from_0() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        let (launches, launchable, started, owed, leases) = answers(&restarted);
        assert_eq!(launches.len(), 1, "session 1's run is owed a runner");
        assert_eq!(launchable.len(), 1, "its mint and loadout were restored");
        assert_eq!(launches[0].agent, "reviewer");
        assert_eq!(started.len(), 1);
        assert_eq!(owed.len(), 1);
        assert_eq!(leases.len(), 1);
        let marks = ready(
            restarted
                .positions()
                .expect("a stored model has positions")
                .marks("pending-launches"),
        )
        .unwrap();
        assert_eq!(marks.len(), 4, "one mark per stream folded");
    }

    /// A restored model answers as a fold from 0 does, and folds on as one does.
    #[test]
    fn test_a_restored_model_equals_a_refold_from_0_and_folds_on_as_it_does() {
        let store = projection();
        hand(&opened(&store), &story());
        let restored = opened(&store);
        let refolded = PendingLaunches::default();
        hand(&refolded, &story());
        assert_eq!(answers(&restored), answers(&refolded));

        hand(&restored, &afterwards());
        hand(&refolded, &afterwards());
        assert_eq!(answers(&restored), answers(&refolded));
        let (launches, _, started, owed, _) = answers(&restored);
        assert!(launches.iter().all(|l| l.session != session_root(1).1));
        assert_eq!(
            started.len(),
            1,
            "session 1's run started; session 4's ended"
        );
        assert!(owed.is_empty(), "session 2's run was enqueued");
        // And the rows say the same after that.
        assert_eq!(answers(&opened(&store)), answers(&refolded));
    }

    /// The spec and the grant an enqueue recorded come back from the rows as they went in.
    #[test]
    fn test_the_spec_and_the_grant_of_a_waiting_run_survive_a_restart() {
        let (_, session) = session_root(1);
        let spec = runs::LaunchSpec {
            model: "claude-sonnet-5".to_string(),
            session_home: "session".to_string(),
            context: "FRAGMENT-BODY-testing".to_string(),
            ..Default::default()
        };
        let event = RunEvent::RunEnqueued(RunEnqueued {
            face: None,
            session: session.clone(),
            incarnation: 1,
            mode: RunMode::Structured,
            grant: None,
            spec: Some(spec.clone()),
            harp: String::new(),
            owner: None,
            engine: String::new(),
            location: None,
        });
        let enqueue = book(
            RUN_DOMAIN,
            run_root(&session, 1),
            vec![page(0, event.to_any())],
        );
        let store = projection();
        hand(
            &opened(&store),
            &[minted(1, "kid"), enqueue, loadout(1, 1, 1)],
        );
        let restored = opened(&store);
        let launches = restored.pending().launchable();
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].spec, Some(spec));
        assert_eq!(launches[0].mode, RunMode::Structured);
    }

    /// The same books handed again fold nothing twice, live and after a restart.
    #[test]
    fn test_books_handed_again_fold_nothing_twice() {
        let store = projection();
        let live = opened(&store);
        hand(&live, &story());
        let once = answers(&live);
        hand(&live, &story());
        assert_eq!(answers(&live), once, "handed again live");
        drop(live);
        let restarted = opened(&store);
        hand(&restarted, &story());
        assert_eq!(answers(&restarted), once, "handed again after a restart");
    }

    /// A purge's tombstone takes the run and the session's place out of the rows.
    #[test]
    fn test_a_purge_is_forgotten_by_the_rows() {
        let store = projection();
        let live = opened(&store);
        hand(&live, &story());
        let (root1, _) = session_root(1);
        let (_, session) = session_root(1);
        hand(
            &live,
            &[
                closed(RUN_DOMAIN, run_root(&session, 1), 3, vec![]),
                closed(SESSION_DOMAIN, root1, 1, vec![]),
                closed(SESSION_DOMAIN, session_root(2).0, 1, vec![]),
            ],
        );
        let (launches, launchable, _, owed, leases) = answers(&live);
        assert!(launches.is_empty() && launchable.is_empty());
        assert!(owed.is_empty() && leases.is_empty());
        assert_eq!(answers(&opened(&store)), answers(&live));
    }
}
