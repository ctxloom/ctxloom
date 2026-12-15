//! The runner processes of the daemon's hosted children: the bootstrap token
//! is recorded on the run before the runner is spawned.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::{CommandBook, EventPage, ReferenceBook};
use angzarr_embedded::{Answered, Failure, Rejected, StoreError};
use daemon_api_grpc::Registry;
use run_application::{Owed, Spawn};
use run_ports::{
    Arrival, ChildError, ChildSpec, Edge, Launch, LaunchKind, PublicCert, Stdio, Token,
    TokenSource, TurnCommand, Unserved,
};

use super::{DaemonReach, ProcessHosts, SpawnRunners};
use crate::fixtures;

const RUN: &str = "5f0c1d2e-3a4b-4c5d-8e6f-708192a3b4c5";
const SESSION: &str = "7b1f3a52-0c9e-4d0a-9a55-3f1d2c4e6a10";

/// What an edge answers a book it took.
fn applied() -> Answered {
    Answered::Accepted {
        events: None,
        delivery: angzarr_embedded::v1::DeliveryOutcome::Applied,
    }
}

/// An edge that keeps the facts it was handed, in order.
#[derive(Default)]
struct Books(Mutex<Vec<ReferenceBook>>);

impl Edge for Books {
    async fn serve(&self, _: CommandBook, _: Arrival) -> Result<Answered, Unserved> {
        Ok(applied())
    }

    async fn handle(&self, _: CommandBook) -> Result<Answered, Failure<Rejected>> {
        Ok(applied())
    }

    async fn record(&self, book: ReferenceBook) -> Result<Answered, Failure<Rejected>> {
        self.0.lock().unwrap().push(book);
        Ok(applied())
    }

    async fn events(
        &self,
        _: &angzarr_embedded::v1::Cover,
        _: u64,
    ) -> Result<Vec<EventPage>, StoreError> {
        Ok(Vec::new())
    }

    async fn head(&self, _: &angzarr_embedded::v1::Cover) -> Result<u64, StoreError> {
        Ok(0)
    }
}

struct Mints;

impl TokenSource for Mints {
    fn mint(&self) -> Token {
        Token::from_bytes([9; 32])
    }
}

fn spawner(program: &str, dir: PathBuf) -> SpawnRunners<Books> {
    SpawnRunners {
        hosts: ProcessHosts {
            registry: Arc::new(Registry::default()),
            fs: fixtures::fs(),
            program: PathBuf::from(program),
            dir,
            reach: DaemonReach {
                endpoint: "https://127.0.0.1:4242".to_string(),
                cert: PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
            },
            env: Vec::new(),
            outage: runner_core::Outage::default(),
        },
        tokens: Arc::new(Mints),
        edge: Arc::new(Books::default()),
        transcripts: |_, _| None,
    }
}

fn handoff() -> (Launch, ChildSpec) {
    let launch = Launch::new(
        LaunchKind::Child,
        "claude-code",
        Stdio::Piped,
        TurnCommand::new("/bin/claude"),
    );
    let spec = ChildSpec {
        home: "/work/home".to_string(),
        context_path: "/work/context.md".to_string(),
        env: Default::default(),
        user_home: None,
        cwd: None,
        model: String::new(),
        effort: String::new(),
        settings: Default::default(),
        resume: None,
        session_id: None,
        permissions: run_ports::ChildPermissions::Refuse,
    };
    (launch, spec)
}

/// The runner's bootstrap digest is recorded on its run before its process is spawned: a runner that cannot be spawned still leaves the digest recorded, and one book is sent.
#[tokio::test]
async fn test_bootstrap_digest_is_recorded_before_the_runner_is_spawned() {
    let root = fixtures::root();
    let spawn = spawner("/nonexistent/ctxloom", root.root().join("runners"));
    let owed = Owed {
        session: SESSION.to_string(),
        owner: None,
        harp: String::new(),
        incarnation: 1,
        engine: "claude-code".to_string(),
        open_incarnation: 1,
    };
    let result = spawn.spawn(RUN, &owed, handoff()).await;
    assert!(
        matches!(result, Err(ChildError::NotStarted { .. })),
        "{result:?}"
    );
    let books = spawn.edge.0.lock().unwrap();
    assert_eq!(books.len(), 1);
    let cover = books[0].cover.as_ref().unwrap();
    assert_eq!(cover.aggregate, runs::RUN_DOMAIN);
}
