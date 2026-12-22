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
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(SESSION, 1)),
        edition: None,
    }
}

/// A child session minted at depth 1 with its first run enqueued by the
/// launcher of `/opt/ctx/ctxloom`.
async fn launched() -> Arc<KernelEdge> {
    launched_faced(None).await
}

/// [`launched`], its run enqueued with `face`.
async fn launched_faced(face: Option<runs::Face>) -> Arc<KernelEdge> {
    launched_with(face, None).await
}

/// [`launched_faced`], its run enqueued with `grant`.
async fn launched_with(face: Option<runs::Face>, grant: Option<runs::Grant>) -> Arc<KernelEdge> {
    launched_for(face, grant, None).await
}

/// [`launched_with`], the run enqueued for `distill`.
async fn launched_for(
    face: Option<runs::Face>,
    grant: Option<runs::Grant>,
    distill: Option<runs::DistillPurpose>,
) -> Arc<KernelEdge> {
    launched_as(face, grant, distill, None).await
}

/// [`launched_for`], the session minted by its owner's admission with a launch
/// that granted it `session_grant` (none: minted with no launch of its own).
async fn launched_as(
    face: Option<runs::Face>,
    grant: Option<runs::Grant>,
    distill: Option<runs::DistillPurpose>,
    session_grant: Option<sessions::Grant>,
) -> Arc<KernelEdge> {
    let edge = Arc::new(KernelEdge::new());
    let session_cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(uuid(SESSION)),
        edition: None,
    };
    if let Some(session_grant) = session_grant {
        edge.handle(command_book(
            session_cover.clone(),
            sessions::MintChild {
                harp: "kid".to_string(),
                project_id: "calm-otter".to_string(),
                project_dir: "/work".to_string(),
                output_dir: "/out/kid".to_string(),
                depth: 1,
                owner: None,
                runtime: String::new(),
                workspace: String::new(),
                session: SESSION.to_string(),
                launch: Some(sessions::AgentLaunch {
                    harp: "kid".to_string(),
                    engine: "claude-code".to_string(),
                    grant: Some(session_grant),
                    ..Default::default()
                }),
            },
        ))
        .await
        .unwrap();
    } else {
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
    }
    edge.handle(command_book(
        run_cover(),
        runs::EnqueueRun {
            face,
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
            grant,
            untrusted_settings: Vec::new(),
            spec: Some(runs::LaunchSpec {
                client_program: runs::ClientProgram {
                    name: "ctxloom".to_string(),
                    directory: "/opt/ctx".to_string(),
                },
                distill,
                ..Default::default()
            }),
            session_runtime: String::new(),
            harp: String::new(),
            owner: None,
            open_incarnation: None,
            location: None,
        },
    ))
    .await
    .unwrap();
    edge
}

/// [`launched`], its runner's bootstrap token's digest recorded.
async fn bootstrapped() -> Arc<KernelEdge> {
    bootstrapped_faced(None).await
}

async fn bootstrapped_faced(face: Option<runs::Face>) -> Arc<KernelEdge> {
    let edge = launched_faced(face).await;
    edge.record(credential_book(
        &runs::run_root(SESSION, 1),
        runs::CredentialKind::Bootstrap,
        digest(7).as_bytes(),
    ))
    .await
    .unwrap();
    edge
}

/// A run's record is folded from its own stream and its session's: whom it speaks for and its
/// bootstrap digest, with no attach key until one is issued.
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
    assert_eq!(record.bootstrap, digest(7));
    assert_eq!(record.attach, None);
}

/// A session whose launch recorded no grant gives its runner no delegation and no fact types, so
/// the default fails closed.
#[tokio::test]
async fn a_run_of_a_session_with_no_recorded_grant_is_granted_nothing() {
    let records = StoreRunRecords::new(bootstrapped().await);
    let record = records.record(&run_text()).await.expect("a record");
    assert_eq!(record.delegation_limit, 0);
    assert!(record.fact_urls.is_empty());
}

/// [`bootstrapped`], the session minted with a launch that recorded `grant`.
async fn granted(grant: sessions::Grant) -> Arc<KernelEdge> {
    let edge = launched_as(None, None, None, Some(grant)).await;
    edge.record(credential_book(
        &runs::run_root(SESSION, 1),
        runs::CredentialKind::Bootstrap,
        digest(7).as_bytes(),
    ))
    .await
    .unwrap();
    edge
}

/// The grant a session's launch recorded becomes the run's delegation limit and lets its runner
/// write the runner facts.
#[tokio::test]
async fn a_runs_record_carries_the_grant_its_sessions_launch_recorded() {
    let grant = sessions::Grant {
        delegation_limit: 3,
        native_denied: Vec::new(),
    };
    let records = StoreRunRecords::new(granted(grant).await);
    let record = records.record(&run_text()).await.expect("a record");
    assert_eq!(record.delegation_limit, 3);
    assert_eq!(record.fact_urls, crate::runner_fact_urls());
    for written in [
        crate::message_url::<runs::RecordRunnerStarted>(),
        crate::message_url::<runs::RecordTurnFed>(),
        crate::message_url::<sessions::BindEngineSession>(),
    ] {
        assert!(record.fact_urls.contains(&written), "{written}");
    }
}

/// A grant of zero delegation still admits the runner's facts but allows no child launch.
#[tokio::test]
async fn a_grant_of_no_delegation_admits_the_runners_facts_and_no_child() {
    let grant = sessions::Grant {
        delegation_limit: 0,
        native_denied: Vec::new(),
    };
    let records = StoreRunRecords::new(granted(grant).await);
    let record = records.record(&run_text()).await.expect("a record");
    assert_eq!(record.delegation_limit, 0);
    assert!(!record.fact_urls.is_empty());
}

/// No record is answered for an unknown run, a non-UUID name, a run never given a bootstrap token,
/// or one that has ended.
#[tokio::test]
async fn no_record_for_a_run_with_no_runner_to_admit() {
    let unknown = StoreRunRecords::new(bootstrapped().await);
    assert_eq!(unknown.record(UNKNOWN_RUN).await, None, "unknown");
    assert_eq!(unknown.record("not-a-uuid").await, None, "no uuid");

    let unbooted = StoreRunRecords::new(launched().await);
    assert_eq!(unbooted.record(&run_text()).await, None, "no bootstrap");

    let edge = bootstrapped().await;
    edge.record(crate::fakes::fact_book(
        run_cover(),
        runs::RecordRunExited {
            detail: String::new(),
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

/// The first attach-key issue records its digest; every later issue, and any for an unknown or
/// malformed run, answers Already and changes nothing.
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

/// Two concurrent attach exchanges record exactly one key, because the store's key makes the second
/// a DUPLICATE.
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

/// The fact types a granted runner may write are every runner fact plus the fed and refused
/// records, the observation of an interrupt it took, the clear's records, the engine's clear and the grant of the outage warning, so a new runner fact cannot be missed.
#[test]
fn the_runners_facts_are_every_runner_fact_its_fed_record_and_its_clear() {
    let mut expected: Vec<String> = crate::RunnerFact::samples()
        .iter()
        .map(crate::RunnerFact::type_url)
        .collect();
    expected.push(crate::message_url::<runs::RecordTurnFed>());
    expected.push(crate::message_url::<runs::RecordFeedRefused>());
    expected.push(crate::message_url::<runs::RecordInterruptObserved>());
    expected.push(crate::message_url::<runs::RecordClearFed>());
    expected.push(crate::message_url::<sessions::RecordClearHanded>());
    expected.push(crate::message_url::<runs::RecordConversationCleared>());
    expected.push(crate::message_url::<runs::RecordOutageWarnGranted>());
    expected.push(crate::message_url::<runs::RecordOutageWarnWithdrawn>());
    let mut urls = crate::runner_fact_urls();
    expected.sort();
    urls.sort();
    assert_eq!(urls, expected);
}

/// A terminal run with no grant (a primary's) may still record that it fed a turn or that its engine refused one, and nothing else; a driven run with none records nothing.
#[tokio::test]
async fn a_terminal_run_with_no_grant_may_record_only_its_fed_turns() {
    let terminal = StoreRunRecords::new(bootstrapped_faced(Some(runs::Face::Terminal)).await);
    let record = terminal.record(&run_text()).await.expect("a record");
    assert_eq!(
        record.fact_urls,
        vec![
            crate::message_url::<runs::RecordTurnFed>(),
            crate::message_url::<runs::RecordFeedRefused>()
        ]
    );
    let driven = StoreRunRecords::new(bootstrapped_faced(Some(runs::Face::Driven)).await);
    let record = driven.record(&run_text()).await.expect("a record");
    assert!(record.fact_urls.is_empty());
}

fn footprint() -> runs::Footprint {
    runs::Footprint {
        trees: vec![runs::TreeGrant {
            tree: "projects/calm-otter/checkouts/kid/library".to_string(),
            paths: vec!["content/".to_string()],
            access: runs::GrantAccess::Write,
            ops: vec![runs::GrantOp::ReplaceFile],
            etag_required: false,
            max_changes: 0,
            origin: "default".to_string(),
        }],
    }
}

/// The footprint a run was enqueued with is the record's, and a run enqueued without one has none.
#[tokio::test]
async fn a_runs_record_carries_the_footprint_its_enqueue_recorded() {
    let granted = runs::Grant {
        mcp_servers: Vec::new(),
        permissions: String::new(),
        footprint: Some(footprint()),
        ..Default::default()
    };
    let edge = launched_with(None, Some(granted)).await;
    edge.record(credential_book(
        &runs::run_root(SESSION, 1),
        runs::CredentialKind::Bootstrap,
        digest(7).as_bytes(),
    ))
    .await
    .unwrap();
    let record = StoreRunRecords::new(edge)
        .record(&run_text())
        .await
        .unwrap();
    assert_eq!(record.footprint, Some(footprint()));
    let plain = StoreRunRecords::new(bootstrapped().await);
    assert_eq!(plain.record(&run_text()).await.unwrap().footprint, None);
}

/// A grant ask the user answers allow widens the footprint the next read of the record holds; one answered deny does not.
#[tokio::test]
async fn an_answered_grant_ask_widens_the_record_and_a_denied_one_does_not() {
    let edge = bootstrapped().await;
    let ask = |id: &str| runs::RequestGrant {
        request_id: id.to_string(),
        grant: runs::GrantRequest {
            want: footprint().trees[0].clone(),
            reason: "to write".to_string(),
        },
        engine: "claude-code".to_string(),
    };
    let answer = |id: &str, option: &str| runs::AnswerRunAsk {
        request_id: id.to_string(),
        option: option.to_string(),
        message: String::new(),
    };
    for (id, option) in [("g1", "allow-once"), ("g2", "deny")] {
        edge.handle(command_book(run_cover(), ask(id)))
            .await
            .unwrap();
        edge.handle(command_book(run_cover(), answer(id, option)))
            .await
            .unwrap();
    }
    let record = StoreRunRecords::new(edge)
        .record(&run_text())
        .await
        .unwrap();
    let trees = record.footprint.expect("extended").trees;
    assert_eq!(trees.len(), 1, "only the allowed ask extends");
    assert_eq!(trees[0].origin, "ask:g1");
}

fn bootstrapped_grant(grant: runs::Grant) -> impl std::future::Future<Output = Arc<KernelEdge>> {
    bootstrapped_for(Some(grant), None)
}

async fn bootstrapped_for(
    grant: Option<runs::Grant>,
    distill: Option<runs::DistillPurpose>,
) -> Arc<KernelEdge> {
    let edge = launched_for(None, grant, distill).await;
    edge.record(credential_book(
        &runs::run_root(SESSION, 1),
        runs::CredentialKind::Bootstrap,
        digest(7).as_bytes(),
    ))
    .await
    .unwrap();
    edge
}

fn footprinted(footprint: runs::Footprint) -> runs::Grant {
    runs::Grant {
        mcp_servers: Vec::new(),
        permissions: String::new(),
        footprint: Some(footprint),
        ..Default::default()
    }
}

/// A run's record lists no library fact, whatever its footprint: the step's record, its failure and the tree's observation are the daemon's and the station's. Writing a tree gives a run the commands its footprint judges and nothing that binds it to an intent.
#[tokio::test]
async fn a_run_with_a_write_grant_is_listed_no_library_fact() {
    let library = [
        crate::message_url::<library_tree::RecordStepDone>(),
        crate::message_url::<library_tree::RecordStepFailed>(),
        crate::message_url::<library_tree::RecordTreeListed>(),
    ];
    let mut reads = footprint();
    reads.trees[0].access = runs::GrantAccess::Read;
    for edge in [
        bootstrapped_grant(footprinted(footprint())).await,
        bootstrapped_grant(footprinted(reads)).await,
        bootstrapped().await,
    ] {
        let urls = StoreRunRecords::new(edge)
            .record(&run_text())
            .await
            .unwrap()
            .fact_urls;
        assert!(urls.iter().all(|url| !library.contains(url)), "{urls:?}");
    }
    let writes = StoreRunRecords::new(bootstrapped_grant(footprinted(footprint())).await);
    assert!(writes
        .record(&run_text())
        .await
        .unwrap()
        .fact_urls
        .is_empty());
}

/// A distill run may record what its write came to, whatever else its grant says; no other run may.
#[tokio::test]
async fn a_distill_run_may_record_its_distill_written_and_no_other_run_may() {
    let written = crate::message_url::<runs::RecordDistillWritten>();
    let purpose = runs::DistillPurpose {
        reference: "frag".to_string(),
        kind: "fragment".to_string(),
        digest: "d".to_string(),
        etag: "e".to_string(),
        cwd: "/work".to_string(),
        tree: "users/me/library".to_string(),
        path: "content/a.md".to_string(),
        base_oid: "b".to_string(),
    };
    let distilling = StoreRunRecords::new(bootstrapped_for(None, Some(purpose)).await);
    assert!(distilling
        .record(&run_text())
        .await
        .unwrap()
        .fact_urls
        .contains(&written));
    let plain = StoreRunRecords::new(bootstrapped_grant(footprinted(footprint())).await);
    assert!(!plain
        .record(&run_text())
        .await
        .unwrap()
        .fact_urls
        .contains(&written));
}
