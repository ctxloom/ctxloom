//! The ports the root gives the daemon's launcher (T18), each over a
//! temporary home.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daemon_application::{ChildHomes, Ears};
use hook_listener::ServingStatus;
use run_ports::{ChildObservation, Exit};

use super::{
    advertised, drain_begins, keeps_running, place_of, said, stays_for, step_of,
    sweeps_seal_key_temps, why_it_exits, Advertised, ChildOutputRoots, Homes, Lifeline,
    OwnerPlaces, Pumps, Say, Workspaces,
};
use crate::files::DaemonFiles;
use crate::fixtures;

const SESSION: &str = "5f0c7a52-2222-5222-8222-000000000002";

/// A child's session home and its files are under its project's session directory, joined as the
/// platform joins paths.
#[test]
fn a_childs_home_and_its_files_are_in_its_projects_session_directory() {
    let root = fixtures::root();
    let project = root.root().join("work");
    fixtures::mkdirs(&project);
    let homes = Homes::new(&fixtures::fs(), &project);
    let mut records = homes.records("p-1");
    // Joined as the platform joins (`\` on Windows), as the records join it.
    assert_eq!(
        records.dir("kid"),
        project
            .join("projects")
            .join("p-1")
            .join("sessions")
            .join("kid")
            .display()
            .to_string()
    );
    records.write("kid", "home/settings.json", b"{}").unwrap();
    assert!(fixtures::exists(
        project.join("projects/p-1/sessions/kid/home/settings.json")
    ));
}

/// A recording that keeps what it is told, in order.
struct Kept(Arc<Mutex<Vec<ChildObservation>>>);

impl daemon_application::Recording for Kept {
    fn record(&self, observation: ChildObservation) -> run_ports::BoxFuture<'_, Option<String>> {
        self.0.lock().unwrap().push(observation);
        Box::pin(std::future::ready(None))
    }
}

/// What a child says is handed, off its own thread, to its recording as it is said and in the order
/// said, so nothing waits in the pump for the loop.
#[test]
fn a_childs_observations_are_recorded_as_said_in_order() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let line: Say = Arc::new(Mutex::new(Box::new(|_: &str| {})));
    let pumps = Pumps::new(
        runtime.handle().clone(),
        Arc::new(tokio::sync::Notify::new()),
        line,
        daemon_api::Holders::default(),
    );
    let said = vec![
        ChildObservation::Started {
            native_id: "n1".to_string(),
        },
        ChildObservation::Exited {
            exit: Exit {
                code: Some(0),
                signal: None,
            },
            detail: String::new(),
        },
    ];
    let kept = Arc::new(Mutex::new(Vec::new()));
    pumps.listen(
        "run-1".to_string(),
        Box::new(said.clone().into_iter()),
        Box::new(Kept(Arc::clone(&kept))),
    );
    let mut heard = Vec::new();
    for _ in 0..200 {
        heard = kept.lock().unwrap().clone();
        if heard.len() == said.len() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(heard, said);
}

/// A line said through the shared log writer reaches the log, which is the one writer the loop and
/// the launcher share.
#[test]
fn a_line_said_reaches_the_log() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&lines);
    let say: Say = Arc::new(Mutex::new(Box::new(move |line: &str| {
        kept.lock().unwrap().push(line.to_string());
    })));
    said(&say, "serving");
    assert_eq!(*lines.lock().unwrap(), ["serving"]);
}

/// A daemon's own discovery file is left be, a gone one is gone (the daemon exits), and another
/// daemon's, with a different bearer or endpoint, means this one lost it (M11; owner 2026-11-17).
#[test]
fn a_daemon_keeps_its_advertisement_and_tells_a_gone_one_from_anothers() {
    let own = run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 7,
        endpoint: "https://127.0.0.1:4242".to_string(),
        cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: run_ports::Token::from_bytes([7; 32]),
        home: "/home/u".to_string(),
    };
    assert_eq!(advertised(&own, Some(&own)), Advertised::Ours);
    assert_eq!(advertised(&own, None), Advertised::Gone);
    let another = run_ports::Discovery {
        bearer: run_ports::Token::from_bytes([8; 32]),
        ..own.clone()
    };
    assert_eq!(advertised(&own, Some(&another)), Advertised::Replaced);
    let moved = run_ports::Discovery {
        endpoint: "https://127.0.0.1:4343".to_string(),
        ..own.clone()
    };
    assert_eq!(advertised(&own, Some(&moved)), Advertised::Replaced);
}

/// A daemon whose discovery file was removed (its home still there) says it exits, and never makes
/// the file or anything in its home again once started (OD-60; owner ruling 2026-11-17).
#[test]
fn a_daemon_whose_discovery_file_is_gone_exits_and_makes_it_nothing_again() {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    let held = files.hold_instance(Duration::ZERO).expect("the lock");
    let own = run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 7,
        endpoint: "https://127.0.0.1:4242".to_string(),
        cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: run_ports::Token::from_bytes([7; 32]),
        home: "/home/u".to_string(),
    };
    files.publish(&own).unwrap();
    assert_eq!(
        why_it_exits(&files, &own, &held),
        None,
        "its own: it serves on"
    );
    let discovery = home.join("daemon/daemon.discovery");
    fixtures::fs().remove_file(&discovery).unwrap();
    assert!(fixtures::exists(&home), "its home is there");
    assert_eq!(
        why_it_exits(&files, &own, &held),
        Some("the discovery file was removed: exiting")
    );
    assert!(!fixtures::exists(&discovery), "advertised again");
}

/// Each step of the kill switch is named by the type of the book applied: enqueued, minted,
/// started, turn or hook, and none for any other or an empty book (U6).
#[test]
fn each_kill_step_is_the_book_it_names() {
    use angzarr_embedded::v1::{CommandBook, CommandPage, FactPage, ReferenceBook};
    use run_ports::Input;
    let payload = |name: &str| {
        Some(angzarr_embedded::Any {
            type_url: format!("type.googleapis.com/ctxloom.x.v1.{name}"),
            value: Default::default(),
        })
    };
    let step = |name: &str, fact: bool| match fact {
        true => step_of(Input::Fact(&ReferenceBook {
            page: Some(FactPage {
                payload: payload(name),
                ..FactPage::default()
            }),
            ..ReferenceBook::default()
        })),
        false => step_of(Input::Command(&CommandBook {
            page: Some(CommandPage {
                payload: payload(name),
                ..CommandPage::default()
            }),
            ..CommandBook::default()
        })),
    };
    for (name, fact, expected) in [
        ("EnqueueRun", false, Some("enqueued")),
        ("MintSession", false, Some("minted")),
        ("RecordRunnerStarted", true, Some("started")),
        ("RecordTurnStarted", true, Some("turn")),
        ("RecordPromptSubmitted", true, Some("hook")),
        ("RecordTurnEnded", true, Some("hook")),
        ("SendMessage", false, None),
    ] {
        assert_eq!(step(name, fact), expected, "{name}");
    }
    assert_eq!(step_of(Input::Command(&CommandBook::default())), None);
}

/// The kill switch names one step and is taken only by that step, once (U6).
#[test]
fn the_kill_switch_is_taken_by_the_step_it_names_alone() {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    assert!(!files.take_die_at("turn"), "none there");
    fixtures::mkdirs(home.join("daemon"));
    fixtures::put_mode(home.join("daemon/test-die-at"), "turn\n", 0o600);
    assert!(!files.take_die_at("hook"), "another step's");
    assert!(files.take_die_at("turn"));
    assert!(!files.take_die_at("turn"), "taken once");
}

// ---------------------- the loop's rounds are counted, no read waits on them

/// The round count a test-support daemon reports is the last round finished, not the one started,
/// since reads answer from folds the commit already made and wait on no round.
#[tokio::test]
async fn the_rounds_a_daemon_reports_are_the_last_one_finished() {
    use daemon_api::Hosting;
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    );
    assert_eq!(shared.rounds(), 0);
    let running = shared.round_starts();
    assert_eq!(shared.rounds(), 0, "started, not finished");
    shared.round_done(running);
    assert_eq!(shared.rounds(), 1);
    let next = shared.round_starts();
    shared.round_done(next);
    assert_eq!(shared.rounds(), 2);
}

/// What the API says the daemon hosts is the loop's children plus the one-shots the record says are
/// live (enqueued, not ended), never a copy of an earlier round.
#[test]
fn what_the_daemon_hosts_is_the_children_of_the_round_and_the_live_one_shots_of_the_record() {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
    use angzarr_embedded::{Payload as _, ProjectorHandler as _};
    use daemon_api::Hosting;
    use daemon_proto::v1::hosted_run::Kind;
    let board = daemon_board::Boards::default();
    let root = Uuid::from_bytes([1; 16]);
    let page = |sequence: u64, event: runs::RunEvent| EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(event.to_any())),
        ..Default::default()
    };
    let hand =
        |pages: Vec<EventPage>| {
            angzarr_embedded::testing::block_on_ready(board.dispatch(&ProjectRequest {
                events:
                    Some(
                        EventBook {
                            cover: Some(Cover {
                                aggregate: runs::RUN_DOMAIN.to_string(),
                                root: Some(root.clone()),
                                edition: None,
                            }),
                            next_sequence:
                                Some(
                                    angzarr_embedded::v1::Sequence::at(
                                        pages.last().map_or(0, |p| {
                                            p.sequence.map_or(0, |at| at.sequence) + 1
                                        }),
                                    ),
                                ),
                            pages,
                            snapshot: None,
                            ..Default::default()
                        },
                    ),
            }))
            .unwrap();
        };
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        board.clone(),
        unsaid(),
    );
    hand(vec![page(
        0,
        runs::RunEvent::RunEnqueued(runs::RunEnqueued {
            face: None,
            session: SESSION.to_string(),
            incarnation: 1,
            mode: runs::RunMode::OneShot,
            grant: None,
            spec: None,
            harp: String::new(),
            owner: None,
            engine: String::new(),
            location: None,
        }),
    )]);
    // The round, as the loop tells it: its children.
    let child = (
        SESSION.to_string(),
        "0195f0a4-7b1e-7000-8000-000000000009".to_string(),
    );
    shared.tell(vec![child], Vec::new(), std::time::Instant::now());
    let listed = shared.hosted();
    let hosted = kinds(&listed);
    assert!(
        hosted.contains(&("000000000009", Kind::Child)),
        "{hosted:?}"
    );
    assert!(
        hosted.iter().any(|(_, kind)| *kind == Kind::OneShot),
        "the one-shot live in the record: {hosted:?}"
    );
    hand(vec![page(
        1,
        runs::RunEvent::RunEnded(runs::RunEnded {
            cause: runs::EndCause::RunnerExit,
            exit_code: Some(0),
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
        }),
    )]);
    assert_eq!(
        kinds(&shared.hosted()),
        [("000000000009", Kind::Child)],
        "the one-shot ended, with no round since"
    );
}

/// Each hosted run's root's last twelve digits, and its kind.
fn kinds(
    hosted: &[daemon_proto::v1::HostedRun],
) -> Vec<(&str, daemon_proto::v1::hosted_run::Kind)> {
    hosted
        .iter()
        .map(|run| (&run.run[run.run.len() - 12..], run.kind()))
        .collect()
}

/// A drain's period with no config saying one: the default, five minutes.
fn unsaid() -> super::Period {
    super::Period {
        default: daemon_api_contract::HAND_OVER_PERIOD,
        configured: Box::new(|| None),
    }
}

/// The shared round says the daemon's home is gone, naming it, once its ctxloom directory is
/// removed, so a call that would create files there is refused, and says nothing while it exists
/// (owner ruling 2026-11-17).
#[test]
fn the_shared_round_says_the_daemons_home_is_gone_once_it_is_removed() {
    use daemon_api::Hosting;
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    let _held = files.hold_instance(Duration::ZERO).expect("the lock");
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    )
    .watching(DaemonFiles::new(fixtures::fs(), &home));
    assert_eq!(shared.home_gone(), None, "its home is there");
    fixtures::remove_dir(&home);
    assert_eq!(shared.home_gone(), Some(home.display().to_string()));
}

/// A drain's period is the one its request asked, else the home config's (read again each time so a
/// change mid-drain counts), else the default, and the hand-over warning says the same (owner
/// 2026-11-15).
#[test]
fn a_drains_period_is_the_requests_else_the_configs_else_the_default() {
    use daemon_api::Hosting;
    use std::sync::atomic::{AtomicU64, Ordering};
    let said = Arc::new(AtomicU64::new(0));
    let config = Arc::clone(&said);
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        super::Period {
            default: Duration::from_secs(300),
            configured: Box::new(move || match config.load(Ordering::SeqCst) {
                0 => None,
                seconds => Some(Duration::from_secs(seconds)),
            }),
        },
    );
    let t0 = Instant::now();
    let secs = Duration::from_secs;
    assert_eq!(shared.drain_period(t0), secs(300), "the default");
    said.store(60, Ordering::SeqCst);
    assert_eq!(shared.drain_period(t0), secs(60), "the config's");
    shared.drain_at(None, t0);
    said.store(5, Ordering::SeqCst);
    assert_eq!(shared.drain_period(t0), secs(5), "read again");
    assert_eq!(shared.hand_over_seconds(), 5);
    let asked = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        super::Period {
            default: Duration::from_secs(300),
            configured: Box::new(|| Some(Duration::from_secs(60))),
        },
    );
    assert!(!asked.draining());
    asked.drain_at(Some(secs(900)), t0);
    assert_eq!(asked.drain_period(t0), secs(900), "the request's");
    assert!(asked.draining());
}

/// A drain request is a deadline from when it is made and the drain ends at the earliest: a 5m
/// drain then 30s asked at 4m ends at 4m30s (owner 2026-12-03, unsafe-pelvis).
#[test]
fn a_later_drain_ends_at_its_own_deadline_when_that_is_sooner() {
    let (shared, t0) = (unsaid_shared(), Instant::now());
    let secs = Duration::from_secs;
    shared.drain_at(Some(secs(300)), t0);
    shared.drain_at(Some(secs(30)), t0 + secs(240));
    assert_eq!(shared.drain_period(t0), secs(270));
}

/// Status reports the time left until the drain ends, not the drain's whole period, and zero once
/// past its end (owner 2026-12-03).
#[test]
fn the_hand_over_time_reported_is_what_is_left_of_the_drain() {
    let (shared, t0) = (unsaid_shared(), Instant::now());
    let secs = Duration::from_secs;
    shared.drain_at(Some(secs(300)), t0);
    assert_eq!(shared.hand_over_left(t0 + secs(60)), secs(240));
    shared.drain_at(Some(secs(30)), t0 + secs(240));
    assert_eq!(shared.hand_over_left(t0 + secs(240)), secs(30));
    assert_eq!(
        shared.hand_over_left(t0 + secs(400)),
        Duration::ZERO,
        "past its end"
    );
}

/// A later drain request whose deadline is before the running drain's still shortens it.
#[test]
fn a_later_drain_still_shortens_when_its_deadline_is_before_the_running_ones() {
    let (shared, t0) = (unsaid_shared(), Instant::now());
    let secs = Duration::from_secs;
    shared.drain_at(Some(secs(300)), t0);
    shared.drain_at(Some(secs(240)), t0 + secs(10));
    assert_eq!(shared.drain_period(t0), secs(250));
}

/// A later drain request never lengthens the running drain, whether it asks longer or asks no
/// period.
#[test]
fn a_later_drain_never_lengthens_the_running_one() {
    let (shared, t0) = (unsaid_shared(), Instant::now());
    let secs = Duration::from_secs;
    shared.drain_at(Some(secs(300)), t0);
    shared.drain_at(Some(secs(600)), t0 + secs(60));
    shared.drain_at(None, t0 + secs(60));
    assert_eq!(shared.drain_period(t0), secs(300));
}

/// A drain asked to end now (`ctxloom daemon stop now`) ends at that moment and a later longer ask
/// brings nothing back.
#[test]
fn a_drain_asked_to_end_now_ends_at_the_moment_it_is_asked() {
    let (shared, t0) = (unsaid_shared(), Instant::now());
    let secs = Duration::from_secs;
    let now = unsaid_shared();
    now.drain_at(Some(Duration::ZERO), t0);
    assert_eq!(now.drain_period(t0), Duration::ZERO, "now ends at once");
    shared.drain_at(None, t0);
    assert_eq!(shared.drain_period(t0), secs(300), "the default");
    shared.drain_at(Some(Duration::ZERO), t0 + secs(60));
    shared.drain_at(Some(secs(900)), t0 + secs(61));
    assert_eq!(shared.drain_period(t0), secs(60), "ends at the 1m asked");
    assert_eq!(
        shared.drain_period(t0 + secs(60)),
        Duration::ZERO,
        "nothing is left from 1m on"
    );
}

/// The drain's period is counted from the moment it was asked, not from when the loop first saw it,
/// so a 1s drain hands a busy child over after 1s.
#[test]
fn a_drains_start_is_the_moment_it_was_asked() {
    let (shared, t0) = (unsaid_shared(), Instant::now());
    assert_eq!(shared.drain_began(), None, "no drain asked yet");
    shared.drain_at(Some(Duration::from_secs(1)), t0);
    let began = shared.drain_began().expect("the drain was asked");
    assert_eq!(began, t0);
    assert_eq!(shared.drain_period(began), Duration::from_secs(1));
}

fn unsaid_shared() -> super::Shared {
    super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    )
}

/// The drain begins once: only when asked, not yet handing over and not deaf to it.
#[test]
fn a_drain_begins_only_when_asked_and_not_yet_begun_and_not_deaf() {
    assert!(drain_begins(false, false, true));
    assert!(!drain_begins(false, false, false), "nobody asked");
    assert!(!drain_begins(true, false, true), "already handing over");
    assert!(!drain_begins(false, true, true), "deaf to it");
    assert!(!drain_begins(true, true, true));
    assert!(!drain_begins(true, false, false));
    assert!(!drain_begins(false, true, false));
}

/// Only a round with nothing done and nothing hosted lets the idle clock run.
#[test]
fn a_round_that_did_work_or_hosts_anything_keeps_the_daemon_from_idling() {
    assert!(!keeps_running(false, 0, 0));
    assert!(keeps_running(true, 0, 0), "it did work");
    assert!(keeps_running(false, 1, 0), "it hosts a child");
    assert!(keeps_running(false, 0, 1), "it hosts a prepared session");
    assert!(keeps_running(true, 1, 1));
}

/// A log that keeps its lines.
fn kept_say() -> (Arc<Mutex<Vec<String>>>, Say) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&lines);
    let say: Say = Arc::new(Mutex::new(Box::new(move |line: &str| {
        kept.lock().unwrap().push(line.to_string());
    })));
    (lines, say)
}

/// A store that closed and left nothing behind says nothing.
#[tokio::test]
async fn a_store_closed_at_rest_says_nothing() {
    let root = fixtures::root();
    let home = root.root().join("home");
    fixtures::mkdirs(&home);
    let (lines, say) = kept_say();
    super::store_closed(Ok(()), (&fixtures::fs(), &home), &say).await;
    assert_eq!(*lines.lock().unwrap(), Vec::<String>::new());
}

/// A store that did not close says so, and why.
#[tokio::test]
async fn a_store_that_did_not_close_says_why() {
    let root = fixtures::root();
    let home = root.root().join("home");
    fixtures::mkdirs(&home);
    let (lines, say) = kept_say();
    let unclosed = crate::Unclosed::StillHeld { holders: 2 };
    let why = unclosed.to_string();
    super::store_closed(Err(unclosed), (&fixtures::fs(), &home), &say).await;
    assert_eq!(
        *lines.lock().unwrap(),
        [format!("the store did not close: {why}")]
    );
}

/// A store that closed with its write-ahead log still beside it says the log was left behind and
/// what it found.
#[tokio::test]
async fn a_store_closed_with_its_log_left_says_so_and_why() {
    let root = fixtures::root();
    let home = root.root().join("home");
    fixtures::mkdirs(&home);
    let fs = fixtures::fs();
    let wal = ctxloom_store_sqlite::Stores::new(Arc::clone(&fs), &home)
        .path()
        .with_extension("db-wal");
    fixtures::mkdirs(wal.parent().unwrap());
    fixtures::put_mode(&wal, "log", 0o600);
    let (lines, say) = kept_say();
    super::store_closed(Ok(()), (&fs, &home), &say).await;
    let said = lines.lock().unwrap().clone();
    assert_eq!(said[0], "the store's write-ahead log was left behind");
    assert_eq!(
        said[1],
        "the store's write-ahead log: the close itself reported no error"
    );
    assert_eq!(said[2], "the store's write-ahead log: the log is 3 bytes");
}

/// Where the platform can listen for SIGTERM, the daemon does, for its life.
#[tokio::test]
async fn a_daemon_listens_for_sigterm_where_the_platform_can() {
    let shared = Arc::new(super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    ));
    let (_, say) = kept_say();
    let heard = super::hear_terminate(&fixtures::fs(), &shared, &say);
    let heard = heard.expect("a task listening for SIGTERM");
    heard.abort();
}

/// A draining daemon hosting nothing stays only while a frontend is live, within the drain's time
/// and grace, and never for a plain stop (owner ruling 2026-11-16, prevent the early drain exit).
#[test]
fn a_draining_daemon_stays_only_for_a_live_frontend_within_its_time() {
    assert!(stays_for(&[42], true, false), "a live frontend, in time");
    assert!(!stays_for(&[], true, false), "no live frontend");
    assert!(!stays_for(&[42], false, false), "its time has passed");
    assert!(!stays_for(&[42], true, true), "a plain stop");
}

/// A `git` that records who it is and what `MARKER` it saw, then fails.
fn recording_git(dir: &std::path::Path, who: &str, log: &std::path::Path) {
    fixtures::mkdirs(dir);
    fixture_program::install_program(
        &*fixtures::fs(),
        &dir.join("git"),
        &format!(
            "#!/bin/sh\nprintf '%s MARKER=%s\\n' {who} \"$MARKER\" >> '{}'\nexit 1\n",
            log.display()
        ),
    )
    .unwrap();
}

/// A child's checkout is made with git in the environment its launcher sent (its `GIT_*` and
/// `SSH_AUTH_SOCK`), not only the daemon's own PATH, LANG and TMPDIR, while a sweep nobody asked
/// for runs in the daemon's (defect of 2026-11-18).
#[test]
fn a_childs_checkout_is_made_with_git_in_its_launchers_environment() {
    if !fixtures::runs_scripts() {
        return;
    }
    let root = fixtures::root();
    let dir = root.root();
    let log = dir.join("git.log");
    let (daemons, launchers) = (dir.join("daemon-bin"), dir.join("launcher-bin"));
    recording_git(&daemons, "daemon", &log);
    recording_git(&launchers, "launcher", &log);
    let (home, project) = (dir.join("home"), dir.join("work"));
    fixtures::mkdirs(&home);
    fixtures::mkdirs(&project);
    let base = ctxloom_compose::fixtures::host_snapshot();
    let daemon_env = Arc::new(process_env::EnvSnapshot::from_parts(
        base.flavor(),
        Ok(home.clone()),
        base.temp_dir().to_path_buf(),
        vec![(
            "PATH".into(),
            format!("{}:/usr/bin:/bin", daemons.display()).into(),
        )],
    ));
    let workspaces = Workspaces {
        fs: fixtures::fs(),
        home: home.clone(),
        env: daemon_env,
        dirs: Arc::new(session_ports::SameDirs),
    };
    let launcher = BTreeMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", launchers.display()),
        ),
        ("MARKER".to_string(), "the-launchers".to_string()),
    ]);
    let request = isolation_ports::Request {
        project_dir: project.display().to_string(),
        work_dir: home.join("checkouts/kid").display().to_string(),
        agent: "dev".to_string(),
        artifact_patterns: Vec::new(),
    };
    let of = |env| {
        daemon_application::ChildWorkspaces::of(
            &workspaces,
            "calm-otter",
            &project.display().to_string(),
            env,
        )
    };
    let _ = of(Some(&launcher)).prepare(&request);
    let ran = fixtures::fs().read_to_string(&log).unwrap_or_default();
    assert!(ran.contains("launcher MARKER=the-launchers"), "{ran}");
    assert!(!ran.contains("daemon"), "{ran}");
    let _ = of(None).prepare(&request);
    let ran = fixtures::fs().read_to_string(&log).unwrap_or_default();
    assert!(
        ran.contains("daemon MARKER="),
        "the sweep's is the daemon's: {ran}"
    );
}

/// What a task holds until it has finished being dropped, slowly: its
/// release is the test's to hold back (the race rule: the interleaving of a
/// cancelled task's drop with the store's close is forced, not waited for).
struct SlowRelease(Option<Arc<()>>);

impl Drop for SlowRelease {
    fn drop(&mut self) {
        std::thread::sleep(Duration::from_millis(400));
        self.0.take();
    }
}

/// The daemon's exit joins the SIGTERM listener it aborts, so what that task held (the read models,
/// hence the store) is dropped before the store closes (daemon/stop-flake).
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#[test]
fn a_terminate_listener_the_exit_cut_has_let_go_of_what_it_held_when_the_exit_goes_on() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let fs = Arc::new(file_system::Rooted::temp().expect("a temporary home"));
        let store = ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
            .open()
            .await
            .expect("the store opens");
        let mut kept = crate::Projectors::default();
        let core = crate::InProcessCore::start_with(store, |store| {
            kept = crate::Projectors::filled(store);
            kept.clone()
        })
        .await;
        let scheduler = crate::scheduling::start(
            core.share(),
            kept.due.clone().unwrap_or_default(),
            Arc::new(crate::SystemClock),
            Duration::from_secs(3600),
            Arc::new(|_: &str| {}),
        );
        let held = Arc::new(());
        let (started, running) = tokio::sync::oneshot::channel();
        let task = {
            let guard = SlowRelease(Some(Arc::clone(&held)));
            tokio::spawn(async move {
                let _guard = guard;
                let _ = started.send(());
                std::future::pending::<()>().await;
            })
        };
        running.await.expect("the listener is running");
        let say: Say = Arc::new(Mutex::new(Box::new(|_: &str| {})));
        super::lifelong_ended(Some(task), scheduler, &say).await;
        assert_eq!(
            Arc::strong_count(&held),
            1,
            "RED (daemon/stop-flake): the exit cut its SIGTERM listener and went on without \
             waiting for it to be dropped, so what it held (the read models, so the store) was \
             still held when the store closed: `lifelong_ended` must join what it aborts"
        );
        drop(kept);
        core.close().await.expect("the store closes");
    });
}

/// Recurse `depth` frames of about a kilobyte each, answering `depth`.
#[inline(never)]
fn deep(depth: usize) -> usize {
    let frame = std::hint::black_box([depth as u8; 1024]);
    if depth == 0 {
        0
    } else {
        deep(depth - 1) + 1 + usize::from(frame[1] / 255 > 1)
    }
}

/// The log says `bound at <endpoint>` when the discovery file is published and `ready at
/// <endpoint>` once start-up has caught the read models up and the probes passed, in that order and
/// with the same endpoint, and never the old `serving at`.
#[test]
fn the_log_says_bound_at_the_publish_and_ready_at_the_end_of_the_start_up() {
    let root = fixtures::root();
    let home = root.root().join("home");
    fixtures::mkdirs(&home);
    let temp = root.root().join("tmp");
    fixtures::mkdirs(&temp);
    let home_text = home.display().to_string();
    let place = super::Place {
        stamp: "v0.0.0-test".to_string(),
        home: home.clone(),
        instance_lock: root.root().join("instance.lock"),
        temp,
        os: std::env::consts::OS.to_string(),
        user_home: None,
        engines: Vec::new(),
        env: Arc::new(process_env::EnvSnapshot::of([("HOME", home_text.as_str())])),
    };
    let pace = super::Pace {
        idle: Duration::from_millis(300),
        poll: Duration::from_millis(20),
        hand_over: Duration::from_secs(1),
    };
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&lines);
    let say: Box<dyn FnMut(&str) + Send> =
        Box::new(move |line: &str| log.lock().unwrap().push(line.to_string()));
    super::serve(fixtures::fs(), place, pace, say).expect("served to its idle end");
    let lines = lines.lock().unwrap();
    let at = |prefix: &str| lines.iter().position(|line| line.starts_with(prefix));
    let (bound, started, ready) = (
        at("bound at "),
        at("start-up: the launcher's start-up"),
        at("ready at "),
    );
    assert!(
        bound.is_some() && started.is_some() && ready.is_some(),
        "{lines:?}"
    );
    assert!(bound < started && started < ready, "{lines:?}");
    let endpoint = |line: &Option<usize>, prefix: &str| {
        lines[line.unwrap()]
            .strip_prefix(prefix)
            .map(str::to_string)
    };
    assert_eq!(endpoint(&bound, "bound at "), endpoint(&ready, "ready at "));
    assert!(at("serving at ").is_none(), "{lines:?}");
}

/// The daemon serves on the runtime `build(workers())` makes: at least the minimum workers, and a
/// blocking pool with the daemon's stack, which a deep request needs (owner 2026-11-19).
#[test]
fn the_daemon_serves_on_a_runtime_of_its_workers() {
    let root = fixtures::root();
    let home = root.root().join("home");
    fixtures::mkdirs(&home);
    let temp = root.root().join("tmp");
    fixtures::mkdirs(&temp);
    let home_text = home.display().to_string();
    let place = super::Place {
        stamp: "v0.0.0-test".to_string(),
        home: home.clone(),
        instance_lock: root.root().join("instance.lock"),
        temp,
        os: std::env::consts::OS.to_string(),
        user_home: None,
        engines: Vec::new(),
        env: Arc::new(process_env::EnvSnapshot::of([("HOME", home_text.as_str())])),
    };
    let pace = super::Pace {
        idle: Duration::from_millis(300),
        poll: Duration::from_millis(20),
        hand_over: Duration::from_secs(1),
    };
    let seen: Arc<Mutex<Vec<(usize, usize)>>> = Arc::default();
    let log = Arc::clone(&seen);
    let say: Box<dyn FnMut(&str) + Send> = Box::new(move |line: &str| {
        if line.starts_with("ready at ") {
            let runtime = tokio::runtime::Handle::current();
            let depth = 6 * 1024;
            let (done, deeply) = std::sync::mpsc::channel();
            runtime.spawn_blocking(move || done.send(deep(depth)).unwrap());
            let deeply = deeply.recv_timeout(Duration::from_secs(60)).unwrap();
            log.lock()
                .unwrap()
                .push((runtime.metrics().num_workers(), deeply));
        }
    });
    super::serve(fixtures::fs(), place, pace, say).expect("served to its idle end");
    assert_eq!(
        *seen.lock().unwrap(),
        [(crate::runtime::workers(), 6 * 1024)]
    );
}

/// Every line a daemon of build `stamp` says serving to its idle end in `home`.
fn said_serving(root: &file_system::Rooted, home: &std::path::Path, stamp: &str) -> Vec<String> {
    let temp = root.root().join("tmp");
    fixtures::mkdirs(&temp);
    let home_text = home.display().to_string();
    let place = super::Place {
        stamp: stamp.to_string(),
        home: home.to_path_buf(),
        instance_lock: root.root().join("instance.lock"),
        temp,
        os: std::env::consts::OS.to_string(),
        user_home: None,
        engines: Vec::new(),
        env: Arc::new(process_env::EnvSnapshot::of([("HOME", home_text.as_str())])),
    };
    let pace = super::Pace {
        idle: Duration::from_millis(300),
        poll: Duration::from_millis(20),
        hand_over: Duration::from_secs(1),
    };
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&lines);
    let say: Box<dyn FnMut(&str) + Send> =
        Box::new(move |line: &str| log.lock().unwrap().push(line.to_string()));
    super::serve(fixtures::fs(), place, pace, say).expect("served to its idle end");
    let said = lines.lock().unwrap().clone();
    said
}

/// A build purges the snapshots of an earlier build at its start, once: its restart keeps what it
/// wrote, a different build purges again, and the log says so.
#[test]
fn a_daemon_purges_snapshots_once_for_each_build_it_starts_as() {
    let root = fixtures::root();
    let home = root.root().join("home");
    fixtures::mkdirs(&home);
    let purged = |lines: &[String], stamp: &str| {
        lines.iter().any(|line| {
            line.starts_with(&format!("snapshots purged for build {stamp}: "))
                && line.ends_with(" removed")
        })
    };
    let first = said_serving(&root, &home, "v0.0.0-first");
    assert!(purged(&first, "v0.0.0-first"), "a new home: {first:?}");
    let again = said_serving(&root, &home, "v0.0.0-first");
    assert!(
        !again
            .iter()
            .any(|line| line.starts_with("snapshots purged")),
        "the same build restarting: {again:?}"
    );
    let next = said_serving(&root, &home, "v0.0.0-second");
    assert!(purged(&next, "v0.0.0-second"), "another build: {next:?}");
}

/// A lifeline is alive while its lock is held and cut when the lock is free or its file is gone,
/// never an error that reads as alive, reading it never recreates the file, and no named lifeline
/// is never cut.
#[test]
fn a_lifeline_is_cut_when_its_lock_is_free_or_its_file_is_gone_and_alive_when_held() {
    let root = fixtures::root();
    let path = root.root().join("lifelines").join("test.lock");
    let lifeline = Lifeline {
        fs: fixtures::fs(),
        path: Some(path.clone()),
    };
    assert!(lifeline.cut(), "no file: its test is gone");
    assert!(
        !fixtures::exists(&path),
        "reading it does not make its file again"
    );
    let held = file_lock::lock_within(&*fixtures::fs(), &path, Duration::ZERO).unwrap();
    assert!(!lifeline.cut(), "held: its test is alive");
    drop(held);
    assert!(lifeline.cut(), "free: its test is gone");
    let none = Lifeline {
        fs: fixtures::fs(),
        path: None,
    };
    assert!(!none.cut(), "no lifeline named: never cut");
}

/// The watch does not need the loop: a lifeline cut ends the daemon after
/// the grace whatever the loop is doing (a stuck loop runs no round), and not
/// before, and not once it was told to stop.
#[cfg(feature = "test-support")]
#[test]
fn the_lifeline_watch_exits_a_daemon_whose_test_is_gone_after_its_grace_alone() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let root = fixtures::root();
    let path = root.root().join("test.lock");
    let lifeline = Lifeline {
        fs: fixtures::fs(),
        path: Some(path.clone()),
    };
    let look = Duration::from_millis(10);
    let held = file_lock::lock_within(&*fixtures::fs(), &path, Duration::ZERO).unwrap();
    // Held: the watch goes on, exits nothing, until it is told to stop.
    let exited = AtomicBool::new(false);
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            lifeline.watch(&stop, (look, Duration::from_millis(50)), || {
                exited.store(true, SeqCst);
            });
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(!exited.load(SeqCst), "its test is alive");
        // Cut: the grace passes, then it exits.
        let began = std::time::Instant::now();
        drop(held);
        while !exited.load(SeqCst) {
            assert!(began.elapsed() < Duration::from_secs(10), "it never exited");
            std::thread::sleep(look);
        }
        assert!(
            began.elapsed() >= Duration::from_millis(50),
            "the loop is given its grace to end the daemon itself"
        );
        stop.store(true, SeqCst);
    });
    // Told to stop within the grace: nothing exits.
    let (exited, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            lifeline.watch(&stop, (look, Duration::from_secs(30)), || {
                exited.store(true, SeqCst);
            });
        });
        std::thread::sleep(Duration::from_millis(100));
        stop.store(true, SeqCst);
    });
    assert!(
        !exited.load(SeqCst),
        "a daemon that ended itself is not ended again"
    );
}

/// A read model that says where it is behind, as a test sets it.
#[derive(Default)]
struct Behindly(Mutex<Vec<held_projection::Behind>>);

impl held_projection::Behindness for Behindly {
    fn behind(&self) -> Vec<held_projection::Behind> {
        self.0.lock().unwrap().clone()
    }

    fn try_behind(&self) -> Option<Vec<held_projection::Behind>> {
        Some(self.behind())
    }
}

/// The daemon says each stream a read model is behind on as the models say it now: none while
/// caught up and none again once they catch up.
#[test]
fn the_projections_behind_are_what_the_read_models_say_now() {
    use daemon_api::Hosting;
    let model = Arc::new(Behindly::default());
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    )
    .looking_behind(vec![model.clone()]);
    assert!(shared.projections_behind().is_empty());
    let behind = held_projection::Behind {
        projector: "board",
        domain: "runs".to_string(),
        root: "00".to_string(),
        from: 1,
        to: 4,
        as_of: None,
    };
    *model.0.lock().unwrap() = vec![behind.clone()];
    assert_eq!(shared.projections_behind(), [behind]);
    model.0.lock().unwrap().clear();
    assert!(shared.projections_behind().is_empty());
}

/// Every read model the daemon registers is asked where it is behind, and a bare core registers
/// none.
#[test]
fn every_registered_read_model_is_asked_where_it_is_behind() {
    let store = Arc::new(angzarr_embedded::testing::MemoryStore::default());
    assert_eq!(
        crate::core_link::Projectors::filled(&store)
            .behindness()
            .len(),
        11
    );
    assert!(crate::core_link::Projectors::default()
        .behindness()
        .is_empty());
}

fn lines_said() -> (super::Say, Arc<std::sync::Mutex<Vec<String>>>) {
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let say: super::Say = Arc::new(std::sync::Mutex::new(Box::new(move |line: &str| {
        sink.lock().unwrap().push(line.to_string());
    })));
    (say, lines)
}

/// The log names process ids as `pid 1, pid 2`.
#[test]
fn process_ids_are_said_as_pids_joined_by_commas() {
    assert_eq!(super::pids_said(&[]), "");
    assert_eq!(super::pids_said(&[7]), "pid 7");
    assert_eq!(super::pids_said(&[7, 9]), "pid 7, pid 9");
}

/// A draining daemon hosting nothing stays for its live frontends while the drain's time and grace
/// last, says so once for each set of them and why it leaves; a plain stop or a daemon not handing
/// over stays for none.
#[test]
fn a_draining_daemon_says_who_it_stays_for_and_why_it_leaves() {
    let period = Duration::from_secs(60);
    let (say, lines) = lines_said();
    let mut staying = super::Staying::new();
    staying.began = Some(Instant::now());
    assert!(staying.stays(true, period, vec![42], &say));
    assert!(staying.stays(true, period, vec![42], &say));
    assert_eq!(lines.lock().unwrap().len(), 1, "said once for one set");
    assert!(lines.lock().unwrap()[0].contains("pid 42"));
    assert!(staying.stays(true, period, vec![42, 43], &say));
    assert_eq!(
        lines.lock().unwrap().len(),
        2,
        "said again as the set changes"
    );

    // Not handing over: it stays for no one, and says nothing was hosted.
    let (say, lines) = lines_said();
    let mut other = super::Staying::new();
    other.began = Some(Instant::now());
    assert!(!other.stays(false, period, vec![42], &say));
    assert!(lines.lock().unwrap()[0].contains("no live frontend"));

    // A plain stop stays for none and says nothing.
    let (say, lines) = lines_said();
    let mut plain = super::Staying::new();
    plain.began = Some(Instant::now());
    plain.plain = true;
    assert!(!plain.stays(true, period, vec![42], &say));
    assert!(lines.lock().unwrap().is_empty());

    // Past the drain's time and the grace the frontends still run: it leaves
    // and names them.
    let (say, lines) = lines_said();
    let mut late = super::Staying::new();
    late.began =
        Instant::now().checked_sub(period + super::FRONTENDS_GRACE + Duration::from_secs(1));
    assert!(!late.stays(true, period, vec![42], &say));
    assert!(lines.lock().unwrap()[0].contains("pid 42"));
    assert!(lines.lock().unwrap()[0].contains("still run"));

    // Just inside the grace it still stays.
    let (say, _) = lines_said();
    let mut inside = super::Staying::new();
    inside.began = Instant::now().checked_sub(period + Duration::from_secs(5));
    assert!(inside.stays(true, period, vec![42], &say));
}

/// The shared round keeps what the loop told its API: where it serves, the frontends of the round,
/// the stop asked (taken once, an end of hosted work sticks) and why a start-up failed.
#[test]
fn the_shared_round_keeps_what_the_loop_told_it() {
    use daemon_api::Hosting;
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    );
    assert_eq!(shared.endpoint(), "");
    shared.serving_at("https://127.0.0.1:9");
    assert_eq!(shared.endpoint(), "https://127.0.0.1:9");
    assert!(shared.frontends().is_empty());
    shared.tell(Vec::new(), vec![5, 6], Instant::now());
    assert_eq!(shared.frontends(), [5, 6]);
    assert_eq!(shared.take_stop(), None);
    shared.stop(false);
    assert_eq!(shared.take_stop(), Some(false));
    assert_eq!(shared.take_stop(), None, "taken once");
    shared.stop(false);
    shared.stop(true);
    assert_eq!(shared.take_stop(), Some(true));
    assert_eq!(shared.start_up_failed(), None);
    shared.start_up_failed_with(Some("disk".to_string()));
    assert_eq!(shared.start_up_failed().as_deref(), Some("disk"));
    shared.start_up_failed_with(None);
    assert_eq!(shared.start_up_failed(), None);
}

/// The daemon's monotonic clock moves on from its start and the trash's seconds are the system's,
/// near now.
#[test]
fn the_clocks_move_on_from_their_start_and_the_epoch() {
    use daemon_application::Monotonic as _;
    let root = fixtures::root();
    let files = DaemonFiles::new(fixtures::fs(), &root.root().join("home").join(".ctxloom"));
    let clock = super::ProcessClock::new(&files);
    std::thread::sleep(Duration::from_millis(20));
    assert!(clock.now() >= Duration::from_millis(20));
    assert!(super::seconds_now() > 1_700_000_000);
}

/// Under test-support the daemon's monotonic clock stands ahead by the seconds the
/// `test-clock-skew` file holds, read at each reading, so a test makes a lease's time pass with no
/// waiting (the shipped build has no such file's reader).
#[cfg(feature = "test-support")]
#[test]
fn the_monotonic_clock_is_ahead_by_the_skew_file_each_time_it_is_read() {
    use daemon_application::Monotonic as _;
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    let clock = super::ProcessClock::new(&files);
    assert!(clock.now() < Duration::from_secs(60));
    let skew = home.join(run_ports::DAEMON_DIR).join("test-clock-skew");
    fixtures::mkdirs(skew.parent().unwrap());
    fixtures::put_mode(skew, "3600", 0o644);
    assert!(clock.now() >= Duration::from_secs(3600));
}

/// `either` ends as soon as one of its two futures is ready, whichever it is, and stays pending
/// while neither is.
#[tokio::test]
async fn either_ends_when_one_of_two_is_ready() {
    super::either(std::future::ready(()), std::future::pending::<()>()).await;
    super::either(std::future::pending::<()>(), std::future::ready(())).await;
    let neither = tokio::time::timeout(
        Duration::from_millis(50),
        super::either(std::future::pending::<()>(), std::future::pending::<()>()),
    )
    .await;
    assert!(neither.is_err(), "nothing ready, it stays pending");
}

/// Threads are joined when they finish within the time; one still running past it is left and
/// reported as not joined.
#[test]
fn threads_are_joined_only_when_they_finish_within_the_time() {
    let quick = std::thread::spawn(|| {});
    assert!(super::joined(vec![quick], Duration::from_secs(5)));
    assert!(super::joined(Vec::new(), Duration::ZERO));
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let slow = std::thread::spawn(move || {
        let _ = wait.recv();
    });
    assert!(!super::joined(vec![slow], Duration::from_millis(50)));
    drop(release);
}

/// The log names a command book by its message name, never a fact, and nothing for a book with no
/// page.
#[test]
fn a_command_book_is_named_by_its_message_and_a_fact_has_no_name() {
    use angzarr_embedded::v1::{CommandBook, CommandPage, FactPage, ReferenceBook};
    use run_ports::Input;
    let payload = || {
        Some(angzarr_embedded::Any {
            type_url: "type.googleapis.com/ctxloom.sessions.v1.CloseSession".to_string(),
            value: Default::default(),
        })
    };
    let command = CommandBook {
        page: Some(CommandPage {
            payload: payload(),
            ..CommandPage::default()
        }),
        ..CommandBook::default()
    };
    let fact = ReferenceBook {
        page: Some(FactPage {
            payload: payload(),
            ..FactPage::default()
        }),
        ..ReferenceBook::default()
    };
    assert_eq!(
        super::command_of(Input::Command(&command)).as_deref(),
        Some("CloseSession")
    );
    assert_eq!(super::command_of(Input::Fact(&fact)), None);
    assert_eq!(
        super::command_of(Input::Command(&CommandBook::default())),
        None
    );
}

/// A library write's kill point is reached without a kill when no switch names it, and the `die-
/// after-apply` switch is taken by `done` alone.
#[test]
fn a_write_point_no_switch_names_goes_by_and_leaves_the_switches() {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    fixtures::mkdirs(files.log_path().parent().unwrap());
    fixtures::put_mode(
        files.log_path().with_file_name("test-die-after-apply"),
        "",
        0o644,
    );
    fixtures::put_mode(
        files.log_path().with_file_name("test-die-at"),
        "renamed",
        0o644,
    );
    let dies = super::write_kills(&files);
    dies("staged");
    assert!(
        fixtures::exists(files.log_path().with_file_name("test-die-after-apply")),
        "only `done` takes it"
    );
    assert!(
        fixtures::exists(files.log_path().with_file_name("test-die-at")),
        "only its own point"
    );
}

/// A start-up that failed is logged as a warning with its why and the promise to try again each
/// round.
#[test]
fn a_failed_start_up_line_names_its_why() {
    let line = super::incomplete_line("disk on fire");
    assert!(
        line.starts_with("WARNING: the start-up catch-up failed: disk on fire;"),
        "{line}"
    );
    assert!(line.contains("tried again each round"), "{line}");
}

/// The deaf-to-stop and wedge-loop test switches are each read from their own file.
#[test]
fn the_deaf_and_wedge_switches_are_read_from_their_own_files() {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    fixtures::mkdirs(files.log_path().parent().unwrap());
    assert!(!super::deaf_to_stop(&files) && !super::wedge_loop(&files));
    fixtures::put_mode(
        files.log_path().with_file_name("test-deaf-to-stop"),
        "",
        0o644,
    );
    assert!(super::deaf_to_stop(&files) && !super::wedge_loop(&files));
    fixtures::put_mode(
        files.log_path().with_file_name("test-wedge-loop"),
        "",
        0o644,
    );
    assert!(super::wedge_loop(&files));
}

/// The seconds the daemon has been quiet are the time since its last activity, and none before one.
#[test]
fn the_idle_seconds_are_the_time_since_the_loop_was_last_busy() {
    use daemon_api::Hosting;
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    );
    assert_eq!(shared.idle_seconds(), 0);
    let since = Instant::now().checked_sub(Duration::from_secs(90)).unwrap();
    shared.tell(Vec::new(), Vec::new(), since);
    assert!(
        (90..95).contains(&shared.idle_seconds()),
        "{}",
        shared.idle_seconds()
    );
}

/// A crash can leave `seal.key.<hex>.tmp` beside a key: the daemon removes it at start-up and says
/// how many, never what they held, and says nothing when there are none.
#[test]
fn start_up_removes_orphan_seal_key_temps_and_says_how_many() {
    let root = fixtures::root();
    let home = root.root().join("home");
    let dir = ctxloom_sealing::stored_key_path(&home, "p-1")
        .parent()
        .unwrap()
        .to_path_buf();
    fixtures::mkdirs(&dir);
    let fs = fixtures::fs();
    let write = |name: &str, text: &str| {
        fs.write_atomic(
            &dir.join(name),
            text.as_bytes(),
            file_system::Perms::Exact(os::Mode::from_bits(0o600)),
        )
        .unwrap();
    };
    write("seal.key", "THE-KEY-TEXT");
    write("seal.key.0a1b2c3d4e5f6071.tmp", "THE-TEMP-TEXT");
    write("notes.txt", "kept");
    let (lines, say) = kept_say();
    sweeps_seal_key_temps(&fs, &home, &say);
    assert!(!fs
        .exists(&dir.join("seal.key.0a1b2c3d4e5f6071.tmp"))
        .unwrap());
    assert!(fs.exists(&dir.join("seal.key")).unwrap());
    assert!(fs.exists(&dir.join("notes.txt")).unwrap());
    let said = lines.lock().unwrap().join("\n");
    assert!(said.contains('1'), "{said}");
    assert!(!said.contains("TEXT"), "{said}");
    let (quiet, say) = kept_say();
    sweeps_seal_key_temps(&fs, &home, &say);
    assert!(
        quiet.lock().unwrap().is_empty(),
        "nothing to sweep, nothing said"
    );
}

/// A stop taken while runs are hosted ends them whether or not it asked to, since a run can be
/// admitted after a plain stop was accepted and the daemon would outlive its stop.
#[test]
fn a_stop_taken_while_runs_are_hosted_ends_them_whether_or_not_it_asked() {
    assert!(super::ends_hosted(true, 0), "asked to end what it hosts");
    assert!(
        super::ends_hosted(false, 1),
        "a run admitted after the stop was accepted"
    );
    assert!(
        !super::ends_hosted(false, 0),
        "nothing hosted, nothing to end"
    );
}

/// The daemon's phase is STARTING until start-up is done, SERVING after, DRAINING from the drain's
/// request and STOPPING from a plain stop, which a drain does not outrank.
#[test]
fn the_phase_follows_start_up_then_a_drain_then_a_stop() {
    use daemon_api::Hosting;
    use daemon_proto::v1::daemon::Phase;
    let shared = unsaid_shared();
    assert_eq!(
        shared.phase(),
        Phase::Starting,
        "before its start-up is done"
    );
    shared.started_up();
    assert_eq!(shared.phase(), Phase::Serving);
    shared.drain_at(None, Instant::now());
    assert_eq!(shared.phase(), Phase::Draining);
    shared.stop(false);
    assert_eq!(shared.phase(), Phase::Stopping, "a stop outranks a drain");
}

/// A stop asked while the daemon still starts up makes the phase STOPPING, not STARTING.
#[test]
fn a_stop_asked_during_start_up_is_stopping_not_starting() {
    use daemon_api::Hosting;
    let shared = unsaid_shared();
    shared.stop(true);
    assert_eq!(shared.phase(), daemon_proto::v1::daemon::Phase::Stopping);
}

/// The loop's end (idle exit, home gone, a cut lifeline) is a stop the phase tells though nobody
/// asked through the API.
#[tokio::test]
async fn the_loop_ending_is_the_stopping_phase() {
    use daemon_api::Hosting;
    let shared = unsaid_shared();
    shared.started_up();
    shared.begin_leaving(true, &quiet_readiness()).await;
    assert_eq!(shared.phase(), daemon_proto::v1::daemon::Phase::Stopping);
}

/// A drain's start tells readiness NOT_SERVING and leaves the phase DRAINING; only a plain stop or
/// the loop's end is STOPPING.
#[tokio::test]
async fn a_drain_leaving_is_draining_not_stopping() {
    use daemon_api::Hosting;
    let shared = unsaid_shared();
    shared.started_up();
    shared.drain_at(None, Instant::now());
    shared.begin_leaving(false, &quiet_readiness()).await;
    assert_eq!(shared.phase(), daemon_proto::v1::daemon::Phase::Draining);
}

/// What `become_ready` told the readiness, in order, and the log it said.
async fn became_ready_over<S: angzarr_embedded::EventStore>(
    store: &S,
    shared: &super::Shared,
) -> (Vec<ServingStatus>, Vec<String>) {
    let told: Arc<Mutex<Vec<ServingStatus>>> = Arc::default();
    let sink = Arc::clone(&told);
    let readiness = super::Readiness::reporting(move |status| {
        let sink = Arc::clone(&sink);
        Box::pin(async move { sink.lock().unwrap().push(status) })
    });
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&said);
    let say: super::Say = Arc::new(Mutex::new(Box::new(move |line: &str| {
        log.lock().unwrap().push(line.to_string());
    })));
    super::become_ready(
        &crate::probes::Probes::computed(),
        store,
        shared,
        &readiness,
        &say,
    )
    .await;
    let told = told.lock().unwrap().clone();
    let said = said.lock().unwrap().clone();
    (told, said)
}

/// A daemon whose store answers its health becomes ready: readiness SERVING, phase SERVING and the
/// probe passed in its status (owner ruling 2026-12-04).
#[tokio::test]
async fn a_daemon_whose_store_answers_its_health_becomes_ready() {
    use daemon_api::Hosting;
    use daemon_proto::v1::{daemon::Phase, readiness_probe::Outcome};
    let store =
        angzarr_embedded::testing::FaultyStore::new(angzarr_embedded::testing::MemoryStore::new());
    let shared = unsaid_shared();
    let (told, _) = became_ready_over(&store, &shared).await;
    assert_eq!(told, vec![ServingStatus::Serving]);
    assert_eq!(shared.phase(), Phase::Serving);
    let report = shared.readiness();
    assert_eq!(report.len(), 1, "{report:?}");
    assert_eq!(report[0].outcome, Outcome::Passed as i32);
}

/// A daemon whose store's health fails never reports SERVING: it stays NOT_SERVING in the phase
/// STARTING and says why in its status and its log (owner ruling 2026-12-04).
#[tokio::test]
async fn a_daemon_whose_stores_health_fails_stays_not_serving_and_starting_and_says_why() {
    use daemon_api::Hosting;
    use daemon_proto::v1::{daemon::Phase, readiness_probe::Outcome};
    let store =
        angzarr_embedded::testing::FaultyStore::new(angzarr_embedded::testing::MemoryStore::new());
    store.fail_read(1);
    let shared = unsaid_shared();
    let (told, said) = became_ready_over(&store, &shared).await;
    assert!(!told.contains(&ServingStatus::Serving), "{told:?}");
    assert_eq!(shared.phase(), Phase::Starting);
    let report = shared.readiness();
    assert_eq!(report.len(), 1, "{report:?}");
    assert_eq!(report[0].outcome, Outcome::Failed as i32);
    let why = report[0].why.as_ref().expect("the probe says why");
    assert!(!why.code.is_empty(), "{report:?}");
    assert!(
        said.iter().any(|line| line.contains(&why.code)),
        "the log says why: {said:?}"
    );
}

/// A readiness that tells nothing.
fn quiet_readiness() -> super::Readiness {
    super::Readiness::reporting(|_| Box::pin(async {}))
}

/// `daemon serve` checks the home config as it starts, as the supervisor does, so one that does not
/// read ends it, naming the config, before anything is served or advertised (owner ruling D26,
/// 2026-12-05).
#[test]
fn a_home_config_that_does_not_read_stops_the_daemon_before_it_serves() {
    let root = fixtures::root();
    let home = root.root().join("home");
    fixtures::mkdirs(config_files::home_library(&home));
    fixtures::put_mode(
        config_files::home_library(&home).join(config_files::CONFIG_FILE_NAME),
        "schema_version: [unclosed\n",
        0o644,
    );
    let temp = root.root().join("tmp");
    fixtures::mkdirs(&temp);
    let home_text = home.display().to_string();
    let place = super::Place {
        stamp: "v0.0.0-test".to_string(),
        home: home.clone(),
        instance_lock: root.root().join("instance.lock"),
        temp,
        os: std::env::consts::OS.to_string(),
        user_home: None,
        engines: Vec::new(),
        env: Arc::new(process_env::EnvSnapshot::of([("HOME", home_text.as_str())])),
    };
    let pace = super::Pace {
        idle: Duration::from_millis(300),
        poll: Duration::from_millis(20),
        hand_over: Duration::from_secs(1),
    };
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&said);
    let say: Box<dyn FnMut(&str) + Send> =
        Box::new(move |line: &str| log.lock().unwrap().push(line.to_string()));
    let served = super::serve(fixtures::fs(), place, pace, say);
    let Err(super::Unserved::Misconfigured(unreadable)) = served else {
        panic!("the daemon served over a config that does not read: {served:?}");
    };
    let path = config_files::home_library(&home)
        .join(config_files::CONFIG_FILE_NAME)
        .display()
        .to_string();
    assert!(
        matches!(&unreadable, ctxloom_compose::LibError::DaemonConfigUnreadable { path: at, .. } if *at == path),
        "{unreadable:?}"
    );
    assert!(
        !said
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.starts_with("ready at ")),
        "it served: {:?}",
        said.lock().unwrap()
    );
}

/// The round state's lock is a registered hold while its guard lives, so a round held too long is
/// said with its holder.
#[test]
fn the_round_state_is_a_live_hold_while_its_guard_lives() {
    let shared = super::Shared::new(
        session_index::SessionIndexes::default(),
        daemon_board::Boards::default(),
        unsaid(),
    );
    let me = format!("{:?}", std::thread::current().id());
    let mine = || {
        held_projection::holding::live()
            .into_iter()
            .filter(|h| h.thread.contains(&me) && h.what == "daemon-round")
            .count()
    };
    assert_eq!(mine(), 0);
    let guard = shared.round();
    assert_eq!(mine(), 1);
    drop(guard);
    assert_eq!(mine(), 0);
}

/// A glance of `shared`, asked on a thread of its own: a read that queued
/// behind a held lock would never come back, so the wait is bounded.
fn glanced(shared: &Arc<super::Shared>) -> daemon_api::Glance {
    use daemon_api::Hosting;
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = Arc::clone(shared);
    std::thread::spawn(move || {
        let _ = tx.send(asked.glance());
    });
    rx.recv_timeout(Duration::from_secs(5))
        .expect("a status read must answer while a lock is held, not queue behind it")
}

fn shared_with_a_child() -> (
    Arc<super::Shared>,
    daemon_board::Boards,
    session_index::SessionIndexes,
) {
    let board = daemon_board::Boards::default();
    let index = session_index::SessionIndexes::default();
    let shared = Arc::new(super::Shared::new(index.clone(), board.clone(), unsaid()));
    shared.serving_at("https://127.0.0.1:5000");
    shared.tell(
        vec![("a-session".to_string(), "a-run".to_string())],
        vec![7],
        Instant::now(),
    );
    (shared, board, index)
}

/// A status glance answers at once with the board held, leaving the board's part out and naming it,
/// instead of queueing behind the lock (the GetDaemon wedge).
#[test]
fn a_glance_with_the_board_held_answers_at_once_and_names_the_board() {
    let (shared, board, _index) = shared_with_a_child();
    let free = glanced(&shared);
    assert!(free.busy.is_empty(), "{:?}", free.busy);
    assert_eq!(free.hosted.len(), 1, "the child is hosted");
    let held = board.board();
    let busy = glanced(&shared);
    drop(held);
    assert_eq!(busy.busy, ["board"]);
    assert!(busy.hosted.is_empty(), "what the board guards is left out");
    assert_eq!(
        busy.endpoint, "https://127.0.0.1:5000",
        "the round's part is answered"
    );
    assert_eq!(busy.frontends, [7]);
}

/// A status glance with the session index held names the index as busy and leaves its part out.
#[test]
fn a_glance_with_the_index_held_names_the_index() {
    let (shared, _board, index) = shared_with_a_child();
    let held = index.index();
    let busy = glanced(&shared);
    drop(held);
    assert_eq!(busy.busy, ["index"]);
    assert!(busy.hosted.is_empty());
}

/// A status glance with the round held names the round as busy and still answers.
#[test]
fn a_glance_with_the_round_held_names_the_round_and_still_answers() {
    let (shared, _board, _index) = shared_with_a_child();
    let held = shared.round();
    let busy = glanced(&shared);
    drop(held);
    assert!(busy.busy.contains(&"round"), "{:?}", busy.busy);
    assert!(busy.endpoint.is_empty() && busy.hosted.is_empty());
}

/// A projection whose lock is held cannot say where it is behind, so the glance names it as busy
/// rather than waiting.
#[test]
fn a_glance_with_a_projection_held_names_it_and_does_not_wait_for_it() {
    let board = daemon_board::Boards::default();
    let index = session_index::SessionIndexes::default();
    let shared = Arc::new(
        super::Shared::new(index, board.clone(), unsaid())
            .looking_behind(vec![Arc::new(board.clone())]),
    );
    let held = board.board();
    let busy = glanced(&shared);
    drop(held);
    assert!(busy.busy.contains(&"projection"), "{:?}", busy.busy);
}

/// The start-up allowance ends when the loop begins, not at its first round, so a loop that wedges
/// before its first round is caught.
#[test]
fn the_loop_beginning_ends_the_start_up_allowance() {
    let shared = unsaid_shared();
    assert!(shared.heartbeat.is_starting());
    shared.loop_begins();
    assert!(!shared.heartbeat.is_starting());
}

/// A recording whose `Exited` parks until the test lets it go, then writes
/// the exit fact through its edge, as a child's pump does.
struct Parked {
    edge: Arc<super::CoreEdge>,
    barrier: Arc<std::sync::Barrier>,
}

impl daemon_application::Recording for Parked {
    fn record(&self, _: ChildObservation) -> run_ports::BoxFuture<'_, Option<String>> {
        let edge = Arc::clone(&self.edge);
        let barrier = Arc::clone(&self.barrier);
        Box::pin(async move {
            barrier.wait();
            use run_ports::Edge as _;
            edge.handle(minted(PARKED_SESSION)).await.unwrap();
            None
        })
    }
}

const PARKED_SESSION: &str = "5f0c7a52-3333-5333-8333-000000000003";

fn minted(root: &str) -> angzarr_embedded::v1::CommandBook {
    use angzarr_embedded::CommandBookExt as _;
    angzarr_embedded::v1::CommandBook::command_of(
        angzarr_embedded::v1::Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(
                *uuid::Uuid::parse_str(root).unwrap().as_bytes(),
            )),
            edition: None,
        },
        &sessions::SessionCommand::from(sessions::MintSession {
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
        }),
    )
}

/// A child's pump still recording its exit when the daemon exits is waited for, so the exit fact
/// reaches the store and the store closes with no holder left, instead of the next start judging
/// the run runner-lost.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#[test]
fn a_pump_still_recording_an_exit_is_waited_for_before_the_store_closes() {
    use run_ports::Edge as _;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let fs = Arc::new(file_system::Rooted::temp().expect("a temporary home"));
        let store = ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
            .open()
            .await
            .expect("the store opens");
        let core = crate::InProcessCore::start(store).await;
        let holders = daemon_api::Holders::default();
        let say: Say = Arc::new(Mutex::new(Box::new(|_: &str| {})));
        let pumps = Pumps::new(
            tokio::runtime::Handle::current(),
            Arc::new(tokio::sync::Notify::new()),
            Arc::clone(&say),
            holders.clone(),
        );
        let barrier = Arc::new(std::sync::Barrier::new(2));
        pumps.listen(
            "run".to_string(),
            Box::new(
                vec![ChildObservation::Exited {
                    exit: Exit {
                        code: Some(0),
                        signal: None,
                    },
                    detail: String::new(),
                }]
                .into_iter(),
            ),
            Box::new(Parked {
                edge: core.edge(),
                barrier: Arc::clone(&barrier),
            }),
        );
        assert_eq!(
            holders.open(),
            1,
            "the pump holds the store while it records"
        );
        let exiting = tokio::spawn({
            let (holders, say) = (holders.clone(), Arc::clone(&say));
            async move { super::holders_ended(&holders, &say).await }
        });
        barrier.wait();
        exiting.await.expect("the exit ends");
        let cover = angzarr_embedded::v1::Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(
                *uuid::Uuid::parse_str(PARKED_SESSION).unwrap().as_bytes(),
            )),
            edition: None,
        };
        let written = core.edge().events(&cover, 0).await.unwrap();
        assert!(!written.is_empty(), "the exit fact is in the store");
        core.close().await.expect("the store closes");
    });
}

/// The delegation limit the gate stamps on a launch is the grant its owner's launch recorded, read
/// off the board by the stream's root, and none for a session with no grant or none at all (R9).
#[test]
fn the_board_limits_are_the_grants_the_launches_recorded() {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::testing::block_on_ready as ready;
    use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
    use angzarr_embedded::{Payload as _, ProjectorHandler as _};
    use runs_application::DelegationLimits as _;
    use sessions::{AgentLaunch, AgentLaunched, Grant, SessionEvent, SessionMinted};

    let minted = |harp: &str| {
        SessionEvent::SessionMinted(SessionMinted {
            harp: harp.to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work".to_string(),
            output_dir: "/work/out".to_string(),
            engine: "claude-code".to_string(),
            origin: sessions::Origin::Agent,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        })
    };
    let launched = |grant: Option<Grant>| {
        SessionEvent::AgentLaunched(AgentLaunched {
            launch: Some(AgentLaunch {
                grant,
                ..AgentLaunch::default()
            }),
        })
    };
    let boards = daemon_board::Boards::default();
    let project = |root: Uuid, events: Vec<SessionEvent>| {
        let pages: Vec<EventPage> = events
            .iter()
            .enumerate()
            .map(|(sequence, event)| EventPage {
                sequence: Some(angzarr_embedded::v1::Sequence::at(sequence as u64)),
                body: Some(event_page::Body::Event(event.to_any())),
                meta: None,
            })
            .collect();
        let book = EventBook {
            cover: Some(Cover {
                aggregate: sessions::SESSION_DOMAIN.to_string(),
                root: Some(root),
                edition: None,
            }),
            next_sequence: Some(angzarr_embedded::v1::Sequence::at(pages.len() as u64)),
            pages,
            snapshot: None,
            ..Default::default()
        };
        ready(boards.dispatch(&ProjectRequest { events: Some(book) })).unwrap();
    };
    let (granted, bare) = (Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
    project(
        granted.clone(),
        vec![
            launched(Some(Grant {
                delegation_limit: 3,
                native_denied: Vec::new(),
            })),
            minted("granted"),
        ],
    );
    project(bare.clone(), vec![launched(None), minted("bare")]);
    let limits = super::BoardLimits(boards);
    assert_eq!(limits.limit_of(&granted), Some(3));
    assert_eq!(limits.limit_of(&bare), None, "no grant recorded");
    assert_eq!(
        limits.limit_of(&Uuid::from_bytes([9; 16])),
        None,
        "no session"
    );
}

/// The board's delegation limit is read on the blocking side even from inside an async task, since
/// the coordinator's gate stamps on the async path where a read model's lock must never park a
/// worker (R9).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_board_limits_are_read_from_inside_a_task_on_the_blocking_side() {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
    use angzarr_embedded::{Payload as _, ProjectorHandler as _};
    use runs_application::DelegationLimits as _;
    let launched = sessions::SessionEvent::AgentLaunched(sessions::AgentLaunched {
        launch: Some(sessions::AgentLaunch {
            grant: Some(sessions::Grant {
                delegation_limit: 5,
                native_denied: Vec::new(),
            }),
            ..sessions::AgentLaunch::default()
        }),
    });
    let minted = sessions::SessionEvent::SessionMinted(sessions::SessionMinted {
        harp: "granted".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/work".to_string(),
        output_dir: "/work/out".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Agent,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    });
    let root = Uuid::from_bytes([1; 16]);
    let boards = daemon_board::Boards::default();
    boards
        .dispatch(&ProjectRequest {
            events: Some(EventBook {
                cover: Some(Cover {
                    aggregate: sessions::SESSION_DOMAIN.to_string(),
                    root: Some(root.clone()),
                    edition: None,
                }),
                pages: [launched, minted]
                    .iter()
                    .enumerate()
                    .map(|(sequence, event)| EventPage {
                        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence as u64)),
                        body: Some(event_page::Body::Event(event.to_any())),
                        meta: None,
                    })
                    .collect(),
                next_sequence: Some(angzarr_embedded::v1::Sequence::at(2)),
                snapshot: None,
                ..Default::default()
            }),
        })
        .await
        .unwrap();
    let limits = super::BoardLimits(boards);
    // Inside a spawned task, as the coordinator's gate stamps.
    let read = tokio::spawn(async move { limits.limit_of(&root) });
    assert_eq!(read.await.unwrap(), Some(5));
}

/// Once taskloom renamed a project's directory to its harp, the daemon's lock paths and every path
/// factory's name the harp, never the uid its streams are keyed by (owner ruling 2026-12-09, one
/// project one id).
#[test]
fn a_moved_projects_session_paths_are_under_its_harp() {
    use daemon_api::SessionStates as _;
    let root = fixtures::root();
    let fs = fixtures::fs();
    let home = fs.canonicalize(root.root()).unwrap().join(".ctxloom");
    fixtures::mkdirs(home.join("projects/high-tight-gulf/locks"));
    let lock = |locks: &super::Locks| locks.lock("high-tight-gulf", "kid");
    assert!(lock(&super::Locks::new(
        &fs,
        &home,
        Arc::new(daemon_board::Boards::default())
    ))
    .contains("/projects/high-tight-gulf/locks/"));
    let environment = project_registry::Environment {
        home: None,
        data_dir: Some(home.clone()),
        root: None,
        project_id: None,
    };
    ctxloom_compose::registry(Arc::clone(&fs), environment, harp_names::HarpNames)
        .rename_project("high-tight-gulf", "crushing-unhappy-switch", true)
        .unwrap();
    let after = lock(&super::Locks::new(
        &fs,
        &home,
        Arc::new(daemon_board::Boards::default()),
    ));
    assert!(
        after.contains("/projects/crushing-unhappy-switch/locks/kid.lock"),
        "{after}"
    );
    assert!(!fs.exists(&home.join("projects/high-tight-gulf")).unwrap());
}

/// A daemon's start asks its mover to move the split projects before it serves, and what it says is
/// logged ahead of `bound at`; under the account's own home a test build's mover refuses, by its
/// own-home code.
#[test]
fn a_daemon_start_moves_split_projects_before_it_serves() {
    let root = fixtures::root();
    let account = root.root().join("account");
    let home = account.join(".ctxloom");
    fixtures::mkdirs(&home);
    let temp = root.root().join("tmp");
    fixtures::mkdirs(&temp);
    let account_text = account.display().to_string();
    let place = super::Place {
        stamp: "v0.0.0-test".to_string(),
        home: home.clone(),
        instance_lock: root.root().join("instance.lock"),
        temp,
        os: std::env::consts::OS.to_string(),
        user_home: None,
        engines: Vec::new(),
        env: Arc::new(process_env::EnvSnapshot::of([(
            "HOME",
            account_text.as_str(),
        )])),
    };
    let pace = super::Pace {
        idle: Duration::from_millis(300),
        poll: Duration::from_millis(20),
        hand_over: Duration::from_secs(1),
    };
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&lines);
    let say: Box<dyn FnMut(&str) + Send> =
        Box::new(move |line: &str| log.lock().unwrap().push(line.to_string()));
    super::serve(fixtures::fs(), place, pace, say).expect("served to its idle end");
    let lines = lines.lock().unwrap();
    let at = |prefix: &str| lines.iter().position(|line| line.starts_with(prefix));
    let (moved, bound) = (at("no project moved: "), at("bound at "));
    assert!(moved.is_some() && bound.is_some(), "{lines:?}");
    assert!(moved < bound, "{lines:?}");
    assert!(
        lines[moved.unwrap()].contains("ctxloom-daemon-project-move-own-home"),
        "{lines:?}"
    );
}

/// A project the store already names apart from its id is moved to its
/// harp at a daemon's start: the move reads the projects from the session
/// index, so the index must hold the store's log by then. A fresh daemon's
/// index is empty until its start-up catches it up, and a move made over an
/// empty index moves nothing and says nothing.
#[test]
fn a_daemon_start_moves_a_project_the_store_already_names_apart_from_its_id() {
    use ctxloom_compose::fixtures::World;
    use ports::ProjectIdentity;
    let world = World::new("move-at-start");
    let wiring = world.wiring();
    let seed = crate::seed::Seed {
        harp: "jolly-mute-magma".to_string(),
        lock_free: true,
        ended_ago: Some(60),
        ..crate::seed::Seed::default()
    };
    // Split by hand: a project is born named by its own id, so the one this
    // test moves is named apart before its session is planted.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(crate::store_tests::Harness(&wiring).named_apart("pretended-climatic-remake"))
        .unwrap();
    crate::store_tests::Harness(&wiring)
        .seed_session(&seed)
        .unwrap();
    let uid = ctxloom_compose::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames)
        .for_read(None)
        .ok()
        .flatten()
        .map(|known| known.id)
        .expect("the seed registered its project");
    let home = wiring.home().to_path_buf();
    let (_, harp) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(crate::store_tests::Harness(&wiring).named(None))
        .expect("the seeded project is named");
    assert_ne!(uid, harp, "the seeded project is named apart from its id");
    assert!(fixtures::exists(home.join("projects").join(&uid)));

    let temp = world.dir().join("tmp");
    fixtures::mkdirs(&temp);
    let elsewhere = world.dir().join("elsewhere");
    fixtures::mkdirs(&elsewhere);
    let place = super::Place {
        stamp: "v0.0.0-test".to_string(),
        home: home.clone(),
        instance_lock: world.dir().join("instance.lock"),
        temp,
        os: std::env::consts::OS.to_string(),
        user_home: None,
        engines: Vec::new(),
        env: Arc::new(process_env::EnvSnapshot::of([(
            "HOME",
            elsewhere.display().to_string().as_str(),
        )])),
    };
    let pace = super::Pace {
        idle: Duration::from_millis(300),
        poll: Duration::from_millis(20),
        hand_over: Duration::from_secs(1),
    };
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&lines);
    let say: Box<dyn FnMut(&str) + Send> =
        Box::new(move |line: &str| log.lock().unwrap().push(line.to_string()));
    // On the daemon's own stack, as the process runs it: the start's first round
    // outgrows a test thread's in an unoptimized build.
    std::thread::Builder::new()
        .stack_size(crate::DAEMON_STACK)
        .spawn(move || super::serve(fixtures::fs(), place, pace, say))
        .expect("a thread for the daemon")
        .join()
        .expect("the daemon did not panic")
        .expect("served to its idle end");
    let lines = lines.lock().unwrap();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with(&format!("project {uid} moved to its one id {harp}"))),
        "{lines:?}"
    );
    assert!(fixtures::exists(home.join("projects").join(&harp)));
    assert!(!fixtures::exists(home.join("projects").join(&uid)));
}

/// The outputs folder the user gate stamps on a launch is its child's project's output root
/// (the default `ctxloom/` where the config says none), then the child's harp.
#[test]
fn a_launchs_outputs_folder_is_its_projects_output_root_then_its_harp() {
    use runs_application::ChildOutputs as _;
    let root = fixtures::root();
    let project = root.root().join("work");
    fixtures::mkdirs(&project);
    let outputs = ChildOutputRoots {
        home: root.root().join("home"),
        temp: root.root().join("temp"),
        places: None,
    };
    let launch = sessions::LaunchChild {
        child_root: project.display().to_string(),
        harp: "amber-swift-owl".to_string(),
        ..Default::default()
    };
    let folder = outputs
        .output_dir(&angzarr_embedded::v1::Uuid::from_bytes([1; 16]), &launch)
        .expect("a project with no config has the default root");
    let expected = project.join("ctxloom").join("amber-swift-owl");
    assert_eq!(std::path::Path::new(&folder), expected);
}

/// An owner place scripted.
struct Placed(Option<runs_application::OwnerPlace>);

impl OwnerPlaces for Placed {
    fn place(&self, _: &angzarr_embedded::v1::Uuid) -> Option<runs_application::OwnerPlace> {
        self.0.clone()
    }
}

fn outputs_of(
    root: &std::path::Path,
    owner: Option<(&str, &str)>,
) -> (ChildOutputRoots, std::path::PathBuf) {
    let project = root.join("work");
    fixtures::mkdirs(&project);
    let places = owner.map(|(output_dir, project_id)| {
        Arc::new(Placed(Some(runs_application::OwnerPlace {
            output_dir: output_dir.to_string(),
            project_id: project_id.to_string(),
        }))) as Arc<dyn OwnerPlaces>
    });
    (
        ChildOutputRoots {
            home: root.join("home"),
            temp: root.join("temp"),
            places,
        },
        project,
    )
}

fn launch_of(project: &std::path::Path, project_id: &str, harp: &str) -> sessions::LaunchChild {
    sessions::LaunchChild {
        child_project_id: project_id.to_string(),
        child_root: project.display().to_string(),
        harp: harp.to_string(),
        ..Default::default()
    }
}

/// A child of its owner's project (the same project id) is placed beside the owner, and the
/// project's config is not read for it: its root has none, and the default `ctxloom/` is not used.
#[test]
fn a_same_project_childs_outputs_are_beside_its_owner_with_no_config_read() {
    use runs_application::ChildOutputs as _;
    let root = fixtures::root();
    let (outputs, project) = outputs_of(root.root(), Some(("/elsewhere/outs/amber", "calm-otter")));
    let folder = outputs.output_dir(
        &angzarr_embedded::v1::Uuid::from_bytes([1; 16]),
        &launch_of(&project, "calm-otter", "kid"),
    );
    assert_eq!(folder.as_deref(), Some("/elsewhere/outs/kid"));
}

/// A child launched into another project reads THAT project's config (R-xproj-config), not the
/// owner's folder.
#[test]
fn a_cross_project_childs_outputs_come_from_the_target_projects_config() {
    use runs_application::ChildOutputs as _;
    let root = fixtures::root();
    let (outputs, project) = outputs_of(root.root(), Some(("/elsewhere/outs/amber", "calm-otter")));
    let folder = outputs
        .output_dir(
            &angzarr_embedded::v1::Uuid::from_bytes([1; 16]),
            &launch_of(&project, "far-heron", "kid"),
        )
        .expect("the target's default root");
    assert_eq!(
        std::path::Path::new(&folder),
        project.join("ctxloom").join("kid")
    );
}

/// A harp that is no single segment places the child nowhere, same project or not: it cannot
/// take the folder out of the outputs root.
#[test]
fn a_harp_that_escapes_the_outputs_root_places_nothing() {
    use runs_application::ChildOutputs as _;
    let root = fixtures::root();
    let (outputs, project) = outputs_of(root.root(), Some(("/elsewhere/outs/amber", "calm-otter")));
    let owner = angzarr_embedded::v1::Uuid::from_bytes([1; 16]);
    for project_id in ["calm-otter", "far-heron"] {
        for harp in ["..", "a/b", ""] {
            assert_eq!(
                outputs.output_dir(&owner, &launch_of(&project, project_id, harp)),
                None,
                "{project_id} {harp:?}"
            );
        }
    }
}

/// An owner's place is its record's outputs folder and its project's id, not a path.
#[test]
fn an_owners_place_is_its_outputs_folder_and_its_project_id() {
    let record = session_index::SessionRecord {
        output_dir: "/o/amber".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/some/path".to_string(),
        ..Default::default()
    };
    assert_eq!(
        place_of(&record),
        runs_application::OwnerPlace {
            output_dir: "/o/amber".to_string(),
            project_id: "calm-otter".to_string()
        }
    );
}

/// An owner the session index holds no record of is read as another project's: the launch takes
/// the target project's config, not a folder beside nothing.
#[test]
fn an_owner_with_no_record_leaves_the_childs_outputs_to_the_target_projects_config() {
    use runs_application::ChildOutputs as _;
    let root = fixtures::root();
    let (mut outputs, project) = outputs_of(root.root(), None);
    outputs.places = Some(Arc::new(Placed(None)));
    let folder = outputs
        .output_dir(
            &angzarr_embedded::v1::Uuid::from_bytes([1; 16]),
            &launch_of(&project, "calm-otter", "kid"),
        )
        .expect("the target's default root");
    assert_eq!(
        std::path::Path::new(&folder),
        project.join("ctxloom").join("kid")
    );
}

/// A same-project child whose owner records no outputs folder is placed nowhere (empty, which the
/// session refuses `child-output-unplaced`), never by a config read.
#[test]
fn an_owner_with_no_outputs_folder_places_its_same_project_child_nowhere() {
    use runs_application::ChildOutputs as _;
    let root = fixtures::root();
    let (outputs, project) = outputs_of(root.root(), Some(("", "calm-otter")));
    assert_eq!(
        outputs.output_dir(
            &angzarr_embedded::v1::Uuid::from_bytes([1; 16]),
            &launch_of(&project, "calm-otter", "kid"),
        ),
        None
    );
}
