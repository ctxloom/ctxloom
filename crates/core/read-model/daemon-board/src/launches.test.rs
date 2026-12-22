use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, Payload};
use runs::{
    run_root, EndCause, RunEnded, RunEnqueued, RunEvent, RunMode, RunnerStartedRecorded,
    TurnStartedRecorded, RUN_DOMAIN,
};
use sessions::{SessionEvent, SESSION_DOMAIN};

use crate::{Board, PendingLaunch, StartedRun};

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
        exit_signal: None,

        unfinished_messages: Vec::new(),
    })
}

fn pending(model: &Board) -> Vec<(u8, u32, RunMode)> {
    model
        .launches()
        .into_iter()
        .map(|l| (l.session.as_bytes()[1] - b'0', l.incarnation, l.mode))
        .collect()
}

fn fold(books: &[EventBook]) -> Board {
    let mut model = Board::new();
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

/// A turn start with no recorded runner start does not clear the launch: by this model's reckoning the run was never launched, so it is still owed.
#[test]
fn a_sign_of_life_without_a_start_does_not_clear_the_launch() {
    let model = fold(&[
        enqueued(1, 1, RunMode::OneShot),
        enqueued(2, 1, RunMode::Structured),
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
}

/// A tombstone on a run stream drops its pending launch and
#[test]
fn a_purged_stream_leaves_the_model() {
    let mut model = fold(&[enqueued(1, 1, RunMode::OneShot)]);
    let (_, session) = session_root(1);
    let gone = closed(RUN_DOMAIN, run_root(&session, 1), 1, vec![]);
    model.project(&gone).unwrap();
    assert!(model.launches().is_empty());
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

fn launchable(model: &Board) -> Vec<(u8, u32)> {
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

// ------------------------------------------------------------------- the leases

fn taken(holder: &str, ttl: u32, n: u8) -> RunEvent {
    RunEvent::LeaseTaken(runs::LeaseTaken {
        holder: holder.to_string(),
        ttl_seconds: ttl,
        session: String::new(),
        incarnation: n as u32,
    })
}

fn lease(n: u8, holder: &str, started: bool) -> crate::OpenLease {
    crate::OpenLease {
        session: session_root(n).1,
        incarnation: 1,
        holder: holder.to_string(),
        ttl_seconds: 30,
        started,
    }
}

/// A run that was enqueued but never leased holds no open lease.
#[test]
fn a_run_enqueued_and_never_leased_holds_nothing() {
    assert!(fold(&[enqueued(1, 1, RunMode::Interactive)])
        .leases()
        .is_empty());
}

/// A taken lease is listed with its session, incarnation, holder and ttl, marked started once its
/// runner is.
#[test]
fn a_taken_lease_is_listed_with_its_holder_and_time_and_says_when_it_started() {
    let mut books = vec![
        enqueued(1, 1, RunMode::Interactive),
        later(1, 1, 1, taken("frontend:4242", 30, 1)),
    ];
    assert_eq!(
        fold(&books).leases(),
        vec![lease(1, "frontend:4242", false)]
    );
    books.push(later(1, 1, 2, started()));
    assert_eq!(fold(&books).leases(), vec![lease(1, "frontend:4242", true)]);
}

/// The run ending closes its lease, and a tombstone on its stream drops it.
#[test]
fn a_runs_end_or_purge_closes_its_lease() {
    let mut books = vec![
        enqueued(1, 1, RunMode::Interactive),
        later(1, 1, 1, taken("frontend:4242", 30, 1)),
    ];
    let mut model = fold(&books);
    let (_, session) = session_root(1);
    model
        .project(&closed(RUN_DOMAIN, run_root(&session, 1), 2, vec![]))
        .unwrap();
    assert!(model.leases().is_empty(), "the purge forgot the run");
    books.push(later(1, 1, 2, ended_by(EndCause::RunnerLoss)));
    assert!(fold(&books).leases().is_empty(), "the end closed it");
}

// -------------------------------------- the equivalence the merge rests on (U4b)

/// A loadout of an older epoch that arrives after the newer one names no agent: the run aggregate's
/// epoch guard (which the board folds by) keeps the newer. The model this replaced took whichever
/// arrived last; the launch follows the run's own state now.
#[test]
fn a_late_stale_loadout_does_not_change_the_agent_a_run_launches_with() {
    let (_, session) = session_root(1);
    let recorded = |sequence: u64, epoch: u32, agent: &str| {
        let event = RunEvent::LoadoutRecorded(runs::LoadoutRecorded {
            epoch,
            loadout: runs::Loadout {
                agent: agent.to_string(),
                ..Default::default()
            },
            session: session.clone(),
        });
        book(
            RUN_DOMAIN,
            run_root(&session, 1),
            vec![page(sequence, event.to_any())],
        )
    };
    let model = fold(&[
        enqueued(1, 1, RunMode::OneShot),
        mint_page_after(1),
        recorded(1, 2, "newer"),
        recorded(2, 1, "stale"),
    ]);
    let launchable = model.launchable();
    assert_eq!(launchable.len(), 1);
    assert_eq!(launchable[0].agent, "newer");
}

/// The launch spec a run's enqueue recorded survives the board's restart from its rows, and so does
/// what makes the run launchable.
#[test]
fn a_waiting_runs_spec_and_launchability_survive_a_restart() {
    use std::sync::Arc;

    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::testing::block_on_ready as ready;
    use angzarr_embedded::ProjectorHandler;
    use projection_ports::MemoryProjection;

    let store = Arc::new(MemoryProjection::new(
        <Board as held_projection::Model>::SHAPE.expect("the board keeps a projection"),
    ));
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
    let live = crate::Boards::stored(None, store.clone()).unwrap();
    for b in [
        book(
            RUN_DOMAIN,
            run_root(&session, 1),
            vec![page(0, event.to_any())],
        ),
        mint_page_after(1),
        loadout(1, 1, 1),
    ] {
        ready(live.dispatch(&ProjectRequest {
            events: Some(b),
            resequenced: false,
        }))
        .unwrap();
    }
    // One lock at a time: copy what the live board says out before the restarted one is read.
    let before = live.board().launches();
    let restarted = crate::Boards::stored(None, store).unwrap();
    let launchable = restarted.board().launchable();
    assert_eq!(launchable.len(), 1, "launchable after a restart");
    assert_eq!(launchable[0].spec, Some(spec));
    assert_eq!(restarted.board().launches(), before);
}
