//! A client of another build: an idle daemon is replaced by the client's
//! build; a busy one is used when it accepts what the client offers (the
//! `ctxloom-api` packages) and is the client's refusal, naming the packages,
//! when it does not. Nothing is judged by the stamps' order.

use std::sync::Mutex;

use daemon_ports::{Any, Called, DaemonApi};
use daemon_proto::v1;
use exit_code::{Exit, ExitClass};

use super::{
    reconcile, reconcile_session, resolve, session_in, stop, CallError, Reconciled, SkewError,
};

/// A daemon that hosts `hosted`, answers `stop` as told, and keeps what it
/// was asked.
#[derive(Default)]
struct Daemon {
    hosted: Vec<&'static str>,
    /// How `GetDaemon` is answered: none, the daemon as it is.
    get: Option<Called>,
    stop: Option<Called>,
    /// What `GetDaemon` says the daemon accepts.
    accepts: Vec<v1::PackageRange>,
    asked: Mutex<Vec<&'static str>>,
    gets: Mutex<Vec<v1::GetDaemonRequest>>,
    stops: Mutex<Vec<v1::StopDaemonRequest>>,
}

impl Daemon {
    fn about(&self) -> v1::Daemon {
        v1::Daemon {
            runs: self
                .hosted
                .iter()
                .map(|harp| v1::HostedRun {
                    harp: harp.to_string(),
                    ..v1::HostedRun::default()
                })
                .collect(),
            name: "daemon".to_string(),
            accepts: self.accepts.clone(),
            ..v1::Daemon::default()
        }
    }
}

impl DaemonApi for Daemon {
    async fn get_daemon(&self, r: v1::GetDaemonRequest) -> Result<v1::Daemon, Called> {
        self.asked.lock().unwrap().push("get");
        self.gets.lock().unwrap().push(r);
        match &self.get {
            Some(called) => Err(called.clone()),
            None => Ok(self.about()),
        }
    }

    async fn stop_daemon(&self, r: v1::StopDaemonRequest) -> Result<v1::Daemon, Called> {
        self.asked.lock().unwrap().push("stop");
        self.stops.lock().unwrap().push(r);
        match &self.stop {
            Some(called) => Err(called.clone()),
            None => Ok(self.about()),
        }
    }

    async fn resolve_project(&self, r: v1::ResolveProjectRequest) -> Result<v1::Project, Called> {
        match r.name.as_str() {
            "" => Ok(v1::Project {
                name: "projects/calm-otter".to_string(),
                ..v1::Project::default()
            }),
            _ => Err(Called::Refused {
                code: 9,
                refusal: Any::from_msg(&projects_proto::v1::ProjectIdentityMismatch {
                    project: "projects/calm-otter".to_string(),
                    root: "/work/calm".to_string(),
                    registered_commit: "a".to_string(),
                    found_commit: "b".to_string(),
                })
                .unwrap(),
            }),
        }
    }

    async fn get_project(&self, _: v1::GetProjectRequest) -> Result<v1::Project, Called> {
        unreachable!()
    }

    async fn get_session(&self, _: v1::GetSessionRequest) -> Result<v1::Session, Called> {
        unreachable!()
    }

    async fn list_sessions(
        &self,
        _: v1::ListSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        unreachable!()
    }

    async fn search_sessions(
        &self,
        _: v1::SearchSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        unreachable!()
    }
}

/// The same stamp: the daemon is used, and asked nothing.
#[tokio::test]
async fn the_same_stamp_uses_the_daemon() {
    let daemon = Daemon::default();
    assert_eq!(
        reconcile(&daemon, "0.1.0+a", "0.1.0+a", &daemon_api_contract::offer()).await,
        Ok(Reconciled::Same)
    );
    assert!(daemon.asked.lock().unwrap().is_empty());
}

/// Another stamp, hosting nothing: asked, then stopped.
#[tokio::test]
async fn another_stamp_stops_an_idle_daemon() {
    let daemon = Daemon::default();
    assert_eq!(
        reconcile(&daemon, "0.2.0+b", "0.1.0+a", &daemon_api_contract::offer()).await,
        Ok(Reconciled::Stopped)
    );
    assert_eq!(*daemon.asked.lock().unwrap(), ["get", "stop"]);
    // It asks the daemon by its name, and stops the daemon it was told of.
    assert_eq!(daemon.gets.lock().unwrap()[0].name, "daemon");
    let stopped = &daemon.stops.lock().unwrap()[0];
    assert_eq!(stopped.name, "daemon");
    assert!(!stopped.even_if_live);
}

/// An ask the daemon does not answer in the call's bound (a machine loaded past its cores) is
/// the client's `SkewError::Call` and stops nothing: no stop is sent on a daemon that could not
/// be asked. The next command, the daemon answering at once, asks again and stops it.
#[tokio::test]
async fn an_ask_unanswered_in_time_stops_nothing_and_the_next_command_stops_the_daemon() {
    let slow = Daemon {
        get: Some(Called::Unanswered {
            detail: "no answer within the call's bound".to_string(),
        }),
        ..Daemon::default()
    };
    let first = reconcile(&slow, "0.2.0+b", "0.1.0+a", &daemon_api_contract::offer()).await;
    assert!(matches!(
        first,
        Err(SkewError::Call(Called::Unanswered { .. }))
    ));
    assert_eq!(*slow.asked.lock().unwrap(), ["get"], "nothing was stopped");
    let prompt = Daemon::default();
    assert_eq!(
        reconcile(&prompt, "0.2.0+b", "0.1.0+a", &daemon_api_contract::offer()).await,
        Ok(Reconciled::Stopped)
    );
    assert_eq!(*prompt.asked.lock().unwrap(), ["get", "stop"]);
}

/// Another build, hosting live runs and accepting what the client offers: the
/// daemon is used as it is (the Captain's ruling, 2026-12-15: clients reconnect
/// on API compatibility, not on the exact build). It is asked once and never
/// stopped.
#[tokio::test]
async fn a_busy_daemon_that_accepts_the_offer_is_used_whatever_its_build() {
    for (own, theirs) in [("0.2.0+b", "0.1.0+a"), ("0.1.0+a", "0.2.0+b")] {
        let daemon = Daemon {
            hosted: vec!["brisk-copper-moth"],
            ..accepting()
        };
        assert_eq!(
            reconcile(&daemon, own, theirs, &daemon_api_contract::offer()).await,
            Ok(Reconciled::Permitted),
            "{own} vs {theirs}"
        );
        assert_eq!(*daemon.asked.lock().unwrap(), ["get"]);
    }
}

/// Another build, hosting live runs, and not accepting what the client offers:
/// refused (exit 48), naming the package that is not accepted and what the
/// daemon does accept. The daemon is not stopped.
#[tokio::test]
async fn a_busy_daemon_that_does_not_accept_the_offer_is_refused_naming_the_package() {
    let daemon = Daemon {
        hosted: vec!["brisk-copper-moth"],
        ..accepting()
    };
    let refused = reconcile(&daemon, "0.2.0+b", "0.1.0+a", &offer_newer())
        .await
        .unwrap_err();
    assert_eq!(refused, unaccepted_newer("0.2.0+b", "0.1.0+a"));
    assert_eq!(refused.exit(), Exit::REFUSED);
    assert_eq!(*daemon.asked.lock().unwrap(), ["get"]);
    assert!(daemon.stops.lock().unwrap().is_empty());
}

/// An idle daemon is replaced whether or not it accepts the offer: the
/// installed build takes over a daemon nothing depends on. (An idle daemon is
/// never refused for its build.)
#[tokio::test]
async fn an_idle_daemon_of_another_build_is_replaced_whatever_it_accepts() {
    for daemon in [accepting(), Daemon::default()] {
        assert_eq!(
            reconcile(&daemon, "0.2.0+b", "0.1.0+a", &offer_newer()).await,
            Ok(Reconciled::Stopped)
        );
        assert_eq!(*daemon.asked.lock().unwrap(), ["get", "stop"]);
    }
}

/// A run that started between the two calls: the daemon refuses the stop
/// (DaemonHosting), and the client judges the daemon as it does a busy one:
/// used when it accepts the offer, refused naming the package when it does not.
#[tokio::test]
async fn a_stop_refused_for_live_runs_is_judged_as_a_busy_daemon() {
    let hosting = v1::DaemonHosting {
        runs: 1,
        harps: vec!["brisk-copper-moth".to_string()],
    };
    let refusing = |daemon: Daemon| Daemon {
        stop: Some(Called::Refused {
            code: 9,
            refusal: Any::from_msg(&hosting).unwrap(),
        }),
        ..daemon
    };
    assert_eq!(
        reconcile(
            &refusing(accepting()),
            "0.2.0+b",
            "0.1.0+a",
            &daemon_api_contract::offer()
        )
        .await,
        Ok(Reconciled::Permitted)
    );
    assert_eq!(
        reconcile(&refusing(accepting()), "0.2.0+b", "0.1.0+a", &offer_newer()).await,
        Err(unaccepted_newer("0.2.0+b", "0.1.0+a"))
    );
}

/// Stamps of the versionator shape: an older and a newer version.
const OLDER: &str = "v0.1.0-a1";
const NEWER: &str = "v0.2.0-b2";

/// A newer client meeting an idle older daemon stops it plainly (never a
/// drain), and starts its own.
#[tokio::test]
async fn a_newer_client_stops_an_idle_daemon_plainly() {
    let daemon = Daemon::default();
    assert_eq!(
        reconcile(&daemon, NEWER, OLDER, &daemon_api_contract::offer()).await,
        Ok(Reconciled::Stopped)
    );
    let stops = daemon.stops.lock().unwrap();
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert!(!stops[0].drain && !stops[0].even_if_live, "{stops:?}");
}

/// A daemon that cannot be asked is a failure (exit 32).
#[tokio::test]
async fn a_daemon_that_cannot_be_asked_fails() {
    let daemon = Daemon {
        stop: Some(Called::Unauthenticated),
        ..Daemon::default()
    };
    let failed = reconcile(&daemon, "0.2.0+b", "0.1.0+a", &daemon_api_contract::offer())
        .await
        .unwrap_err();
    assert_eq!(failed, SkewError::Call(Called::Unauthenticated));
    assert_eq!(failed.exit(), Exit::FAILED);
}

/// `daemon stop`: a refusal is told in its crate's words, a decline.
#[tokio::test]
async fn a_refused_stop_is_told_in_its_words_and_declines() {
    let hosting = v1::DaemonHosting {
        runs: 1,
        harps: vec!["brisk-copper-moth".to_string()],
    };
    let daemon = Daemon {
        stop: Some(Called::Refused {
            code: 9,
            refusal: Any::from_msg(&hosting).unwrap(),
        }),
        ..Daemon::default()
    };
    let refused = stop(&daemon, false).await.unwrap_err();
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&refused),
        "daemon-api-contract-daemon-hosting"
    );
    assert_eq!(refused.exit(), Exit::REFUSED);
    assert!(stop(&Daemon::default(), false).await.is_ok());
    let failed = stop(
        &Daemon {
            stop: Some(Called::Unauthenticated),
            ..Daemon::default()
        },
        false,
    )
    .await
    .unwrap_err();
    assert_eq!(failed, CallError::Call(Called::Unauthenticated));
    assert_eq!(failed.exit(), Exit::FAILED);
}

/// A registration's refusal is the sessions domain's, told in its words.
#[tokio::test]
async fn a_refused_registration_is_the_sessions_domains() {
    let daemon = Daemon::default();
    let named = resolve(&daemon, v1::ResolveProjectRequest::default()).await;
    assert_eq!(named.unwrap().name, "projects/calm-otter");
    let refused = resolve(
        &daemon,
        v1::ResolveProjectRequest {
            name: "projects/far-heron".to_string(),
            ..v1::ResolveProjectRequest::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&refused),
        "projects-identity-changed"
    );
    assert_eq!(refused.exit(), Exit::REFUSED);
}

/// `daemon stop` names the daemon, and says whether it may end live runs.
#[tokio::test]
async fn a_stop_names_the_daemon_and_its_override() {
    let daemon = Daemon::default();
    stop(&daemon, true).await.unwrap();
    stop(&daemon, false).await.unwrap();
    let stops = daemon.stops.lock().unwrap();
    assert_eq!(
        stops
            .iter()
            .map(|s| (s.name.as_str(), s.even_if_live))
            .collect::<Vec<_>>(),
        [("daemon", true), ("daemon", false)]
    );
}

/// Each error displays as its code and its args.
#[test]
fn the_errors_display_their_code_and_args() {
    assert_eq!(
        unaccepted_newer("0.2.0+b", "0.1.0+a").to_string(),
        format!(
            "daemon-api-client-version-skew own=0.2.0+b daemon=0.1.0+a why=daemon-api-contract-client-revision-newer package=ctxloom.sessions.v2 accepts=\"{}\"",
            daemon_proto::accepts_text(&daemon_api_contract::accepts())
        )
    );
    let failed = Called::Failed {
        code: 13,
        detail: "the store".to_string(),
    };
    assert_eq!(
        SkewError::Call(failed.clone()).to_string(),
        "daemon-ports-failed code=13 ext_err_txt=\"the store\""
    );
    assert_eq!(
        CallError::Call(failed).to_string(),
        "daemon-ports-failed code=13 ext_err_txt=\"the store\""
    );
    let refused = CallError::from(Called::Refused {
        code: 9,
        refusal: Any::from_msg(&v1::DaemonHosting {
            runs: 1,
            harps: vec!["brisk-copper-moth".to_string()],
        })
        .unwrap(),
    });
    assert_eq!(
        refused.to_string(),
        "daemon-api-contract-daemon-hosting runs=1 harps=brisk-copper-moth"
    );
}

// ---------------------------------------------------------------- OD-3: a session's call

/// Two stamps of versionator's shape, of the versions given.
const OLD: &str = "v0.1.0-abc1234";
const NEW: &str = "v0.2.0-def5678";

/// The refusal of `offer_newer()` by a daemon that accepts this build's
/// packages: `ctxloom.sessions.v2` is above the family's current.
fn unaccepted_newer(own: &str, daemon: &str) -> SkewError {
    SkewError::Unaccepted {
        own: own.to_string(),
        daemon: daemon.to_string(),
        why: daemon_api_contract::ApiRejection::ClientRevisionNewer {
            package: "ctxloom.sessions.v2".to_string(),
            current: 1,
            accepts: daemon_proto::accepts_text(&daemon_api_contract::accepts()),
        },
    }
}

/// A daemon that accepts what this build offers.
fn accepting() -> Daemon {
    Daemon {
        accepts: daemon_api_contract::accepts(),
        ..Daemon::default()
    }
}

/// What a client of a newer revision than any daemon here accepts offers.
fn offer_newer() -> daemon_proto::Packages {
    let mut offer: Vec<String> = daemon_api_contract::offer()
        .iter()
        .filter(|package| *package != "ctxloom.sessions.v1")
        .map(str::to_string)
        .collect();
    offer.push("ctxloom.sessions.v2".to_string());
    daemon_proto::Packages::of(offer)
}

/// The same stamp: the daemon is used, and asked nothing.
#[tokio::test]
async fn a_sessions_call_uses_a_daemon_of_its_own_stamp() {
    let daemon = Daemon::default();
    assert_eq!(
        reconcile_session(&daemon, NEW, NEW, &offer_newer()).await,
        Ok(Reconciled::Same)
    );
    assert!(daemon.asked.lock().unwrap().is_empty());
}

/// Owner rulings 2026-12-04 (O3, O4): a session's call is permitted by a
/// daemon whose `accepts` agree to the packages it offers, whatever either stamp:
/// older, newer, two builds of one tree, or none of versionator's shape. It is
/// asked once (`GetDaemon`), never stopped.
#[tokio::test]
async fn a_sessions_call_is_permitted_by_a_daemon_that_accepts_what_it_offers() {
    for (own, daemon_stamp) in [
        (OLD, NEW),
        (NEW, OLD),
        ("v0.2.0-aaaaaaa", "v0.2.0-bbbbbbb"),
        ("not a stamp", OLD),
        (NEW, "not a stamp"),
    ] {
        let daemon = accepting();
        assert_eq!(
            reconcile_session(&daemon, own, daemon_stamp, &daemon_api_contract::offer()).await,
            Ok(Reconciled::Permitted),
            "{own} vs {daemon_stamp}"
        );
        assert_eq!(
            *daemon.asked.lock().unwrap(),
            ["get"],
            "{own} vs {daemon_stamp}"
        );
    }
}

/// A session's call is connect-only (owner, 2026-12-03): offering a NEWER
/// package than a daemon accepts, it is refused, naming both stamps (exit 48),
/// and the daemon is asked once and never stopped, idle or busy.
#[tokio::test]
async fn a_newer_revision_is_refused_by_a_daemon_that_cannot_serve_it_and_stops_nothing() {
    for hosted in [vec![], vec!["brisk-copper-moth"]] {
        let daemon = Daemon {
            hosted,
            ..accepting()
        };
        let refused = reconcile_session(&daemon, NEW, OLD, &offer_newer())
            .await
            .unwrap_err();
        assert_eq!(refused, unaccepted_newer(NEW, OLD));
        assert_eq!(refused.exit(), Exit::REFUSED);
        assert_eq!(*daemon.asked.lock().unwrap(), ["get"]);
        assert!(daemon.stops.lock().unwrap().is_empty());
    }
}

/// A daemon gone between the discovery and the look (it exited, or was
/// killed) cannot be asked: a failed call, which the caller meets by
/// starting its own.
#[tokio::test]
async fn a_daemon_gone_before_it_is_asked_is_a_failed_call() {
    let gone = Called::Failed {
        code: 14,
        detail: "connection refused".to_string(),
    };
    let daemon = Daemon {
        get: Some(gone.clone()),
        ..accepting()
    };
    assert_eq!(
        reconcile_session(&daemon, NEW, OLD, &offer_newer()).await,
        Err(SkewError::Call(gone))
    );
    assert_eq!(*daemon.asked.lock().unwrap(), ["get"]);
}

/// A session's call that offers a package BELOW a daemon's floor is refused,
/// typed, and the daemon is never stopped: a newer daemon is not replaced by
/// an older client's. The
/// daemon's floor sits one above the package this build offers.
#[tokio::test]
async fn a_revision_below_the_daemons_floor_never_stops_it() {
    let daemon = Daemon {
        accepts: vec![v1::PackageRange {
            family: "ctxloom".to_string(),
            floor: 3,
            current: 3,
        }],
        ..Daemon::default()
    };
    let refused = reconcile_session(&daemon, OLD, NEW, &daemon_api_contract::offer())
        .await
        .unwrap_err();
    assert!(
        matches!(
            &refused,
            SkewError::Unaccepted {
                why: daemon_api_contract::ApiRejection::ClientRevisionUnliftable { floor: 3, .. },
                ..
            }
        ),
        "{refused:?}"
    );
    assert_eq!(*daemon.asked.lock().unwrap(), ["get"]);
}

/// A full name a command refuses is said as a diagnostic that carries each of
/// its args' values, not only its code.
#[test]
fn a_session_in_another_project_is_refused_carrying_its_name_and_both_projects() {
    let text = "projects/calm-otter/sessions/brisk-copper-moth";
    let Err(Called::Diagnosed { code, args }) = session_in("projects/brisk-lynx", text) else {
        panic!("a foreign project's session is a diagnostic");
    };
    assert_eq!(code, "library-api-name-foreign-project");
    assert_eq!(
        args,
        [
            ("name".to_string(), text.to_string()),
            ("project".to_string(), "projects/calm-otter".to_string()),
            ("acting".to_string(), "projects/brisk-lynx".to_string()),
        ]
    );
}
