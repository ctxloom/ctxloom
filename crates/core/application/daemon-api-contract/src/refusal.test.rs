//! A typed refusal, as the diagnostic a person is told.

use angzarr_embedded::Any;
use coded_diagnostic::Diagnostic;
use daemon_proto::v1;
use exit_code::ExitClass;

use super::{rejection_of, ApiError, ApiRefusal, ApiRejection, Rejection, RemovalRejection};

fn code_of(refusal: &Any) -> String {
    rejection_of(refusal)
        .map(|rejection| rejection.report().code().to_string())
        .unwrap_or_default()
}

/// The daemon's own refusals, each under the status its proto declares, and
/// told in this crate's words.
#[test]
fn the_daemons_own_refusals_are_told_in_its_words() {
    let hosting = ApiRefusal::of(&v1::DaemonHosting {
        runs: 2,
        harps: vec!["a".to_string(), "b".to_string()],
    });
    assert_eq!(
        hosting.code,
        <v1::DaemonHosting as daemon_proto::Refusal>::REFUSAL_STATUS
    );
    assert_eq!(
        rejection_of(&hosting.refusal),
        Some(Rejection::Api(ApiRejection::DaemonHosting {
            runs: 2,
            harps: vec!["a".to_string(), "b".to_string()],
        }))
    );
    for (refusal, code) in [
        (
            Any::from_msg(&v1::NameInvalid::default()).unwrap(),
            "daemon-api-contract-name-invalid",
        ),
        (
            Any::from_msg(&v1::SessionNotFound::default()).unwrap(),
            "daemon-api-contract-session-not-found",
        ),
        (
            Any::from_msg(&v1::TranscriptEmpty::default()).unwrap(),
            "daemon-api-contract-transcript-empty",
        ),
        (
            Any::from_msg(&v1::ProjectNotFound::default()).unwrap(),
            "daemon-api-contract-project-not-found",
        ),
        (
            Any::from_msg(&v1::ProjectUnknown::default()).unwrap(),
            "daemon-api-contract-project-unknown",
        ),
        (
            Any::from_msg(&v1::RunNotFound::default()).unwrap(),
            "daemon-api-contract-run-not-found",
        ),
        (
            Any::from_msg(&v1::SessionNotHosted::default()).unwrap(),
            "daemon-api-contract-session-not-hosted",
        ),
    ] {
        assert_eq!(code_of(&refusal), code);
    }
}

/// A registration's refusals are the projects domain's, told in its words.
#[test]
fn a_registrations_refusals_are_the_projects_domains() {
    let changed = Any::from_msg(&projects_proto::v1::ProjectIdentityMismatch {
        project: "projects/calm-quiet-heron".to_string(),
        root: "/work/calm".to_string(),
        registered_commit: "a".to_string(),
        found_commit: "b".to_string(),
    })
    .unwrap();
    assert_eq!(code_of(&changed), "projects-identity-changed");
    let invalid = Any::from_msg(&projects_proto::v1::ProjectHarpInvalid::default()).unwrap();
    assert_eq!(code_of(&invalid), "projects-harp-invalid");
}

/// A run that has ended refuses what it is asked, and the refusal is read back as the run's own
/// (an ask on an ended run reaches the asking tool as it).
#[test]
fn a_run_that_ended_refuses_as_the_runs_own() {
    let ended = Any::from_msg(&runs_proto::v1::RunIsEnded {}).unwrap();
    assert_eq!(
        rejection_of(&ended),
        Some(Rejection::Runs(runs::RunRejection::Ended))
    );
}

/// A refusal of a type no crate here knows is none of these.
#[test]
fn an_unknown_refusal_is_none() {
    let other = Any {
        type_url: "type.googleapis.com/some.Other".to_string(),
        value: Vec::new().into(),
    };
    assert_eq!(rejection_of(&other), None);
}

/// Step 10c U11: an apply's refusals, stale or unanswered, are the
/// daemon's own, carrying what they name.
#[test]
fn an_applys_refusals_are_the_daemons() {
    let stale = Any::from_msg(&v1::PlanStale {
        seen: "a1".to_string(),
        now: "b2".to_string(),
    })
    .unwrap();
    assert_eq!(
        rejection_of(&stale),
        Some(Rejection::Api(ApiRejection::PlanStale {
            seen: "a1".to_string(),
            now: "b2".to_string(),
        }))
    );
    let unanswered = Any::from_msg(&v1::NeedsUnanswered {
        need_ids: vec!["confirm".to_string()],
    })
    .unwrap();
    assert_eq!(
        rejection_of(&unanswered),
        Some(Rejection::Api(ApiRejection::NeedsUnanswered {
            needs: vec!["confirm".to_string()],
        }))
    );
}

/// A configuration's refusals are the daemon's own, told in its words.
#[test]
fn a_configurations_refusals_are_the_daemons() {
    let age = Any::from_msg(&v1::AgeInvalid {
        key: "session_purge_age".to_string(),
        value: "soon".to_string(),
    })
    .unwrap();
    assert_eq!(
        rejection_of(&age),
        Some(Rejection::Api(ApiRejection::AgeInvalid {
            key: "session_purge_age".to_string(),
            value: "soon".to_string(),
        }))
    );
    let bad_id = Any::from_msg(&v1::RequestIdInvalid {
        request_id: "r-1".to_string(),
    })
    .unwrap();
    assert_eq!(
        rejection_of(&bad_id),
        Some(Rejection::Api(ApiRejection::RequestIdInvalid {
            request_id: "r-1".to_string(),
        })),
        "a request id that is no UUID is refused under its own code, as the caller wrote it"
    );
    let bad_stream = Any::from_msg(&v1::StreamIdInvalid {
        id: "s-1".to_string(),
    })
    .unwrap();
    assert_eq!(
        rejection_of(&bad_stream),
        Some(Rejection::Api(ApiRejection::StreamIdInvalid {
            id: "s-1".to_string(),
        })),
        "a session, run or ask id that is no UUID is refused under its own code, not as a request id"
    );
    let unreadable = Any::from_msg(&v1::ConfigUnreadable {
        root: "/work/calm".to_string(),
        detail: "it does not parse".to_string(),
    })
    .unwrap();
    assert_eq!(
        rejection_of(&unreadable),
        Some(Rejection::Api(ApiRejection::ConfigUnreadable {
            root: "/work/calm".to_string(),
            detail: "it does not parse".to_string(),
        }))
    );
}

/// A project id that is no harp is the projects domain's refusal.
#[test]
fn a_project_id_that_is_no_harp_is_the_projects_domains() {
    let invalid = Any::from_msg(&projects_proto::v1::ProjectHarpInvalid {
        harp: "a/b".to_string(),
        reason: "separator".to_string(),
    })
    .unwrap();
    assert_eq!(
        rejection_of(&invalid),
        Some(Rejection::Projects(daemon_ports::report_of_pairs(
            "projects-harp-invalid",
            &[("harp", "a/b"), ("reason", "separator")]
        )))
    );
}

fn kept(plan_harp: &str) -> Any {
    Any::from_msg(&v1::RemovalRefusal {
        name: "projects/calm-otter/sessions/amber-swift-owl".to_string(),
        reason: v1::removal_refusal::Reason::Kept as i32,
        plan: Some(v1::DeleteSessionResponse {
            harp: plan_harp.to_string(),
            ..v1::DeleteSessionResponse::default()
        }),
        ..v1::RemovalRefusal::default()
    })
    .unwrap()
}

/// A refused removal names the session its plan names, else the one its
/// resource name ends with.
#[test]
fn a_refused_removal_names_its_session() {
    let removal = |harp: &str| {
        Some(Rejection::Removal(RemovalRejection::Session(
            sessions_application::Refusal::Kept {
                harp: harp.to_string(),
            },
        )))
    };
    assert_eq!(
        rejection_of(&kept("brisk-copper-moth")),
        removal("brisk-copper-moth")
    );
    assert_eq!(rejection_of(&kept("")), removal("amber-swift-owl"));
}

/// A refused request id says which id it refused, under its own code.
#[test]
fn a_refused_request_id_displays_its_code_and_the_id() {
    let refused = ApiRejection::RequestIdInvalid {
        request_id: "r-1".to_string(),
    };
    assert_eq!(refused.code(), "daemon-api-contract-request-id-invalid");
    assert_eq!(
        refused.to_string(),
        "daemon-api-contract-request-id-invalid request_id=r-1"
    );
}

/// A refused stream id says which id it refused, under its own code.
#[test]
fn a_refused_stream_id_displays_its_code_and_the_id() {
    let refused = ApiRejection::StreamIdInvalid {
        id: "s-1".to_string(),
    };
    assert_eq!(refused.code(), "daemon-api-contract-stream-id-invalid");
    assert_eq!(
        refused.to_string(),
        "daemon-api-contract-stream-id-invalid id=s-1"
    );
}

/// Each diagnostic displays as its code and its args.
#[test]
fn the_diagnostics_display_their_code_and_args() {
    let said = |d: &dyn std::fmt::Display| d.to_string();
    assert_eq!(
        said(&ApiError::Failed {
            detail: "the store".to_string()
        }),
        "daemon-api-contract-failed ext_err_txt=\"the store\""
    );
    assert_eq!(
        said(&ApiError::Refused(ApiRefusal::of(
            &v1::ProjectNotFound::default()
        ))),
        "daemon-api-contract-refused ext_err_txt=/ctxloom.v1.ProjectNotFound"
    );
    for (rejection, shown) in [
        (
            ApiRejection::NameInvalid {
                name: "x".to_string(),
                reason: "shape".to_string(),
            },
            "daemon-api-contract-name-invalid name=x reason=shape",
        ),
        (
            ApiRejection::SessionNotFound {
                name: "projects/p/sessions/s".to_string(),
            },
            "daemon-api-contract-session-not-found harp=s",
        ),
        (
            ApiRejection::ProjectNotFound {
                name: "p".to_string(),
            },
            "daemon-api-contract-project-not-found name=p",
        ),
        (
            ApiRejection::RunNotFound {
                name: "r".to_string(),
            },
            "daemon-api-contract-run-not-found name=r",
        ),
        (
            ApiRejection::ProjectUnknown {
                cwd: "/tmp".to_string(),
            },
            "daemon-api-contract-project-unknown cwd=/tmp",
        ),
        (
            ApiRejection::DaemonHosting {
                runs: 2,
                harps: vec!["a".to_string(), "b".to_string()],
            },
            "daemon-api-contract-daemon-hosting runs=2 harps=\"a, b\"",
        ),
        (
            ApiRejection::AgeInvalid {
                key: "k".to_string(),
                value: "soon".to_string(),
            },
            "daemon-api-contract-age-invalid key=k value=soon",
        ),
        (
            ApiRejection::ConfigUnreadable {
                root: "/work".to_string(),
                detail: "bad".to_string(),
            },
            "daemon-api-contract-config-unreadable root=/work ext_err_txt=bad",
        ),
        (
            ApiRejection::PlanStale {
                seen: "a1".to_string(),
                now: "b2".to_string(),
            },
            "daemon-api-contract-plan-stale seen=a1 now=b2",
        ),
        (
            ApiRejection::NeedsUnanswered {
                needs: vec!["confirm".to_string(), "dir".to_string()],
            },
            "daemon-api-contract-needs-unanswered needs=\"confirm, dir\"",
        ),
    ] {
        assert_eq!(said(&rejection), shown);
    }
    let kept = RemovalRejection::Session(sessions_application::Refusal::Kept {
        harp: "amber".to_string(),
    });
    assert_eq!(kept.code(), "sessions-application-refused-kept");
    assert_eq!(said(&kept), "sessions-application-refused-kept harp=amber");
    let keeps = RemovalRejection::KeepsSession {
        harp: "amber".to_string(),
        spared: 1,
        skipped: 2,
    };
    assert_eq!(keeps.code(), "isolation-application-keeps-session");
    assert_eq!(
        said(&keeps),
        "isolation-application-keeps-session harp=amber spared=1 skipped=2"
    );
}

/// A missing session is said by its harp, read from the resource name the
/// daemon holds it under (`SessionName`). A name that is not a session's is
/// said whole: its last segment is not a harp, and naming it as one misleads.
#[test]
fn test_a_missing_session_names_its_harp_only_when_the_name_is_a_session_name() {
    let said = |name: &str| {
        ApiRejection::SessionNotFound {
            name: name.to_string(),
        }
        .to_string()
    };
    assert_eq!(
        said("projects/p/sessions/amber-swift-owl"),
        "daemon-api-contract-session-not-found harp=amber-swift-owl"
    );
    assert_eq!(
        said("projects/p/transcripts/amber-swift-owl"),
        "daemon-api-contract-session-not-found harp=projects/p/transcripts/amber-swift-owl"
    );
}

/// Step 10a U2: a library read's refusal is the library domain's own typed
/// refusal, under its message's status, and the client maps it back by its
/// type to the same rejection (PlanRejected: what a read refuses); every
/// rejection packs.
#[test]
fn a_library_refusal_travels_as_the_domains_own_and_comes_back_by_its_type() {
    use library_tree::LibraryTreeRejection as Why;
    let read = [Why::PlanRejected {
        code: "library-application-profile-unknown".to_string(),
        args: std::collections::BTreeMap::from([("name".to_string(), "x".to_string())]),
    }];
    for rejection in read {
        let packed = crate::library_refusal(&rejection);
        assert_eq!(packed.code, precondition_status(), "{rejection:?}");
        assert_eq!(
            crate::rejection_of(&packed.refusal),
            Some(crate::Rejection::Library(rejection.clone()))
        );
    }
    for rejection in [
        Why::PlanStale {
            path: "p".to_string(),
            expected: "a".to_string(),
            found: "b".to_string(),
        },
        Why::ResourceExists {
            path: "p".to_string(),
        },
        Why::NoSuchResource {
            path: "p".to_string(),
        },
        Why::BuiltinReadOnly {
            bundle: "ctxloom".to_string(),
        },
    ] {
        let packed = crate::library_refusal(&rejection);
        assert!(
            packed.refusal.type_url.contains("ctxloom.library.v1."),
            "{packed:?}"
        );
    }
}

/// The status `library_tree::PlanRejected` declares, as the gRPC code: what
/// a read refusal of the library domain is answered under.
pub(crate) fn precondition_status() -> i32 {
    use library_tree::Refusal;
    <library_tree::PlanRejected as Refusal>::REFUSAL_STATUS
}

/// The code of the cause [`a_library_decline_is_refused_and_a_failure_failed`]
/// wraps.
fn cause_code() -> String {
    library_application::AppError::NotViewable {
        dir: String::new(),
        path: String::new(),
    }
    .code()
    .to_string()
}

/// Step 10a U2 (E5): a library read's decline is its typed refusal; an
/// adapter's failure is a failure, said in its own words (step 10b U9: its
/// code AND args, so a served import of a source that is not there names
/// it, as in process).
#[test]
fn a_library_decline_is_refused_and_a_failure_failed() {
    let declined = super::app_error(&library_application::AppError::NoBundlesDir);
    let ApiError::Refused(refused) = declined else {
        panic!("{declined:?}");
    };
    assert!(
        refused.refusal.type_url.ends_with("LibraryNoBundlesDir"),
        "{}",
        refused.refusal.type_url
    );
    let cause = library_application::AppError::NotViewable {
        dir: "nowhere".to_string(),
        path: "x".to_string(),
    };
    let failed = super::app_error(&library_application::AppError::Cause(Box::new(cause)));
    let ApiError::Diagnosed { code, args } = &failed else {
        panic!("{failed:?}");
    };
    assert_eq!(code, &cause_code());
    assert!(args.iter().any(|arg| arg.value == "nowhere"), "{args:?}");
}

/// A deps error that is no read model's decline, but declines, rides as
/// `LibraryDeclined` with its own code; one that failed is said in its own
/// words.
#[test]
fn a_deps_decline_rides_as_its_cause_and_a_failure_keeps_its_words() {
    let declined = super::deps_error(&deps_application::AppError::DefaultNeedsName);
    let ApiError::Refused(refused) = declined else {
        panic!("{declined:?}");
    };
    assert!(
        refused
            .refusal
            .type_url
            .ends_with("ctxloom.v1.LibraryDeclined"),
        "{}",
        refused.refusal.type_url
    );
    let failed = super::deps_error(&deps_application::AppError::DiscoverFailed {
        cause: coded_diagnostic::Report::new("forge-github-http").arg("status", 403u64),
    });
    // The failure's own cause rides as its code and args, flattened, so the
    // catalog says it where it is read.
    let ApiError::Diagnosed { code, args } = &failed else {
        panic!("{failed:?}");
    };
    assert_eq!(code, "deps-application-discover-failed");
    assert!(
        args.iter()
            .any(|arg| arg.name == "cause" && arg.value == "forge-github-http"),
        "{args:?}"
    );
    assert!(
        args.iter()
            .any(|arg| arg.name == "cause.status" && arg.value == "403"),
        "{args:?}"
    );
}

/// Step 10c U10: a setup use case's error is the call's, never in band: a
/// decline its typed refusal `SetupDeclined`, fatal findings
/// `SetupFatalFindings`, each its cause's own code and args; a failure said
/// in its own words. Back at the client each is its own diagnostic again,
/// at the exit its class says: 20, 21, 10.
#[test]
fn a_setup_error_is_the_calls_typed_refusal_or_failure_at_its_own_exit() {
    use exit_code::Exit;
    let cause = library_application::AppError::NotViewable {
        dir: "nowhere".to_string(),
        path: "x".to_string(),
    };
    for (exit, type_url) in [
        (Exit::REFUSED, Some("ctxloom.v1.SetupDeclined")),
        (Exit::FATAL_FINDINGS, Some("ctxloom.v1.SetupFatalFindings")),
        (Exit::FAILED, None),
    ] {
        let answered = super::setup_error(&cause, exit);
        match (&answered, type_url) {
            (ApiError::Refused(refused), Some(url)) => {
                assert!(refused.refusal.type_url.ends_with(url), "{refused:?}");
            }
            (ApiError::Diagnosed { code, args }, None) => {
                assert_eq!(code, &cause_code());
                assert!(args.iter().any(|arg| arg.value == "nowhere"), "{args:?}");
            }
            other => panic!("{exit:?}: {other:?}"),
        }
    }
}

/// The session actions' refusals cross the wire as typed messages of their
/// own and read back as the API's rejections.
#[test]
fn the_session_actions_refusals_read_back_as_the_apis() {
    let harp = "brisk-copper-moth".to_string();
    let cases = [
        (
            Any::from_msg(&v1::PrimaryIsNotHosted { harp: harp.clone() }).unwrap(),
            ApiRejection::PrimaryNotHosted { harp: harp.clone() },
        ),
        (
            Any::from_msg(&v1::SessionRunIsEnded { harp: harp.clone() }).unwrap(),
            ApiRejection::RunEnded { harp },
        ),
    ];
    for (wire, expected) in cases {
        assert_eq!(rejection_of(&wire), Some(Rejection::Api(expected)));
    }
}

/// A client version mismatch names both stamps (`unknown` for a client that
/// named none) and the client's kind in a person's word.
#[test]
fn a_client_revision_newer_names_the_package_and_the_daemons_current() {
    let wire = Any::from_msg(&v1::ClientRevisionNewer {
        package: "ctxloom.sessions.v2".to_string(),
        current: 1,
        accepts: vec![range("ctxloom.sessions", 1, 1)],
    })
    .unwrap();
    assert_eq!(
        rejection_of(&wire),
        Some(Rejection::Api(ApiRejection::ClientRevisionNewer {
            package: "ctxloom.sessions.v2".to_string(),
            current: 1,
            accepts: "ctxloom.sessions=1-1".to_string(),
        }))
    );
}

fn range(family: &str, floor: u32, current: u32) -> v1::PackageRange {
    v1::PackageRange {
        family: family.to_string(),
        floor,
        current,
    }
}

/// A request that offered nothing reads back with what it sent and what the
/// daemon accepts.
#[test]
fn a_client_revision_unoffered_names_the_offer_and_what_is_accepted() {
    let wire = Any::from_msg(&v1::ClientRevisionUnoffered {
        offered: "sessions".to_string(),
        accepts: vec![range("ctxloom", 1, 1), range("ctxloom.runs", 1, 2)],
    })
    .unwrap();
    assert_eq!(
        rejection_of(&wire),
        Some(Rejection::Api(ApiRejection::ClientRevisionUnoffered {
            offered: "sessions".to_string(),
            accepts: "ctxloom=1-1,ctxloom.runs=1-2".to_string(),
        }))
    );
}

/// A setup fatal-findings refusal reads back as the fatal-findings rejection
/// carrying its cause's own code.
#[test]
fn a_setup_fatal_findings_refusal_reads_back_as_the_fatal_findings_cause() {
    let wire = Any::from_msg(&v1::SetupFatalFindings {
        cause: Some(v1::Cause {
            code: cause_code(),
            args: Vec::new(),
        }),
    })
    .unwrap();
    match rejection_of(&wire) {
        Some(Rejection::FatalFindings(report)) => {
            assert_eq!(report.code().to_string(), cause_code());
        }
        other => panic!("{other:?}"),
    }
}

/// A draining daemon, a client of another API revision and a home that is
/// gone are each their own rejection, with their fields.
#[test]
fn the_daemons_state_refusals_read_back_with_their_fields() {
    let draining = Any::from_msg(&v1::DaemonDraining {
        version: "v1.0.0".to_string(),
        harps: vec!["a".to_string()],
    })
    .unwrap();
    assert_eq!(
        rejection_of(&draining),
        Some(Rejection::Api(ApiRejection::Draining {
            daemon: "v1.0.0".to_string(),
            harps: vec!["a".to_string()],
        }))
    );
    let revision = Any::from_msg(&v1::ClientRevisionUnliftable {
        package: "ctxloom.runs.v1".to_string(),
        floor: 2,
        accepts: vec![range("ctxloom.runs", 2, 3)],
    })
    .unwrap();
    assert_eq!(
        rejection_of(&revision),
        Some(Rejection::Api(ApiRejection::ClientRevisionUnliftable {
            package: "ctxloom.runs.v1".to_string(),
            floor: 2,
            accepts: "ctxloom.runs=2-3".to_string(),
        }))
    );
    let gone = Any::from_msg(&v1::DaemonHomeGone {
        home: "/h".to_string(),
    })
    .unwrap();
    assert_eq!(
        rejection_of(&gone),
        Some(Rejection::Api(ApiRejection::HomeGone {
            home: "/h".to_string()
        }))
    );
}

/// A home write entry the set does not hold is refused under its own code, naming the entries it does hold.
#[test]
fn an_unknown_home_write_is_refused_naming_the_known_entries() {
    let refused = Any::from_msg(&v1::UnknownHomeWrite {
        entry: "everything".to_string(),
        known: vec!["distill-target".to_string()],
    })
    .unwrap();
    let rejection = ApiRejection::UnknownHomeWrite {
        entry: "everything".to_string(),
        known: vec!["distill-target".to_string()],
    };
    assert_eq!(
        rejection_of(&refused),
        Some(Rejection::Api(rejection.clone()))
    );
    assert_eq!(rejection.code(), "daemon-api-contract-unknown-home-write");
    assert_eq!(rejection.exit(), exit_code::Exit::REFUSED);
}
