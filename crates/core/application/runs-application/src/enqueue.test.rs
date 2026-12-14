//! The run's enqueue, which mints no credential (owner ruling s4-Q3).

use std::sync::Arc;

use angzarr_embedded::Payload;
use run_ports::Edge;

use crate::fakes::{command_book, uuid, KernelEdge, SESSION_ME};
use crate::{
    footprint_for, CredentialEvidence, DistillTarget, EnqueueError, EnqueueRequest, Enqueuer,
    Evidence, FootprintEvidence,
};

fn request() -> EnqueueRequest {
    EnqueueRequest {
        session: SESSION_ME.to_string(),
        incarnation: 1,
        mode: runs::RunMode::Interactive,
        evidence: Evidence::passing("claude-code"),
        grant: None,
        spec: None,
        owner: None,
        harp: String::new(),
        footprint: Box::default(),
        open_incarnation: None,
        location: None,
    }
}

fn session_cover() -> angzarr_embedded::v1::Cover {
    angzarr_embedded::v1::Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(uuid(SESSION_ME)),
        edition: None,
    }
}

async fn minted(edge: &KernelEdge) {
    edge.handle(command_book(
        session_cover(),
        sessions::MintSession {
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
        },
    ))
    .await
    .unwrap();
}

/// Enqueuing a run journals one RunEnqueued (session, incarnation, mode) and mints no credential;
/// enqueuing the same run again is refused and journals nothing more.
#[tokio::test]
async fn the_enqueue_journals_the_run_once_and_no_credential() {
    let edge = Arc::new(KernelEdge::new());
    minted(&edge).await;
    let enqueuer = Enqueuer::new(Arc::clone(&edge));
    let enqueued = enqueuer.enqueue(request()).await.unwrap();
    assert_eq!(enqueued.run, runs::run_root(SESSION_ME, 1));
    let repeat = enqueuer.enqueue(request()).await;
    assert!(repeat.is_err(), "runs-already-enqueued");
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(enqueued.run.clone()),
        edition: None,
    };
    let pages = edge.pages(&cover).await;
    let [page] = pages.as_slice() else {
        panic!("one page: {pages:?}");
    };
    let Some(angzarr_embedded::v1::event_page::Body::Event(any)) = &page.body else {
        panic!("an event: {page:?}");
    };
    let Ok(runs::RunEvent::RunEnqueued(event)) = runs::RunEvent::from_any(any) else {
        panic!("a RunEnqueued: {any:?}");
    };
    assert_eq!(
        (event.session.as_str(), event.incarnation, event.mode),
        (SESSION_ME, 1, request().mode)
    );
}

/// The launch evidence reaches the run's decision, and the run's refusal comes back whole with
/// every refusal in check order and nothing journaled.
#[tokio::test]
async fn the_evidence_reaches_the_runs_decision_and_its_refusal_comes_back_whole() {
    let edge = Arc::new(KernelEdge::new());
    let enqueuer = Enqueuer::new(Arc::clone(&edge));
    let request = EnqueueRequest {
        mode: runs::RunMode::OneShot,
        evidence: Evidence {
            prompt_given: false,
            credential: Some(CredentialEvidence {
                accepted_variables: vec!["ANTHROPIC_API_KEY".to_string()],
                ..CredentialEvidence::default()
            }),
            ..Evidence::passing("claude-code")
        },
        ..request()
    };
    let refused = enqueuer.enqueue(request).await.unwrap_err();
    assert_eq!(
        refused,
        EnqueueError::Refused(runs::RunRejection::LaunchRefused {
            refusals: vec![
                runs::RunRejection::NoPrompt,
                runs::RunRejection::NoCredential {
                    engine: "claude-code".to_string(),
                    variables: "ANTHROPIC_API_KEY".to_string(),
                },
            ],
            fatal_findings: 0,
            findings: Vec::new(),
        })
    );
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(SESSION_ME, 1)),
        edition: None,
    };
    assert!(
        edge.pages(&cover).await.is_empty(),
        "a refusal journals nothing"
    );
}

/// Untrusted project settings in the evidence are refused by the run, naming their paths.
#[tokio::test]
async fn the_untrusted_settings_reach_the_runs_decision() {
    let edge = Arc::new(KernelEdge::new());
    let enqueuer = Enqueuer::new(Arc::clone(&edge));
    let request = EnqueueRequest {
        mode: runs::RunMode::OneShot,
        evidence: Evidence {
            untrusted_settings: vec!["engines.claude-code.command".to_string()],
            ..Evidence::passing("claude-code")
        },
        ..request()
    };
    let refused = enqueuer.enqueue(request).await.unwrap_err();
    assert_eq!(
        refused,
        EnqueueError::Refused(runs::RunRejection::UntrustedProjectSettings {
            paths: "engines.claude-code.command".to_string(),
        })
    );
}

/// The run's decision needs no session, so an enqueue succeeds before a name is claimed or the
/// session minted.
#[tokio::test]
async fn a_run_is_enqueued_before_its_session_is_minted() {
    let edge = Arc::new(KernelEdge::new());
    let enqueuer = Enqueuer::new(Arc::clone(&edge));
    let enqueued = enqueuer.enqueue(request()).await.unwrap();
    assert_eq!(enqueued.run, runs::run_root(SESSION_ME, 1));
}

/// The grant a run is enqueued with (MCP servers, permissions) is journaled on its RunEnqueued
/// event.
#[tokio::test]
async fn the_enqueue_journals_what_the_run_was_given() {
    let edge = Arc::new(KernelEdge::new());
    minted(&edge).await;
    let enqueuer = Enqueuer::new(Arc::clone(&edge));
    let grant = runs::Grant {
        mcp_servers: vec!["ctxloom".to_string(), "review-tools".to_string()],
        permissions: r#"{"defaultMode":"plan"}"#.to_string(),
        // A caller's own footprint is never kept.
        footprint: Some(runs::Footprint {
            trees: vec![runs::TreeGrant {
                tree: "users/me/library".to_string(),
                paths: vec!["content/".to_string()],
                access: runs::GrantAccess::Write,
                ops: vec![runs::GrantOp::ReplaceFile],
                etag_required: false,
                max_changes: 0,
                origin: "forged".to_string(),
            }],
        }),
        ..Default::default()
    };
    let enqueued = enqueuer
        .enqueue(EnqueueRequest {
            grant: Some(grant.clone()),
            ..request()
        })
        .await
        .unwrap();
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(enqueued.run.clone()),
        edition: None,
    };
    let pages = edge.events(&cover, 0).await.unwrap();
    let journaled = pages.iter().find_map(|page| match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
            match runs::RunEvent::from_any(any) {
                Ok(runs::RunEvent::RunEnqueued(enqueued)) => Some(enqueued.grant),
                _ => None,
            }
        }
        _ => None,
    });
    // What the caller named is journaled, its footprint stamped by the
    // daemon: the default one, whatever the caller put in its own.
    let stamped = runs::Grant {
        footprint: Some(footprint_for(&FootprintEvidence::default(), &[])),
        ..grant
    };
    assert_eq!(journaled, Some(Some(stamped)));
}

/// Fatal findings in the evidence come back in the refusal beside their count, as the hand-off pre-
/// check holds them.
#[tokio::test]
async fn the_fatal_findings_of_the_evidence_come_back_in_the_refusal() {
    let edge = Arc::new(KernelEdge::new());
    let enqueuer = Enqueuer::new(Arc::clone(&edge));
    let request = EnqueueRequest {
        evidence: Evidence {
            fatal_findings: 1,
            fatal: vec![runs::LaunchFinding {
                text: "failed to load bundle".to_string(),
                remedy: "run `ctxloom deps pull`".to_string(),
                finding: Default::default(),
            }],
            ..Evidence::passing("claude-code")
        },
        ..request()
    };
    let refused = enqueuer.enqueue(request).await.unwrap_err();
    assert_eq!(
        refused,
        EnqueueError::Refused(runs::RunRejection::LaunchRefused {
            refusals: Vec::new(),
            fatal_findings: 1,
            findings: vec![runs::LaunchFinding {
                text: "failed to load bundle".to_string(),
                remedy: "run `ctxloom deps pull`".to_string(),
                finding: Default::default(),
            }],
        })
    );
}

/// An enqueue carries the session's owner and its own name from its caller, and the run's journal
/// holds them: what the turn-end events are stamped from.
#[tokio::test]
async fn the_enqueue_journals_the_sessions_owner_and_its_own_name() {
    let edge = Arc::new(KernelEdge::new());
    minted(&edge).await;
    let owner = runs::Requester {
        project_id: "calm-otter".to_string(),
        session: "owner-session".to_string(),
    };
    Enqueuer::new(Arc::clone(&edge))
        .enqueue(EnqueueRequest {
            owner: Some(owner.clone()),
            harp: "amber-swift-owl".to_string(),
            open_incarnation: None,
            ..request()
        })
        .await
        .unwrap();
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(SESSION_ME, 1)),
        edition: None,
    };
    let pages = edge.events(&cover, 0).await.unwrap();
    let enqueued = pages
        .iter()
        .find_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                match runs::RunEvent::from_any(any) {
                    Ok(runs::RunEvent::RunEnqueued(enqueued)) => Some(enqueued),
                    _ => None,
                }
            }
            _ => None,
        })
        .expect("the run is enqueued");
    assert_eq!(enqueued.owner, Some(owner));
    assert_eq!(enqueued.harp, "amber-swift-owl");
}

/// The footprint journaled on a run's enqueue.
async fn footprint_of(edge: &KernelEdge, run: &angzarr_embedded::v1::Uuid) -> runs::Footprint {
    let cover = angzarr_embedded::v1::Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let pages = edge.events(&cover, 0).await.unwrap();
    pages
        .iter()
        .find_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                match runs::RunEvent::from_any(any) {
                    Ok(runs::RunEvent::RunEnqueued(enqueued)) => enqueued.grant,
                    _ => None,
                }
            }
            _ => None,
        })
        .and_then(|grant| grant.footprint)
        .expect("a footprint")
}

fn distilling() -> FootprintEvidence {
    FootprintEvidence {
        distill: Some(DistillTarget {
            tree: "users/me/library".to_string(),
            path: "content/bundles/v2/notes.md".to_string(),
            base_oid: "b1".to_string(),
        }),
        ..FootprintEvidence::default()
    }
}

/// Every enqueue stamps the footprint its evidence resolves to, even for a run with no grant of its own, and a footprint a caller put in its grant is replaced by it.
#[tokio::test]
async fn the_enqueue_stamps_the_footprint_from_its_evidence() {
    let edge = Arc::new(KernelEdge::new());
    minted(&edge).await;
    let enqueued = Enqueuer::new(Arc::clone(&edge))
        .enqueue(EnqueueRequest {
            footprint: Box::new(distilling()),
            ..request()
        })
        .await
        .unwrap();
    let footprint = footprint_of(&edge, &enqueued.run).await;
    assert_eq!(footprint, footprint_for(&distilling(), &[]));
    assert!(footprint
        .trees
        .iter()
        .any(|g| g.origin == "predefined:distill-target"));
}

/// An entry the user disabled is left out of the footprint of every run enqueued after.
#[tokio::test]
async fn a_disabled_home_write_is_left_out_of_the_footprint() {
    let edge = Arc::new(KernelEdge::new());
    minted(&edge).await;
    edge.handle(crate::fakes::fact_book(
        angzarr_embedded::v1::Cover {
            aggregate: user_settings::SETTINGS_DOMAIN.to_string(),
            root: Some(user_settings::settings_root()),
            edition: None,
        },
        user_settings::RecordHomeWriteNarrowed {
            entry: "distill-target".to_string(),
            disabled: true,
        },
        "home-write:distill-target:true:1",
    ))
    .await
    .unwrap();
    let enqueued = Enqueuer::new(Arc::clone(&edge))
        .enqueue(EnqueueRequest {
            footprint: Box::new(distilling()),
            ..request()
        })
        .await
        .unwrap();
    let footprint = footprint_of(&edge, &enqueued.run).await;
    assert!(footprint
        .trees
        .iter()
        .all(|g| g.access != runs::GrantAccess::Write));
}

/// A distill run's own purpose, recorded on its spec, is the evidence its one predefined home write resolves from.
#[tokio::test]
async fn a_distill_purpose_on_the_spec_resolves_the_predefined_write() {
    let edge = Arc::new(KernelEdge::new());
    minted(&edge).await;
    let spec = runs::LaunchSpec {
        distill: Some(runs::DistillPurpose {
            tree: "users/me/library".to_string(),
            path: "content/bundles/v2/notes.md".to_string(),
            base_oid: "b1".to_string(),
            ..runs::DistillPurpose::default()
        }),
        ..runs::LaunchSpec::default()
    };
    let enqueued = Enqueuer::new(Arc::clone(&edge))
        .enqueue(EnqueueRequest {
            spec: Some(spec),
            ..request()
        })
        .await
        .unwrap();
    assert_eq!(
        footprint_of(&edge, &enqueued.run).await,
        footprint_for(&distilling(), &[])
    );
}

/// The shared read of the user's narrowing: none disabled until one is recorded, then exactly that entry, and a widening takes it out again.
#[tokio::test]
async fn disabled_home_writes_folds_the_settings_stream() {
    let edge = Arc::new(KernelEdge::new());
    minted(&edge).await;
    assert!(crate::disabled_home_writes(&*edge).await.is_empty());
    for (disabled, key) in [
        (true, "home-write:distill-target:true:1"),
        (false, "home-write:distill-target:false:2"),
    ] {
        edge.handle(crate::fakes::fact_book(
            angzarr_embedded::v1::Cover {
                aggregate: user_settings::SETTINGS_DOMAIN.to_string(),
                root: Some(user_settings::settings_root()),
                edition: None,
            },
            user_settings::RecordHomeWriteNarrowed {
                entry: "distill-target".to_string(),
                disabled,
            },
            key,
        ))
        .await
        .unwrap();
        let held = crate::disabled_home_writes(&*edge).await;
        let expected: Vec<String> = if disabled {
            vec!["distill-target".to_string()]
        } else {
            Vec::new()
        };
        assert_eq!(held, expected);
    }
}
