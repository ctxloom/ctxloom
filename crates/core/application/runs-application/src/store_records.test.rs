//! The run records read from the store: a run's record is folded from its
//! own stream and its session's, through the real aggregates; an attach key's
//! issue is the `RecordRunCredential` fact, keyed so a second is a DUPLICATE.

use std::sync::Arc;

use angzarr_embedded::v1::Cover;
use run_ports::{Edge, Token, TokenDigest};

use super::StoreRunRecords;
use crate::fakes::{command_book, uuid, KernelEdge};
use crate::{credential_book, Issued, RunRecords};

const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";
const UNKNOWN_RUN: &str = "5f0c7a52-9999-5999-8999-000000000009";

fn run_text() -> String {
    let root = runs::run_root(SESSION, 1);
    uuid::Uuid::from_slice(&root.value).unwrap().to_string()
}

fn digest(byte: u8) -> TokenDigest {
    Token::from_bytes([byte; 32]).digest()
}

fn run_cover() -> Cover {
    Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(SESSION, 1)),
        edition: None,
    }
}

/// A child session minted at depth 1 with its first run enqueued by the
/// launcher of `/opt/ctx/ctxloom`.
async fn launched() -> Arc<KernelEdge> {
    let edge = Arc::new(KernelEdge::new());
    let session_cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(uuid(SESSION)),
        edition: None,
    };
    edge.handle(command_book(
        session_cover,
        sessions::MintSession {
            harp: "kid".to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work".to_string(),
            output_dir: "/out/kid".to_string(),
            engine: "claude-code".to_string(),
            origin: sessions::Origin::Agent,
            started_at: None,
            depth: 1,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        },
    ))
    .await
    .unwrap();
    edge.handle(command_book(
        run_cover(),
        runs::EnqueueRun {
            session: SESSION.to_string(),
            incarnation: 1,
            mode: runs::RunMode::Structured,
            prompt_given: true,
            engine: "claude-code".to_string(),
            drivable_engines: vec!["claude-code".to_string()],
            credential: runs::CredentialEvidence {
                file_only: false,
                builtin_variables: Vec::new(),
                accepted_variables: Vec::new(),
                accepted_set: false,
            },
            fatal_findings: 0,
            fatal: Vec::new(),
            grant: None,
            untrusted_settings: Vec::new(),
            spec: Some(runs::LaunchSpec {
                client_program: runs::ClientProgram {
                    name: "ctxloom".to_string(),
                    directory: "/opt/ctx".to_string(),
                },
                ..Default::default()
            }),
            session_runtime: String::new(),
        },
    ))
    .await
    .unwrap();
    edge
}

/// [`launched`], its runner's bootstrap token's digest recorded.
async fn bootstrapped() -> Arc<KernelEdge> {
    let edge = launched().await;
    edge.handle(credential_book(
        &runs::run_root(SESSION, 1),
        runs::CredentialKind::Bootstrap,
        digest(7).as_bytes(),
    ))
    .await
    .unwrap();
    edge
}

// A run's record is what its streams hold: whom it speaks for (its run,
// session, incarnation, harp, depth and project), the program that launched
// it and its bootstrap digest; no attach key until one is issued.
#[tokio::test]
async fn a_runs_record_is_folded_from_its_run_and_its_session() {
    let records = StoreRunRecords::new(bootstrapped().await);
    let record = records.record(&run_text()).await.expect("a record");
    let identity = &record.facts.identity;
    assert_eq!(identity.run, runs::run_root(SESSION, 1));
    assert_eq!(identity.session, uuid(SESSION));
    assert_eq!(
        (identity.incarnation, identity.harp.as_str(), identity.depth),
        (1, "kid", 1)
    );
    assert_eq!(record.facts.project_id, "calm-otter");
    assert_eq!(
        (
            record.facts.client_program.name.as_str(),
            record.facts.client_program.directory.as_str()
        ),
        ("ctxloom", "/opt/ctx")
    );
    assert_eq!(record.bootstrap, digest(7));
    assert_eq!(record.attach, None);
}

// Until the launch records a grant for the runner, its record grants it
// nothing beyond the commands every run may send: no delegation, no fact.
#[tokio::test]
async fn a_runs_record_grants_no_delegation_and_no_fact() {
    let records = StoreRunRecords::new(bootstrapped().await);
    let record = records.record(&run_text()).await.expect("a record");
    assert_eq!(record.delegation_limit, 0);
    assert!(record.fact_urls.is_empty());
}

// There is nothing to admit for a run the store does not hold, one whose
// runner was never given a bootstrap token, one that ended, or a name that
// is no UUID.
#[tokio::test]
async fn no_record_for_a_run_with_no_runner_to_admit() {
    let unknown = StoreRunRecords::new(bootstrapped().await);
    assert_eq!(unknown.record(UNKNOWN_RUN).await, None, "unknown");
    assert_eq!(unknown.record("not-a-uuid").await, None, "no uuid");

    let unbooted = StoreRunRecords::new(launched().await);
    assert_eq!(unbooted.record(&run_text()).await, None, "no bootstrap");

    let edge = bootstrapped().await;
    edge.handle(crate::fakes::fact_book(
        run_cover(),
        runs::RecordRunExited {
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:fixture",
    ))
    .await
    .unwrap();
    let ended = StoreRunRecords::new(edge);
    assert_eq!(ended.record(&run_text()).await, None, "ended");
}

// The contract every run records meet: the first issue records the attach
// key's digest on the run's stream, and every later one answers Already and
// changes nothing, as does an issue for a run the store does not hold.
#[tokio::test]
async fn the_store_issues_a_key_once_and_answers_already_after() {
    let records = StoreRunRecords::new(bootstrapped().await);
    let run = run_text();
    assert_eq!(records.issue(&run, digest(1)).await, Issued::Recorded);
    assert_eq!(records.issue(&run, digest(2)).await, Issued::Already);
    let record = records.record(&run).await.expect("a record");
    assert_eq!(record.attach, Some(digest(1)));
    assert_eq!(records.issue(UNKNOWN_RUN, digest(3)).await, Issued::Already);
    assert_eq!(
        records.issue("not-a-uuid", digest(3)).await,
        Issued::Already
    );
}

// Two exchanges in flight issue one key: the store's key makes the second a
// DUPLICATE, whichever digest it carried.
#[tokio::test]
async fn two_issues_in_flight_record_one_key() {
    let records = StoreRunRecords::new(bootstrapped().await);
    let run = run_text();
    let (first, second) = tokio::join!(
        records.issue(&run, digest(1)),
        records.issue(&run, digest(2))
    );
    let recorded = [first, second]
        .iter()
        .filter(|issued| **issued == Issued::Recorded)
        .count();
    assert_eq!(recorded, 1);
}
