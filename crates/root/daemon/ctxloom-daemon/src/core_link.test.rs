//! The use cases over the real `App::serve_in`, in process. RED (S5): the
//! wiring is a stub. These are the in-process Facts / Feeds
//! checks of the task (scope 5) on the real exposure seam; the finer admission
//! rules are `runs-application`'s, over a kernel double.

use std::sync::Arc;

use angzarr_embedded::testing::{Fault, FaultyStore, MemoryStore};
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{CommandBookExt, Failure, KernelError, Malformed, StreamRef};
use embedded_edge::EmbeddedEdge;
use run_ports::{Arrival, Edge, Unserved};
use runs_application::{EnqueueRequest, Enqueuer, Facts, Identity, Recorded, RunnerFact};

use crate::{run_asks_support, run_id, InProcessCore, Projectors};

const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";

type Core = InProcessCore<FaultyStore<MemoryStore>>;
type TheEdge = EmbeddedEdge<std::sync::Arc<FaultyStore<MemoryStore>>>;

struct World {
    core: Core,
    store: FaultyStore<MemoryStore>,
    /// The run, as the use cases address it.
    identity: Identity,
}

impl World {
    /// One session, minted, with its first run enqueued, through the real App.
    async fn new() -> World {
        let store = FaultyStore::<MemoryStore>::default();
        let core = InProcessCore::start(store.clone()).await;
        World::minted_on(store, core).await
    }

    /// `new` on a core of the daemon's kind: the read models registered in
    /// its kernel, which `kept` hands back.
    async fn registered() -> (World, Projectors) {
        let store = FaultyStore::<MemoryStore>::default();
        let mut kept = Projectors::default();
        let core = InProcessCore::start_with(store.clone(), |store| {
            kept = Projectors::filled(store);
            kept.clone()
        })
        .await;
        (World::minted_on(store, core).await, kept)
    }

    async fn minted_on(store: FaultyStore<MemoryStore>, core: Core) -> World {
        let edge = core.edge();
        let mint = sessions::MintSession {
            harp: "amber-swift-owl".to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/w".to_string(),
            output_dir: "/o".to_string(),
            engine: "claude-code".to_string(),
            origin: sessions::Origin::Session,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        };
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(
                *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
            )),
            edition: None,
        };
        edge.handle(CommandBook::command_of(
            cover,
            &sessions::SessionCommand::from(mint),
        ))
        .await
        .unwrap();
        let enqueued = Enqueuer::new(Arc::clone(&edge))
            .enqueue(EnqueueRequest {
                session: SESSION.to_string(),
                owner: None,
                harp: String::new(),
                footprint: Default::default(),
                open_incarnation: None,
                incarnation: 1,
                mode: runs::RunMode::Interactive,
                evidence: runs_application::Evidence::passing("claude-code"),
                grant: None,
                spec: None,
                location: None,
            })
            .await
            .unwrap();
        let identity = Identity {
            run: enqueued.run,
            session: Uuid::from_bytes(*uuid::Uuid::parse_str(SESSION).unwrap().as_bytes()),
            incarnation: 1,
            harp: "amber-swift-owl".to_string(),
            depth: 0,
        };
        World {
            core,
            store,
            identity,
        }
    }

    fn edge(&self) -> Arc<TheEdge> {
        self.core.edge()
    }
}

use angzarr_embedded::v1::CommandBook;

fn exited() -> RunnerFact {
    RunnerFact::RunExited(runs::RecordRunExited {
        code: 0,
        signal: 0,
        diagnosis: Default::default(),
    })
}

/// The run domain's root is the id `ctxloom_compose::run_id` derives, so the run id and the stream
/// root cannot disagree (plan 6.2, one code path).
#[test]
fn the_run_domains_root_is_the_id_the_library_derives() {
    let derived = run_id(SESSION, 3).unwrap();
    assert_eq!(
        runs::run_root(SESSION, 3).value,
        derived.as_bytes().to_vec()
    );
}

/// A fact on the caller's own run is applied, and the same fact again is a duplicate, over the real
/// in-process App (S5 red test ported from Go).
#[tokio::test]
async fn a_fact_is_applied_and_again_duplicate_over_app_serve_in() {
    let world = World::new().await;
    let facts = Facts::new(world.edge());
    assert_eq!(
        facts.record(&world.identity, exited()).await,
        Ok(Recorded::Applied)
    );
    assert_eq!(
        facts.record(&world.identity, exited()).await,
        Ok(Recorded::Duplicate)
    );
}

/// A domain not exposed to the arrival is answered exactly as a domain that is not registered is,
/// so exposure leaks nothing (`Unserved::Hidden`).
#[tokio::test]
async fn an_unknown_domain_is_hidden_and_answered_like_a_missing_one() {
    let world = World::new().await;
    let edge = world.edge();
    let book = |domain: &str| {
        let cover = Cover {
            aggregate: domain.to_string(),
            root: Some(world.identity.run.clone()),
            edition: None,
        };
        CommandBook::command_of(
            cover,
            &sessions::SessionCommand::from(sessions::SetKept { kept: true }),
        )
    };
    let hidden = edge.serve(book("trust"), Arrival::Ip).await.unwrap_err();
    let missing = edge.serve(book("nowhere"), Arrival::Ip).await.unwrap_err();
    assert!(matches!(hidden, Unserved::Hidden { .. }));
    let unknown = |domain: &str| {
        Failure::Kernel(KernelError::Malformed(Malformed::UnknownAggregate {
            aggregate: domain.to_string(),
        }))
    };
    assert_eq!(hidden.answer(), unknown("trust"));
    assert_eq!(missing.answer(), unknown("nowhere"));
}

/// Each read model's descriptor, generated from `proto/ctxloom/readmodels`, derives the aggregates
/// its catch-up reads (`SOURCES`): the events that name it and the sources it is caught up on
/// are one set.
#[test]
fn each_read_models_declared_sources_are_those_its_catch_up_reads() {
    use angzarr_embedded::v1::component_descriptor::Kind;
    let sources_of = |descriptor: angzarr_embedded::v1::ComponentDescriptor| {
        let Some(Kind::Projector(projector)) = descriptor.kind else {
            panic!("a projector's descriptor: {descriptor:?}");
        };
        let mut sources = projector.input_aggregates;
        sources.sort();
        sources
    };
    let read = |sources: &[&str]| {
        let mut sources: Vec<String> = sources.iter().map(|s| (*s).to_string()).collect();
        sources.sort();
        sources
    };
    assert_eq!(
        sources_of(daemon_board::descriptor()),
        read(&daemon_board::SOURCES)
    );
    assert_eq!(
        sources_of(pending_messages::descriptor()),
        read(&pending_messages::SOURCES)
    );
    assert_eq!(
        sources_of(session_index::descriptor()),
        read(&session_index::SOURCES)
    );
    assert_eq!(
        sources_of(trust_index::descriptor()),
        read(&trust_index::SOURCES)
    );
    assert_eq!(
        sources_of(station_index::descriptor()),
        read(&station_index::SOURCES)
    );
    assert_eq!(
        sources_of(pending_approvals::descriptor()),
        read(&pending_approvals::SOURCES)
    );
    assert_eq!(
        sources_of(session_timeline::descriptor()),
        read(&session_timeline::SOURCES)
    );
    assert_eq!(
        sources_of(pending_launches::descriptor()),
        read(&pending_launches::SOURCES)
    );
    assert_eq!(sources_of(run_feed::descriptor()), read(&run_feed::SOURCES));
    assert_eq!(
        sources_of(library_checkout::descriptor()),
        read(&library_checkout::SOURCES)
    );
    assert_eq!(
        sources_of(held_projection::declared(scheduler_due::NAME)),
        read(&[scheduler::SCHEDULER_DOMAIN])
    );
}

/// A fact that hits the race cap against a store that loses every race is answered a failure its
/// sender holds and resends, and nothing is persisted: angzarr dead-letters no client's fact.
#[tokio::test]
async fn a_fact_at_the_race_cap_is_a_failure_the_sender_holds_over_the_app() {
    let world = World::new().await;
    let facts = Facts::new(world.edge());
    let before = world
        .edge()
        .events(&world.identity.run_cover(), 0)
        .await
        .unwrap()
        .len();
    world.store.fail(std::iter::repeat_n(
        Fault::Conflict,
        crate::core_link::RACE_RUNS.get() as usize,
    ));
    let answered = facts.record(&world.identity, exited()).await;
    let Err(runs_application::AppError::Failed { reason }) = answered else {
        panic!("a failure the sender retries: {answered:?}");
    };
    assert!(reason.contains("RETRY_CAP_EXHAUSTED"), "{reason}");
    assert_eq!(
        world
            .edge()
            .events(&world.identity.run_cover(), 0)
            .await
            .unwrap()
            .len(),
        before
    );
}

// The edge's own behaviours over the real App and a ctxloom domain (trust,
// exposed to loopback only). `embedded-edge` tests the same wrappers with a
// toy aggregate, since a driven adapter links no domain; here, the real ones.
mod the_edge_over_trust {
    use super::*;

    /// The events and delivery of an accepted answer.
    fn accepted(
        answered: angzarr_embedded::Answered,
    ) -> (
        Option<angzarr_embedded::v1::EventBook>,
        angzarr_embedded::v1::DeliveryOutcome,
    ) {
        match answered {
            angzarr_embedded::Answered::Accepted { events, delivery } => (events, delivery),
            refused @ angzarr_embedded::Answered::Refused(_) => panic!("refused: {refused:?}"),
        }
    }

    fn tree() -> Cover {
        Cover {
            aggregate: trust::TRUST_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([9; 16])),
            edition: None,
        }
    }

    fn found() -> CommandBook {
        CommandBook::command_of(
            tree(),
            &trust::TrustCommand::from(trust::GrantTrust {
                name: "p".to_string(),
                project_id: "id".to_string(),
                etag: "e".to_string(),
                current_etag: "e".to_string(),
                actor: trust::Actor {
                    user: "u".to_string(),
                },
            }),
        )
    }

    fn revoke() -> CommandBook {
        CommandBook::command_of(
            tree(),
            &trust::TrustCommand::from(trust::RevokeTrust {
                name: "p".to_string(),
                project_id: "id".to_string(),
                actor: trust::Actor {
                    user: "u".to_string(),
                },
            }),
        )
    }

    async fn edge() -> Arc<TheEdge> {
        InProcessCore::start(FaultyStore::<MemoryStore>::default())
            .await
            .edge()
    }

    /// `handle` answers the addressed stream's events and the delivery outcome, and a command that
    /// records nothing is answered for its stream with no events.
    #[tokio::test]
    async fn handle_answers_the_addressed_stream() {
        let edge = edge().await;
        let (events, delivery) = accepted(edge.handle(found()).await.unwrap());
        let book = events.expect("events");
        assert_eq!(book.cover, Some(tree()));
        assert_eq!(book.pages.len(), 1);
        assert_eq!(delivery, angzarr_embedded::v1::DeliveryOutcome::Applied);
        let book = accepted(edge.handle(found()).await.unwrap())
            .0
            .expect("events");
        assert_eq!(book.cover, Some(tree()));
        assert!(book.pages.is_empty());
    }

    /// `serve` admits the arrival a domain is exposed to (loopback) and hides it from another,
    /// naming the domain and recording nothing.
    #[tokio::test]
    async fn serve_admits_the_exposed_arrival_only() {
        let edge = edge().await;
        assert_eq!(
            edge.serve(found(), Arrival::Ip).await.unwrap_err(),
            Unserved::Hidden {
                domain: trust::TRUST_DOMAIN.to_string()
            }
        );
        assert!(edge.events(&tree(), 0).await.unwrap().is_empty());
        let (events, _) = accepted(edge.serve(found(), Arrival::Loopback).await.unwrap());
        assert_eq!(events.expect("events").pages.len(), 1);
        assert_eq!(edge.events(&tree(), 0).await.unwrap().len(), 1);
    }

    /// `events` reads a stream from a given sequence, oldest first, and answers none for an absent
    /// stream or a sequence past the head.
    #[tokio::test]
    async fn events_read_from_a_sequence() {
        let edge = edge().await;
        assert!(edge.events(&tree(), 0).await.unwrap().is_empty());
        edge.handle(found()).await.unwrap();
        edge.handle(revoke()).await.unwrap();
        let sequences = |pages: Vec<angzarr_embedded::v1::EventPage>| {
            pages
                .into_iter()
                .map(|p| p.sequence.map_or(0, |at| at.sequence))
                .collect::<Vec<_>>()
        };
        assert_eq!(sequences(edge.events(&tree(), 0).await.unwrap()), [0, 1]);
        assert_eq!(sequences(edge.events(&tree(), 1).await.unwrap()), [1]);
        assert!(edge.events(&tree(), 2).await.unwrap().is_empty());
    }
}

/// Every aggregate the daemon registers names its state message, so it is snapshotted: an
/// aggregate declared without `state` is never snapshotted or cached and rebuilds from its
/// whole stream on every load, silently, so the registry is held to name one for each.
#[tokio::test]
async fn every_registered_aggregate_names_its_state_and_so_is_snapshotted() {
    let core = InProcessCore::start_with(MemoryStore::default(), Projectors::filled).await;
    let catalog = core.catalog();
    let aggregates: Vec<&str> = catalog.aggregates().collect();
    assert!(
        aggregates.len() >= 12,
        "the daemon's aggregates are registered: {aggregates:?}"
    );
    let unsnapshotted: Vec<&str> = aggregates
        .iter()
        .copied()
        .filter(|aggregate| catalog.state(aggregate).is_none())
        .collect();
    assert!(
        unsnapshotted.is_empty(),
        "aggregates with no `state` in their proto option are never snapshotted: {unsnapshotted:?}"
    );
}

/// The pending-launches projector catches up from the core's own store and catalog: a run enqueued
/// through the App is owed a runner until its runner-started fact is recorded (step 1b-ii).
#[tokio::test]
async fn the_pending_launches_catch_up_over_the_cores_store_and_catalog() {
    let world = World::new().await;
    let mut pending = pending_launches::catch_up();
    let caught = pending
        .step(world.core.store(), world.core.catalog())
        .await
        .unwrap();
    assert!(caught.failures().is_empty());
    let owed = pending.projector().pending().launches();
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].session, SESSION);
    assert_eq!(owed[0].incarnation, 1);
    Facts::new(world.edge())
        .record(
            &world.identity,
            RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "claude-code".to_string(),
                workspace: "/work".to_string(),
                pid: 0,
            }),
        )
        .await
        .unwrap();
    pending
        .step(world.core.store(), world.core.catalog())
        .await
        .unwrap();
    assert!(pending.projector().pending().launches().is_empty());
}

/// The pending launches are a held projection the kernel folds inline: a run enqueued is owed a
/// runner in the handle at once with no catch-up walk, and is not once its runner started (S32).
#[tokio::test]
async fn the_pending_launches_are_folded_inline_by_the_kernel_with_no_catch_up() {
    let (world, kept) = World::registered().await;
    let launches = kept.launches.expect("the daemon's kernel registers them");
    let owed = launches.pending().launches();
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].session, SESSION);
    assert_eq!(owed[0].incarnation, 1);
    Facts::new(world.edge())
        .record(
            &world.identity,
            RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "claude-code".to_string(),
                workspace: "/work".to_string(),
                pid: 0,
            }),
        )
        .await
        .unwrap();
    assert!(launches.pending().launches().is_empty());
    assert_eq!(launches.pending().started().len(), 1);
}

/// A purge goes through the kernel, so its tombstone reaches every registered projector (session
/// index, pending messages, board, timelines, pending launches) as a commit's events do, with no
/// hand-feeding.
#[tokio::test]
async fn a_destroyed_sessions_tombstone_reaches_every_registered_projector() {
    let (world, kept) = World::registered().await;
    let index = kept.index.expect("the index");
    let pending = kept.pending.expect("the pending messages");
    let board = kept.board.expect("the board");
    let timelines = kept.timelines.expect("the timelines");
    let launches = kept.launches.expect("the pending launches");
    assert_eq!(index.index().records().len(), 1);
    assert!(board.board().session(SESSION).is_some());
    assert!(!timelines.index().entries(SESSION).is_empty());
    assert_eq!(launches.pending().launches().len(), 1);

    let session = uuid::Uuid::parse_str(SESSION).unwrap();
    let run = uuid::Uuid::from_slice(&world.identity.run.value).unwrap();
    let purger = world.core.share();
    for (domain, root) in [(runs::RUN_DOMAIN, run), (sessions::SESSION_DOMAIN, session)] {
        sessions_application::purge(&world.store, &purger, StreamRef::main(domain, root))
            .await
            .unwrap();
    }

    assert!(index.index().records().is_empty(), "the index forgot it");
    assert!(pending.pending().pending(SESSION).is_empty());
    assert!(
        board.board().session(SESSION).is_none(),
        "the board forgot it"
    );
    assert!(
        timelines.index().entries(SESSION).is_empty(),
        "the timeline forgot it"
    );
    assert!(
        launches.pending().launches().is_empty(),
        "the pending launches forgot it"
    );
}

/// A purge that removed nothing announces nothing and answers zero removed.
#[tokio::test]
async fn purging_a_stream_never_written_removes_nothing() {
    let (world, _) = World::registered().await;
    let purger = world.core.share();
    let removed = sessions_application::purge(
        &world.store,
        &purger,
        StreamRef::main(sessions::SESSION_DOMAIN, uuid::Uuid::from_u128(9)),
    )
    .await
    .unwrap();
    assert_eq!(removed, 0);
}

// ------------------------------------------------ the store closed (rulings 131, 140)
//
// A run's store is closed once the core is consumed and nothing else holds
// it, so the run exits with its log checkpointed into the file. Looked at the
// moment the close returns, with no wait. The holder a run's end must outlast
// (a hook call still in the listener past its grace) is forced in
// `oneshot.test.rs`, with the runtime left running.

type SqliteCore = InProcessCore<angzarr_embedded::angzarr_store_sqlite::SqliteStore>;

/// A project's real store under a temporary home, its core started on a
/// runtime of the run's kind (multi-thread), and the runtime.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
fn sqlite_core() -> (
    Arc<file_system::Rooted>,
    SqliteCore,
    tokio::runtime::Runtime,
) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let fs = Arc::new(file_system::Rooted::temp().unwrap());
    let core = runtime.block_on(async {
        let store = ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
            .open()
            .await
            .unwrap();
        InProcessCore::start(store).await
    });
    (fs, core, runtime)
}

fn beside(fs: &file_system::Rooted) -> Vec<&'static str> {
    use file_system::Fs;
    let dir = std::path::Path::new("/home/u/.ctxloom");
    ["ctxloom.db-wal", "ctxloom.db-shm"]
        .into_iter()
        .filter(|name| fs.exists(&dir.join(name)).unwrap())
        .collect()
}

/// Closing the consumed core closes its store, leaving no write-ahead or shared-memory file beside
/// it (rulings 131, 140).
#[test]
fn test_the_core_s_store_is_closed_once_the_core_is_consumed() {
    let (fs, core, runtime) = sqlite_core();
    // An edge a use case took, let go with the use case.
    drop(core.edge());
    runtime.block_on(core.close()).unwrap();
    assert_eq!(beside(&fs), Vec::<&str>::new(), "closed: nothing beside");
}

/// A task still running with an edge at the close (its runtime is not shut
/// down for the close) is a holder: the close refuses it, said, and never
/// drops the store quietly.
#[test]
fn test_a_task_still_holding_an_edge_is_a_close_error_not_a_drop() {
    let (_fs, core, runtime) = sqlite_core();
    let edge = core.edge();
    runtime.spawn(async move {
        let _held = edge;
        std::future::pending::<()>().await;
    });
    assert_eq!(core.edge_holders(), 2, "the task holds the edge");
    let unclosed = runtime.block_on(core.close());
    assert!(
        matches!(unclosed, Err(crate::Unclosed::StillHeld { holders: 2 })),
        "{unclosed:?}"
    );
}

/// An edge leaked past the run is the same error.
#[test]
fn test_an_edge_leaked_past_the_run_is_a_close_error_not_a_drop() {
    let (_fs, core, runtime) = sqlite_core();
    let leaked = core.edge();
    let unclosed = runtime.block_on(core.close());
    assert!(
        matches!(unclosed, Err(crate::Unclosed::StillHeld { holders: 2 })),
        "{unclosed:?}"
    );
    assert_eq!(
        crate::Unclosed::StillHeld { holders: 2 }.to_string(),
        "the run's store is still held (2 holders past the run's end) and was not closed"
    );
    drop(leaked);
}

// ------------------------------------------------ the read models registered (S32, T16)

fn mint_book(harp: &str) -> CommandBook {
    CommandBook::command_of(
        Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(
                *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
            )),
            edition: None,
        },
        &sessions::SessionCommand::from(sessions::MintSession {
            harp: harp.to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/w".to_string(),
            output_dir: "/o".to_string(),
            engine: "claude-code".to_string(),
            origin: sessions::Origin::Session,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        }),
    )
}

/// A SIMPLE request through the daemon's core waits for the read models it names and answers each
/// one's view, and the same instances caught up afterwards fold nothing twice (S32).
#[tokio::test]
async fn a_simple_request_answers_the_named_read_models_views() {
    use prost::Message as _;
    let mut kept = Projectors::default();
    let core = InProcessCore::start_with(MemoryStore::default(), |store| {
        kept = Projectors::filled(store);
        kept.clone()
    })
    .await;
    let synced = core
        .edge()
        .serve_sync(
            mint_book("amber-swift-owl"),
            vec!["session-index".to_string(), "daemon-board".to_string()],
            Arrival::Loopback,
        )
        .await
        .unwrap();
    let names: Vec<&str> = synced
        .projections
        .iter()
        .map(|p| p.projector.as_str())
        .collect();
    assert_eq!(names, ["session-index", "daemon-board"]);
    let session = daemon_proto::v1::Session::decode(
        synced.projections[0]
            .projection
            .as_ref()
            .expect("the index's view")
            .value
            .as_ref(),
    )
    .unwrap();
    assert_eq!(session.uid, SESSION);
    assert_eq!(session.engine, "claude-code");
    let index = kept.index.clone().unwrap();
    let mut caught = session_index::SessionIndex::caught_up(index.clone());
    caught.step(core.store(), core.catalog()).await.unwrap();
    assert_eq!(index.index().records().len(), 1, "folded once");
    let board = kept.board.unwrap();
    assert!(
        board.board().session(SESSION).is_some(),
        "the board folded it"
    );
}

/// A core a command runs registers no read model, so a SIMPLE request naming one is refused before
/// anything runs and records nothing.
#[tokio::test]
async fn a_core_with_no_read_model_refuses_a_simple_request_and_records_nothing() {
    let core = InProcessCore::start(MemoryStore::default()).await;
    let refused = core
        .edge()
        .serve_sync(
            mint_book("amber-swift-owl"),
            vec!["session-index".to_string()],
            Arrival::Loopback,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            refused,
            Unserved::Failed(Failure::Kernel(
                KernelError::SyncProjectorNotSubscribed { .. }
            ))
        ),
        "{refused:?}"
    );
    let cover = mint_book("x").cover.unwrap();
    assert!(core.edge().events(&cover, 0).await.unwrap().is_empty());
}

/// The exposure holds for a SIMPLE request as for any other: a domain not exposed to where it
/// arrived from is hidden.
#[tokio::test]
async fn a_simple_request_to_a_domain_not_exposed_is_hidden() {
    let core = InProcessCore::start_with(MemoryStore::default(), Projectors::filled).await;
    let mut book = mint_book("amber-swift-owl");
    book.cover.as_mut().unwrap().aggregate = projects::PROJECTS_DOMAIN.to_string();
    let refused = core
        .edge()
        .serve_sync(book, vec!["session-index".to_string()], Arrival::Loopback)
        .await
        .unwrap_err();
    assert!(matches!(refused, Unserved::Hidden { .. }), "{refused:?}");
}

/// A trust granted through the edge on loopback is answered by the trust-index view, and the
/// network never reaches a trust (step 8 U1).
#[tokio::test]
async fn a_trust_granted_through_the_edge_is_answered_by_the_trust_index() {
    use prost::Message as _;
    let mut kept = Projectors::default();
    let core = InProcessCore::start_with(MemoryStore::default(), |store| {
        kept = Projectors::filled(store);
        kept.clone()
    })
    .await;
    let name = "projects/calm-quiet-heron/trust";
    let grant = trust::GrantTrust {
        name: name.to_string(),
        project_id: "calm-otter".to_string(),
        etag: "e".to_string(),
        current_etag: "e".to_string(),
        actor: trust::Actor {
            user: "alice".to_string(),
        },
    };
    let cover = Cover {
        aggregate: trust::TRUST_DOMAIN.to_string(),
        root: Some(trust::trust_root(name)),
        edition: None,
    };
    let book = sessions::keyed_book(cover, &grant, "grant");
    let synced = core
        .edge()
        .serve_sync(
            book.clone(),
            vec!["trust-index".to_string()],
            Arrival::Loopback,
        )
        .await
        .unwrap();
    let trust = daemon_proto::v1::Trust::decode(
        synced.projections[0]
            .projection
            .as_ref()
            .expect("the index's view")
            .value
            .as_ref(),
    )
    .unwrap();
    assert_eq!(trust.name, name);
    assert!(trust.trusted);
    assert_eq!(kept.trusts.unwrap().index().trusted_now().len(), 1);
    // The network never reaches a trust.
    let hidden = core
        .edge()
        .serve_sync(book, vec!["trust-index".to_string()], Arrival::Ip)
        .await
        .unwrap_err();
    assert!(matches!(hidden, Unserved::Hidden { .. }), "{hidden:?}");
}

/// A tree observation recorded through the edge on loopback is answered by the library-checkout
/// view with each path at its event's sequence, the same observation again is a duplicate, and the
/// network never reaches a tree (step 10a U0).
#[tokio::test]
async fn an_observation_through_the_edge_is_answered_by_the_library_checkout() {
    use prost::Message as _;
    let mut kept = Projectors::default();
    let core = InProcessCore::start_with(MemoryStore::default(), |store| {
        kept = Projectors::filled(store);
        kept.clone()
    })
    .await;
    let project = sessions::ProjectName::parse("projects/calm-quiet-heron").unwrap();
    let tree = library_tree::TreeName::checkout(project, "brisk-copper-moth").unwrap();
    let path = "content/bundles/v2/demo/bundle.yaml";
    let fact = library_tree::RecordTreeObserved {
        name: tree.to_string(),
        kind: library_tree::TreeKind::Checkout,
        base_cause: String::new(),
        head_before: String::new(),
        head_after: "h-0".to_string(),
        tree_after: "t-0".to_string(),
        changes: vec![library_tree::Change {
            path: path.to_string(),
            status: library_tree::ChangeStatus::Added,
            from_oid: String::new(),
            to_oid: "y1".to_string(),
            from_path: String::new(),
        }],
        dirty_after: vec![library_tree::DirtyPath {
            path: path.to_string(),
            oid: "y1".to_string(),
        }],
        baseline: true,
    };
    let book = library_tree::observation_book(&tree, &fact);
    let synced = core
        .edge()
        .serve_record_sync(
            book.clone(),
            vec!["library-checkout".to_string()],
            Arrival::Loopback,
        )
        .await
        .unwrap();
    let state = library_domain_proto::state::v1::LibraryState::decode(
        synced.projections[0]
            .projection
            .as_ref()
            .expect("the checkout's view")
            .value
            .as_ref(),
    )
    .unwrap();
    assert_eq!(state.name, tree.to_string());
    assert_eq!(state.head, "h-0");
    assert_eq!(
        state
            .resources
            .get(path)
            .map(|r| (r.sequence, r.oid.as_str())),
        Some((0, "y1"))
    );
    assert_eq!(
        kept.checkouts
            .as_ref()
            .unwrap()
            .checkouts()
            .etag(&tree.root(), path)
            .as_deref(),
        Some("y1")
    );
    let cover = book.cover.clone().unwrap();
    let again = core
        .edge()
        .serve_record_sync(
            book.clone(),
            vec!["library-checkout".to_string()],
            Arrival::Loopback,
        )
        .await;
    assert!(again.is_ok(), "{again:?}");
    assert_eq!(core.edge().events(&cover, 0).await.unwrap().len(), 1);
    let hidden = core
        .edge()
        .serve_record_sync(book, vec!["library-checkout".to_string()], Arrival::Ip)
        .await
        .unwrap_err();
    assert!(matches!(hidden, Unserved::Hidden { .. }), "{hidden:?}");
}

/// An approval ask is recorded in process on its run and projected into the pending approvals, its
/// answer is a loopback SIMPLE request answered as the pending approvals hold it, and no outside
/// caller reaches a name's claim (step 8 U4).
#[tokio::test]
async fn an_ask_recorded_in_process_is_answered_over_loopback_and_projected() {
    use prost::Message as _;
    let mut kept = Projectors::default();
    let core = InProcessCore::start_with(MemoryStore::default(), |store| {
        kept = Projectors::filled(store);
        kept.clone()
    })
    .await;
    let cover = run_asks_support::run_cover();
    core.edge()
        .handle(run_asks_support::enqueue_book())
        .await
        .unwrap();
    core.edge()
        .record(run_asks_support::ask_book(1, 300))
        .await
        .unwrap();
    let pending = kept.approvals.clone().unwrap();
    assert_eq!(
        pending.index().listed("projects/amber", None, true).len(),
        1
    );
    let answer = runs::AnswerRunAsk {
        request_id: run_asks_support::request_id(1),
        option: "allow-once".to_string(),
        message: String::new(),
    };
    let book = sessions::keyed_book(cover, &answer, "answer:1");
    let synced = core
        .edge()
        .serve_sync(
            book.clone(),
            vec!["pending-approvals".to_string()],
            Arrival::Loopback,
        )
        .await
        .unwrap();
    let answered = daemon_proto::v1::Approval::decode(
        synced.projections[0]
            .projection
            .as_ref()
            .expect("the pending approvals' view")
            .value
            .as_ref(),
    )
    .unwrap();
    assert_eq!(answered.state, "answered");
    assert_eq!(answered.option, "allow-once");
    // The runs domain is exposed on the network (its runners report there), so an
    // answer is kept from a network caller by the run gate's allowlist, which names
    // no `AnswerRunAsk` (`run_gate.test.rs`), not by this core.
    let claim = approvals::ClaimApprovalName {
        project_id: "calm-otter".to_string(),
        ask_id: "ask-pale-moth".to_string(),
        approval: "a".to_string(),
    };
    let names = Cover {
        aggregate: approvals::APPROVAL_NAMES_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes([6; 16])),
        edition: None,
    };
    let unexposed = core
        .edge()
        .serve(
            sessions::keyed_book(names, &claim, "claim"),
            Arrival::Loopback,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(unexposed, Unserved::Hidden { .. }),
        "{unexposed:?}"
    );
}

// Owner ruling 2026-11-16: only the daemon's core resumes owed policy work
// at start, and only it registers the alarm consumers' policies; a CLI
// command's core (`InProcessCore::start`) scans no policy source.
mod resume_at_start {
    use std::sync::{Arc, Mutex};

    use angzarr_embedded::angzarr_ports::Uuid as CommandId;
    use angzarr_embedded::angzarr_ports::{
        ListStreams, PositionKey, PositionStore, Processed, Slice, SnapshotStore, StoreError,
        StreamRef, Write, Written,
    };
    use angzarr_embedded::testing::MemoryStore;
    use angzarr_embedded::v1::{Cover, EventPage, Snapshot};
    use angzarr_embedded::EventStore;
    use run_ports::Edge as _;

    use crate::run_asks_support;
    use crate::{InProcessCore, Projectors};

    /// What a start asked of the store that only a resume asks: every
    /// stream listed, each domain's streams, each handler's record.
    #[derive(Default, Debug)]
    struct Asked {
        listed: usize,
        covered: Vec<String>,
        processed: Vec<String>,
    }

    /// A memory store that counts the scans a resume makes; clones share
    /// the store and the count.
    #[derive(Clone, Default)]
    struct Counting {
        inner: MemoryStore,
        asked: Arc<Mutex<Asked>>,
    }

    impl Counting {
        fn asked(&self) -> std::sync::MutexGuard<'_, Asked> {
            self.asked.lock().unwrap()
        }

        fn forget(&self) {
            *self.asked() = Asked::default();
        }
    }

    impl EventStore for Counting {
        async fn write(&self, write: Write<'_>) -> Result<Written, StoreError> {
            self.inner.write(write).await
        }

        async fn read(
            &self,
            stream: StreamRef<'_>,
            from: u64,
            to: Option<u64>,
        ) -> Result<Slice, StoreError> {
            self.inner.read(stream, from, to).await
        }

        async fn find_command(
            &self,
            stream: StreamRef<'_>,
            command_id: CommandId,
        ) -> Result<Vec<EventPage>, StoreError> {
            self.inner.find_command(stream, command_id).await
        }

        async fn covers(&self, domain: &str) -> Result<Vec<Cover>, StoreError> {
            self.asked().covered.push(domain.to_string());
            self.inner.covers(domain).await
        }
    }

    impl SnapshotStore for Counting {
        async fn read_snapshot(
            &self,
            stream: StreamRef<'_>,
        ) -> Result<Option<Snapshot>, StoreError> {
            self.inner.read_snapshot(stream).await
        }

        async fn write_snapshot(
            &self,
            stream: StreamRef<'_>,
            snapshot: &Snapshot,
        ) -> Result<(), StoreError> {
            self.inner.write_snapshot(stream, snapshot).await
        }
    }

    impl PositionStore for Counting {
        async fn position(&self, key: PositionKey<'_>) -> Result<u64, StoreError> {
            self.inner.position(key).await
        }
    }

    impl ListStreams for Counting {
        async fn list_streams(
            &self,
            aggregate: Option<&str>,
        ) -> Result<Vec<(Cover, u64)>, StoreError> {
            self.asked().listed += 1;
            self.inner.list_streams(aggregate).await
        }
    }

    impl Processed for Counting {
        async fn processed(&self, handler: &str) -> Result<Vec<(Cover, u64)>, StoreError> {
            self.asked().processed.push(handler.to_string());
            self.inner.processed(handler).await
        }
    }

    impl angzarr_embedded::Outbox for Counting {
        async fn pending(
            &self,
            limit: usize,
        ) -> Result<Vec<angzarr_embedded::OutboxEntry>, StoreError> {
            self.inner.pending(limit).await
        }

        async fn clear(&self, owner: &str, ids: &[uuid::Uuid]) -> Result<u64, StoreError> {
            self.inner.clear(owner, ids).await
        }
    }

    impl angzarr_embedded::angzarr_ports::Changes for Counting {
        async fn changes_cursor(
            &self,
        ) -> Result<angzarr_embedded::angzarr_ports::ChangeCursor, StoreError> {
            self.inner.changes_cursor().await
        }

        async fn changed_since(
            &self,
            since: &angzarr_embedded::angzarr_ports::ChangeCursor,
            limit: usize,
        ) -> Result<angzarr_embedded::angzarr_ports::Changed, StoreError> {
            self.inner.changed_since(since, limit).await
        }
    }

    impl angzarr_embedded::angzarr_ports::FeedCursors for Counting {
        async fn feed_cursor(
            &self,
            key: &str,
        ) -> Result<Option<angzarr_embedded::angzarr_ports::ChangeCursor>, StoreError> {
            self.inner.feed_cursor(key).await
        }

        async fn keep_feed_cursor(
            &self,
            key: &str,
            cursor: &angzarr_embedded::angzarr_ports::ChangeCursor,
        ) -> Result<(), StoreError> {
            self.inner.keep_feed_cursor(key, cursor).await
        }
    }

    /// A store holding one ask whose arming is owed: recorded by a core
    /// with no alarm consumer, so no policy has handled it yet.
    async fn an_owed_arming() -> Counting {
        let store = Counting::default();
        // A first daemon start: each receiver's restart cursor is saved at the feed's position, as
        // it is at the first start of any store. A receiver subscribed for the first time is
        // handed nothing of the history before it.
        drop(InProcessCore::start_with(store.clone(), |_| Projectors::default()).await);
        let core =
            InProcessCore::start_consuming(store.clone(), |_| Projectors::default(), &[]).await;
        for book in [
            run_ports::Book::Command(run_asks_support::enqueue_book()),
            run_ports::Book::Fact(run_asks_support::ask_book(1, 300)),
        ] {
            core.edge().send(book).await.unwrap();
        }
        drop(core);
        assert!(
            store
                .covers(scheduler::SCHEDULER_DOMAIN)
                .await
                .unwrap()
                .is_empty(),
            "nothing armed yet"
        );
        store.forget();
        store
    }

    /// A CLI command's core starts without a resume: it lists no stream, scans no domain and reads
    /// no handler's record (owner ruling 2026-11-16).
    #[tokio::test]
    async fn a_command_cores_start_scans_no_policy_source() {
        let store = an_owed_arming().await;
        let core = InProcessCore::start(store.clone()).await;
        let asked = store.asked();
        assert_eq!(asked.listed, 0, "{asked:?}");
        assert!(asked.covered.is_empty(), "{asked:?}");
        assert!(asked.processed.is_empty(), "{asked:?}");
        drop(asked);
        drop(core);
    }

    /// An owed arming stays owed through a command core's start and is paid by the daemon's next
    /// start, which arms the ask's alarm (owner ruling 2026-11-16).
    #[tokio::test]
    async fn owed_policy_work_waits_for_the_daemons_start() {
        let store = an_owed_arming().await;
        drop(InProcessCore::start(store.clone()).await);
        assert!(
            store
                .covers(scheduler::SCHEDULER_DOMAIN)
                .await
                .unwrap()
                .is_empty(),
            "a command core's start armed nothing"
        );
        let daemon = InProcessCore::start_with(store.clone(), |_| Projectors::default()).await;
        assert_eq!(
            store
                .covers(scheduler::SCHEDULER_DOMAIN)
                .await
                .unwrap()
                .len(),
            1,
            "the daemon's start armed the ask's alarm"
        );
        drop(daemon);
    }

    /// The daemon's core catches up nothing at start: no stream is listed, no domain's covers
    /// scanned, no handler's record read. Every handler is handed a stream's events when one
    /// commits to it (angzarr, decision 14.166).
    #[tokio::test]
    async fn the_daemons_core_start_catches_up_nothing() {
        let store = an_owed_arming().await;
        let core = InProcessCore::start_with(store.clone(), |_| Projectors::default()).await;
        let asked = store.asked();
        assert_eq!(asked.listed, 0, "{asked:?}");
        assert!(asked.covered.is_empty(), "{asked:?}");
        assert!(asked.processed.is_empty(), "{asked:?}");
        drop(asked);
        drop(core);
    }

    /// A command core registers no alarm consumer, so an ask committed through it arms nothing in
    /// process (owner ruling 2026-11-16).
    #[tokio::test]
    async fn a_command_core_registers_no_alarm_consumer() {
        let store = Counting::default();
        let core = InProcessCore::start(store.clone()).await;
        for book in [
            run_ports::Book::Command(run_asks_support::enqueue_book()),
            run_ports::Book::Fact(run_asks_support::ask_book(1, 300)),
        ] {
            core.edge().send(book).await.unwrap();
        }
        assert!(store
            .covers(scheduler::SCHEDULER_DOMAIN)
            .await
            .unwrap()
            .is_empty());
        drop(core);
    }
}

/// A held read model's gap fill reads a stream through the upcasters it holds, like every other
/// reader: an event of the old shape reaches the fold in the current one (stored-data rule: old
/// shape read, never refused or dropped), and an event no rule takes is handed on as it is.
#[tokio::test]
async fn a_gap_fill_reads_a_stored_event_through_its_domains_upcaster() {
    use angzarr_embedded::{Any, EventStore, Upcaster, Write};
    use held_projection::Fill;
    const OLD: &str = "test.Old";
    const NEW: &str = "test.New";
    let store = Arc::new(MemoryStore::default());
    let cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(
            *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
        )),
        edition: None,
    };
    let stream = StreamRef::try_from(&cover).unwrap();
    let page = |at: u64, type_url: &str| angzarr_embedded::v1::EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(at)),
        body: Some(angzarr_embedded::v1::event_page::Body::Event(Any {
            type_url: type_url.to_string(),
            value: vec![1, 2, 3].into(),
        })),
        ..Default::default()
    };
    store
        .write(Write::append(
            stream.aggregate,
            stream,
            0,
            &[
                page(0, &format!("type.googleapis.com/{OLD}")),
                page(1, "type.googleapis.com/test.Other"),
            ],
        ))
        .await
        .unwrap();
    let upcaster =
        Upcaster::new("test-upcaster", sessions::SESSION_DOMAIN).on_event(OLD, &[NEW], |stored| {
            Ok(Any {
                type_url: format!("type.googleapis.com/{NEW}"),
                value: stored.value.clone(),
            })
        });
    let read = super::StoreFill::with(Arc::clone(&store), vec![upcaster])
        .pages(&cover, 0, 2)
        .await
        .unwrap();
    let urls: Vec<&str> = read
        .iter()
        .map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event.type_url.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        urls,
        [
            "type.googleapis.com/test.New",
            "type.googleapis.com/test.Other"
        ]
    );
}

/// With no upcaster held, which is what the daemon's list is until a stored shape changes, a gap
/// fill hands a stream's pages on exactly as stored.
#[tokio::test]
async fn a_gap_fill_with_no_upcaster_hands_the_pages_on_as_stored() {
    use angzarr_embedded::{EventStore, Write};
    use held_projection::Fill;
    assert!(super::domain_upcasters().is_empty());
    let store = Arc::new(MemoryStore::default());
    let cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(
            *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
        )),
        edition: None,
    };
    let stream = StreamRef::try_from(&cover).unwrap();
    let page = angzarr_embedded::v1::EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
        body: Some(angzarr_embedded::v1::event_page::Body::Event(
            angzarr_embedded::Any {
                type_url: "type.googleapis.com/test.Old".to_string(),
                value: vec![1].into(),
            },
        )),
        ..Default::default()
    };
    store
        .write(Write::append(
            stream.aggregate,
            stream,
            0,
            std::slice::from_ref(&page),
        ))
        .await
        .unwrap();
    let read = super::StoreFill::new(Arc::clone(&store))
        .pages(&cover, 0, 1)
        .await
        .unwrap();
    assert_eq!(read, vec![page]);
}

/// A projector that fails on an event, in the application run sync inline: a handler run inline has
/// no failure setting (angzarr's driven bus ignores the application-wide SKIP; nothing in a call
/// retries or backs off). Its failure is not the caller's, the event is dead-lettered, and the
/// projector's position STAYS at the failed event, its work owed: it is handed that event again
/// at the stream's next event, ahead of anything later, so a failure that never clears holds the
/// stream's later events back from that projector.
mod a_failing_projector_stays_owed {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use angzarr_embedded::angzarr_router::cpb;
    use angzarr_embedded::angzarr_router::error::CodedError;
    use angzarr_embedded::v1::{component_descriptor, ComponentDescriptor, ProjectorDescriptor};
    use angzarr_embedded::{Processed, ProjectorHandler};

    use super::*;

    /// The projector's name in the store's record.
    const FAILING: &str = "failing-runs-view";

    /// Handed books, across the one test that reads it.
    static HANDED: AtomicUsize = AtomicUsize::new(0);

    /// A projector of the runs' events that fails on every one it is handed.
    struct AlwaysFails;

    impl ProjectorHandler for AlwaysFails {
        fn name(&self) -> &str {
            FAILING
        }

        async fn dispatch(
            &self,
            _request: &cpb::ProjectRequest,
        ) -> Result<cpb::ProjectResponse, CodedError> {
            HANDED.fetch_add(1, Ordering::SeqCst);
            Err(CodedError::bug("test-view-down", []))
        }
    }

    fn register_failing(registry: &mut angzarr_embedded::Registry) {
        let descriptor = ComponentDescriptor {
            name: FAILING.to_string(),
            rules_version: "test".to_string(),
            kind: Some(component_descriptor::Kind::Projector(ProjectorDescriptor {
                input_aggregates: vec![runs::RUN_DOMAIN.to_string()],
                ..ProjectorDescriptor::default()
            })),
        };
        registry
            .described_projector(descriptor, AlwaysFails)
            .expect("the failing projector registers");
    }

    /// Two events land on one run's stream while its projector fails on each: the commits
    /// stand, the failed event is dead-lettered once, the projector's position stays at it (it
    /// has none), and the stream's next event hands it the failed event again.
    #[tokio::test]
    async fn test_a_failing_projector_stays_at_the_failed_event_and_is_handed_it_again() {
        use angzarr_embedded::angzarr_ports::DeadLetterStore;
        let store = MemoryStore::default();
        let core = InProcessCore::start_consuming(
            store.clone(),
            |_| Projectors::default(),
            &[register_failing],
        )
        .await;
        for book in [
            run_ports::Book::Command(run_asks_support::enqueue_book()),
            run_ports::Book::Fact(run_asks_support::ask_book(1, 300)),
        ] {
            core.edge()
                .send(book)
                .await
                .expect("a receiver's failure is not the caller's");
        }
        let position = store
            .processed(FAILING)
            .await
            .unwrap()
            .into_iter()
            .find(|(cover, _)| *cover == run_asks_support::run_cover())
            .map(|(_, at)| at);
        assert_eq!(position, None, "the position stays at the failed event");
        assert!(
            HANDED.load(Ordering::SeqCst) >= 2,
            "the next event hands the failed one again"
        );
        let cover = run_asks_support::run_cover();
        let stream = angzarr_embedded::StreamRef::try_from(&cover).unwrap();
        let letters = store.dead_letters(stream).await.unwrap();
        assert_eq!(letters.len(), 1, "the failed event is dead-lettered once");
        drop(core);
    }
}

/// A daemon start over the projections its read models keep restores the run feed and the pending
/// messages from their files: here from an EMPTY store, so nothing could have been refolded. The
/// run a first start enqueued is known to the restarted feed, and the sessions' messages file is
/// there too.
#[tokio::test]
async fn test_a_restart_restores_the_run_feed_from_its_projection_not_from_the_store() {
    use file_system::Fs as _;
    let fs = file_system::Rooted::temp().unwrap();
    let dir = std::path::Path::new("/home/u/.ctxloom/projections");
    let store = FaultyStore::<MemoryStore>::default();
    let mut kept = Projectors::default();
    let mut notes = Vec::new();
    let core = InProcessCore::start_with(store.clone(), |store| {
        (kept, notes) = Projectors::stored(store, &fs, dir);
        kept.clone()
    })
    .await;
    assert!(notes.is_empty(), "{notes:?}");
    let world = World::minted_on(store, core).await;
    let run = world.identity.run.clone();
    let feed = kept.run_feed.clone().unwrap();
    assert!(feed.feed().face(&run).is_some(), "folded live");
    let sessions = kept.index.clone().unwrap().index().records();
    assert!(!sessions.is_empty(), "the session index folded live");
    let on_board: Vec<String> = kept
        .board
        .clone()
        .unwrap()
        .board()
        .sessions()
        .map(|(id, _)| id.to_string())
        .collect();
    assert!(!on_board.is_empty(), "the board folded live");
    drop((world, feed, kept));

    let (restarted, notes) = Projectors::stored(&Arc::new(MemoryStore::default()), &fs, dir);
    assert!(notes.is_empty(), "{notes:?}");
    let feed = restarted.run_feed.unwrap();
    assert!(
        feed.feed().face(&run).is_some(),
        "restored from the projection, the store holding nothing"
    );
    let board = restarted.board.unwrap();
    assert_eq!(
        board
            .board()
            .sessions()
            .map(|(id, _)| id.to_string())
            .collect::<Vec<_>>(),
        on_board,
        "the board is restored from its projection, the store holding nothing"
    );
    assert!(
        board.positions().is_some(),
        "its catch-up resumes from stored marks"
    );
    let index = restarted.index.unwrap();
    assert_eq!(
        index.index().records(),
        sessions,
        "the session index is restored from its projection, the store holding nothing"
    );
    assert!(
        index.positions().is_some(),
        "its catch-up resumes from stored marks"
    );
    let positions = feed.positions().expect("a kept feed has positions");
    let marks = positions.marks("run-feed").await.unwrap();
    assert!(!marks.is_empty(), "its catch-up resumes from stored marks");
    for name in [
        "pending-approvals",
        "station-index",
        "trust-index",
        "run-feed",
        "pending-messages",
        "pending-launches",
        "session-timeline",
        "session-index",
        "daemon-board",
    ] {
        assert!(
            fs.exists(&dir.join(format!("{name}.db"))).unwrap(),
            "{name} has a file of its own"
        );
    }
}

/// A projection that cannot be opened (its path is a file) is said, and its model is held in
/// memory: the start goes on and the model refolds, as it did before projections were kept.
#[tokio::test]
async fn test_a_projection_that_cannot_open_is_said_and_the_model_is_held_in_memory() {
    use file_system::{Fs, Perms};
    let fs = file_system::Rooted::temp().unwrap();
    let dir = std::path::Path::new("/home/u/.ctxloom/projections");
    fs.create_dir_all(dir.parent().unwrap(), os::Mode::from_bits(0o700))
        .unwrap();
    fs.write_atomic(
        dir,
        b"not a directory",
        Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    let (kept, notes) = Projectors::stored(&Arc::new(MemoryStore::default()), &fs, dir);
    assert_eq!(notes.len(), 9, "{notes:?}");
    assert!(notes[0].contains("pending-messages"));
    assert!(
        kept.pending.unwrap().positions().is_none(),
        "held in memory"
    );
}

/// Every persisted read model keeps its own position (decision 14.172): it answers angzarr's
/// asks from the file of its own, so angzarr keeps none for it; the two kept in memory only are
/// tracked as before.
#[test]
fn test_the_nine_stored_projections_keep_their_own_position() {
    use angzarr_embedded::ProjectorHandler;
    let fs = file_system::Rooted::temp().unwrap();
    let dir = std::path::Path::new("/home/u/.ctxloom/projections");
    let (kept, notes) = Projectors::stored(&Arc::new(MemoryStore::default()), &fs, dir);
    assert!(notes.is_empty(), "{notes:?}");
    let keeps = [
        (
            "pending-messages",
            kept.pending.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "run-feed",
            kept.run_feed.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "session-timeline",
            kept.timelines.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "pending-launches",
            kept.launches.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "trust-index",
            kept.trusts.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "station-index",
            kept.stations.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "pending-approvals",
            kept.approvals.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "session-index",
            kept.index.as_ref().map(|m| m.keeper().is_some()),
        ),
        (
            "daemon-board",
            kept.board.as_ref().map(|m| m.keeper().is_some()),
        ),
    ];
    for (name, keeps) in keeps {
        assert_eq!(keeps, Some(true), "{name} answers its own position");
    }
    assert_eq!(kept.due.as_ref().map(|m| m.keeper().is_some()), Some(false));
    assert_eq!(
        kept.checkouts.as_ref().map(|m| m.keeper().is_some()),
        Some(false)
    );
}

/// A session minted through `edge`.
async fn minted_through(
    edge: &Arc<EmbeddedEdge<Arc<angzarr_embedded::angzarr_store_sqlite::SqliteStore>>>,
) {
    let mint = sessions::MintSession {
        harp: "amber-swift-owl".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/w".to_string(),
        output_dir: "/o".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    let cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(
            *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
        )),
        edition: None,
    };
    edge.handle(CommandBook::command_of(
        cover,
        &sessions::SessionCommand::from(mint),
    ))
    .await
    .unwrap();
}

/// A daemon started over a store REPLACED since the projections were folded (another identity:
/// the history under their rows is gone) clears each stored projection at its start, so no read
/// model serves the old store's rows; started over the SAME store, the projections stand and
/// nothing is refolded.
#[tokio::test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
async fn test_a_start_over_a_replaced_store_clears_the_stored_projections() {
    use file_system::Fs as _;
    let fs = Arc::new(file_system::Rooted::temp().unwrap());
    let dir = std::path::Path::new("/home/u/.ctxloom/projections");
    let stores = ctxloom_store_sqlite::Stores::new(
        fs.clone(),
        os::host().flavor().from_top("/home/u/.ctxloom"),
    );
    let started = |store: angzarr_embedded::angzarr_store_sqlite::SqliteStore| {
        let fs = Arc::clone(&fs);
        async move {
            let mut kept = Projectors::default();
            let core = InProcessCore::start_with(store, |store| {
                kept = Projectors::stored(store, fs.as_ref(), dir).0;
                kept.clone()
            })
            .await;
            (core, kept)
        }
    };

    let (core, kept) = started(stores.open().await.unwrap()).await;
    minted_through(&core.edge()).await;
    assert_eq!(kept.index.as_ref().unwrap().index().records().len(), 1);
    drop(kept);
    core.close().await.unwrap();

    let (core, kept) = started(stores.open().await.unwrap()).await;
    assert_eq!(
        kept.index.as_ref().unwrap().index().records().len(),
        1,
        "the same store: the projection stands, restored from its file"
    );
    drop(kept);
    core.close().await.unwrap();

    // The store is replaced: a new file, a new identity; the projections' files stay.
    let db = stores.path();
    for file in [
        db.clone(),
        db.with_extension("db-wal"),
        db.with_extension("db-shm"),
    ] {
        if fs.exists(&file).unwrap() {
            fs.remove_file(&file).unwrap();
        }
    }
    let (core, kept) = started(stores.open().await.unwrap()).await;
    assert!(
        kept.index.as_ref().unwrap().index().records().is_empty(),
        "the replaced store: no row of the old one is served"
    );
    assert!(kept
        .board
        .as_ref()
        .unwrap()
        .board()
        .sessions()
        .next()
        .is_none());
    minted_through(&core.edge()).await;
    assert_eq!(
        kept.index.as_ref().unwrap().index().records().len(),
        1,
        "and it refolds from the new store's events"
    );
    drop(kept);
    core.close().await.unwrap();
}

/// A bus's own failures are told, not only a receiver's on an event: a subscription that has not
/// started, and a serve that ended on a failure, are each said with what they concern, so a
/// stalled chain is never silent.
mod the_bus_failures_are_told {
    use std::sync::Mutex;

    use angzarr_embedded::angzarr_bus::{Report as BusReport, Unstarted};
    use angzarr_embedded_host::bus::Report;

    use super::*;

    fn told_of(report: &Report<'_>) -> Vec<(String, String, String)> {
        let said = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&said);
        let tell = crate::core_link::reported_to(Arc::new(move |receiver, at, code| {
            into.lock()
                .unwrap()
                .push((receiver.to_string(), at.to_string(), code.to_string()));
        }));
        tell(report);
        let told = said.lock().unwrap().clone();
        told
    }

    /// A subscription that has not started is told, by its name and `its start`.
    #[test]
    fn test_a_subscription_that_has_not_started_is_told() {
        let unstarted = Unstarted::CursorOverflowed {
            subscription: "child-mint".to_string(),
        };
        let told = told_of(&Report::Served(&BusReport::Unstarted(&unstarted)));
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].0, "child-mint");
        assert_eq!(told[0].1, "its start");
    }

    /// A serve that ended on a failure is told, under the subscriptions it served.
    #[test]
    fn test_a_serve_that_ended_on_a_failure_is_told_with_its_subscriptions() {
        let failure = KernelError::Malformed(Malformed::UnknownAggregate {
            aggregate: "x".to_string(),
        });
        let subscriptions = ["a".to_string(), "b".to_string()];
        let told = told_of(&Report::ServeFailed {
            subscriptions: &subscriptions,
            failure: &failure,
        });
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].0, "a, b");
        assert_eq!(told[0].1, "its serve");
    }
}
