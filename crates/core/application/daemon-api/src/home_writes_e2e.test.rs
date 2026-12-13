//! A narrowing end to end: recorded through `UpdateHomeWrite`, a distill run
//! enqueued after it is left without the home write, and the run gate refuses
//! the runner's `ReplaceFile` on the home library; a run enqueued without a
//! narrowing is allowed it.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, Credential, Gate};
use angzarr_embedded::v1::{
    command_page, event_page, Command, CommandBook, CommandPage, Cover, Uuid,
};
use angzarr_embedded::Payload;
use daemon_proto::v1;
use library_tree::{tree_root, LibraryCommand, ReplaceFile, LIBRARY_DOMAIN};
use run_ports::{Bearer, Edge, Token, TokenSource};
use runs_application::{
    ChildEvidence, ChildPlans, EnqueueRequest, Enqueuer, Evidence, Identity, MemoryRunRecords,
    RunFacts, RunGate, RunRecord, RunRecords,
};
use sessions::LaunchChild;

use crate::server::tests::{fixture, World};
use crate::Api;

const SESSION: &str = "0195f0a4-7b1e-7000-8000-0000000000aa";
const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";
const HOME: &str = "users/me/library";
const NOTES: &str = "content/bundles/v2/notes.md";
const REQUEST: &str = "0195f0a4-7b1e-7000-8000-000000000001";

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &LaunchChild) -> Option<ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &RunFacts) -> Option<runs_application::OwnerPlace> {
        None
    }
}

struct Fixed;

impl TokenSource for Fixed {
    fn mint(&self) -> Token {
        Token::from_bytes([77; 32])
    }
}

fn session_root() -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::parse_str(SESSION).unwrap().as_bytes())
}

/// The session minted, then a distill run enqueued on it; the footprint the run recorded.
async fn footprint_enqueued(api: &Api<World>) -> runs::Footprint {
    let edge = Arc::clone(&api.parts.edge);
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
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(session_root()),
        edition: None,
    };
    edge.handle(sessions::keyed_book(cover, &mint, "mint"))
        .await
        .unwrap();
    let spec = runs::LaunchSpec {
        distill: Some(runs::DistillPurpose {
            tree: HOME.to_string(),
            path: NOTES.to_string(),
            base_oid: "b1".to_string(),
            ..runs::DistillPurpose::default()
        }),
        ..runs::LaunchSpec::default()
    };
    let enqueued = Enqueuer::new(Arc::clone(&edge))
        .enqueue(EnqueueRequest {
            session: SESSION.to_string(),
            incarnation: 1,
            mode: runs::RunMode::OneShot,
            evidence: Evidence::passing("claude-code"),
            grant: None,
            spec: Some(spec),
            owner: None,
            harp: String::new(),
            footprint: Box::default(),
            open_incarnation: None,
            location: None,
        })
        .await
        .unwrap();
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(enqueued.run),
        edition: None,
    };
    let pages = edge.events(&cover, 0).await.unwrap();
    pages
        .iter()
        .find_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) => match runs::RunEvent::from_any(any) {
                Ok(runs::RunEvent::RunEnqueued(enqueued)) => enqueued.grant,
                _ => None,
            },
            _ => None,
        })
        .and_then(|grant| grant.footprint)
        .expect("a footprint")
}

/// Whether the run gate still lets a runner holding `footprint` write a replace on the home library, after stamping it.
async fn replace_is_owned(footprint: runs::Footprint) -> bool {
    let key = Token::from_bytes([77; 32]);
    let store = Arc::new(MemoryRunRecords::default());
    store.launched(
        RUN,
        RunRecord {
            facts: RunFacts {
                identity: Identity {
                    run: Uuid::from_bytes([1; 16]),
                    session: Uuid::from_bytes([2; 16]),
                    incarnation: 1,
                    harp: "owl".to_string(),
                    depth: 0,
                },
                project_id: "calm-otter".to_string(),
            },
            delegation_limit: 3,
            fact_urls: Vec::new(),
            bootstrap: Token::from_bytes([42; 32]).digest(),
            attach: Some(key.digest()),
            footprint: Some(footprint),
        },
    );
    let gate = RunGate::new(
        Arc::clone(&store) as Arc<dyn RunRecords>,
        Arc::new(NoPlans),
        Arc::new(Fixed),
    );
    let bearer = Bearer::compose(RUN, &key);
    let credential = Credential::bearer(bearer.expose().as_bytes());
    let runner = gate
        .identify(Arrival::Loopback, Some(&credential))
        .await
        .expect("admitted")
        .identity()
        .clone();
    let command: LibraryCommand = ReplaceFile {
        name: HOME.to_string(),
        path: NOTES.to_string(),
        base_oid: "b1".to_string(),
        new_oid: "n".to_string(),
        ..ReplaceFile::default()
    }
    .into();
    let cover = Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(tree_root(HOME)),
        edition: None,
    };
    let book = CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(command.to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    };
    let stamped = gate.stamp(&runner, book);
    gate.owns(&runner, &stamped.cover.expect("still addressed"))
}

/// With nothing narrowed, a distill run's runner may replace its target on the home library.
#[tokio::test]
async fn an_enabled_entry_lets_the_runner_replace_its_target() {
    let api = fixture(vec!["calm-quiet-heron"]).api;
    assert!(replace_is_owned(footprint_enqueued(&api).await).await);
}

/// A narrowing recorded through the RPC leaves the entry out of a run enqueued after it, and the gate refuses the runner's replace on the home library.
#[tokio::test]
async fn a_narrowed_entry_is_refused_to_a_run_enqueued_after() {
    let api = fixture(vec!["calm-quiet-heron"]).api;
    api.update_home_write(v1::UpdateHomeWriteRequest {
        entry: "distill-target".to_string(),
        disabled: true,
        request_id: REQUEST.to_string(),
    })
    .await
    .unwrap();
    assert!(!replace_is_owned(footprint_enqueued(&api).await).await);
}
