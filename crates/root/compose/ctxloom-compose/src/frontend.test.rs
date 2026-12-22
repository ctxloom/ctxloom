//! The frontend's wiring, its pure parts: what a report is on the wire,
//! what its holding came to, what the daemon reads back of the reports, and
//! what a prepared session's end says on its watch.

use daemon_proto::v1;
use prost::Message;
use run_control::frontend::Report;
use run_ports::{Delivery, Launch, LaunchKind, Stdio, TurnCommand};

use super::{external_id_of, refused_by_revision, report_book, reported_of, StopCause};

const RUN: &str = "0195f0a4-7b1e-7000-8000-000000000001";
const SESSION: &str = "0195f0a4-7b1e-7000-8000-000000000002";

fn launch() -> Launch {
    let mut command = TurnCommand::new("/bin/claude");
    command.cwd = Some("/work/checkout".to_string());
    let mut launch = Launch::new(LaunchKind::Terminal, "claude-code", Stdio::Inherit, command);
    launch.at.run = RUN.to_string();
    launch.at.session = SESSION.to_string();
    launch.at.harp = "amber-quiet-heron".to_string();
    launch.at.incarnation = 1;
    launch.session_lock = "/home/u/.ctxloom/projects/p-1/locks/amber-quiet-heron.lock".to_string();
    launch
}

/// The fact a book carries: its type, its key and its payload.
fn fact_of(book: &angzarr_embedded::v1::ReferenceBook) -> (String, String, Vec<u8>) {
    let page = book.page.clone().expect("a fact page");
    let Some(angzarr_embedded::v1::fact_page::Provenance::External(origin)) = page.provenance
    else {
        panic!("an external origin")
    };
    let payload = page.payload.expect("a payload");
    (payload.type_url, origin.external_id, payload.value.to_vec())
}

/// Each frontend report becomes a fact on its run's stream with the type, payload and key the launcher itself uses, so a resend is a duplicate.
#[test]
fn each_report_is_its_run_s_fact_keyed_as_the_launcher_keys_its_own() {
    let started = report_book(&launch(), &Report::Started { pid: 4242 }).unwrap();
    let (url, key, bytes) = fact_of(&started);
    assert!(url.ends_with(".RecordRunnerStarted"), "{url}");
    assert_eq!(key, format!("started:{RUN}"));
    let wire =
        <runs::RecordRunnerStarted as angzarr_embedded::markup::DomainMessage>::Wire::decode(
            bytes.as_slice(),
        )
        .unwrap();
    assert_eq!(wire.pid, 4242);
    assert_eq!(wire.runtime, "claude-code");
    assert_eq!(wire.workspace, "/work/checkout");
    let exited = report_book(
        &launch(),
        &Report::Exited {
            code: None,
            signal: Some(15),
        },
    )
    .unwrap();
    let (url, key, bytes) = fact_of(&exited);
    assert!(url.ends_with(".RecordRunExited"), "{url}");
    assert_eq!(key, format!("exit:{RUN}"));
    let wire = <runs::RecordRunExited as angzarr_embedded::markup::DomainMessage>::Wire::decode(
        bytes.as_slice(),
    )
    .unwrap();
    assert_eq!((wire.code, wire.signal), (0, 15));
    let failed = report_book(
        &launch(),
        &Report::NotStarted {
            deterministic: true,
            detail: "held".to_string(),
        },
    )
    .unwrap();
    let (url, key, _) = fact_of(&failed);
    assert!(url.ends_with(".RecordLaunchFailed"), "{url}");
    assert_eq!(key, format!("launch-failed:{RUN}"));
    for book in [started, exited, failed] {
        assert_eq!(book.cover.expect("a cover").aggregate, runs::RUN_DOMAIN);
    }
}

/// A run or session id that is no UUID makes no report, since it would land on the nil UUID's stream, and the frontend is told it was lost.
#[test]
fn a_report_of_a_run_or_session_id_that_is_no_uuid_is_not_made() {
    let started = Report::Started { pid: 1 };
    for bad in ["not a uuid", "", "00000000-0000-0000-0000-000000000000"] {
        let mut run = launch();
        run.at.run = bad.to_string();
        assert!(report_book(&run, &started).is_err(), "run {bad:?}");
        let mut session = launch();
        session.at.session = bad.to_string();
        assert!(report_book(&session, &started).is_err(), "session {bad:?}");
    }
}

/// What a report's single attempt came to (delivered, held, or lost) is what the frontend is told.
#[test]
fn a_reports_holding_is_what_the_frontend_is_told() {
    use run_control::frontend::Reported;
    use runs_application::{Kept, NotHeld, Outcome, Why};
    let kept = |outcome| Kept {
        external_id: "started:r".to_string(),
        outcome,
    };
    assert_eq!(
        reported_of(Some(&kept(Outcome::Delivered(Delivery::Duplicate)))),
        Reported::Delivered(Delivery::Duplicate)
    );
    assert_eq!(
        reported_of(Some(&kept(Outcome::Held(Why::Unreached {
            why: "no daemon".to_string()
        })))),
        Reported::Held {
            why: "no daemon".to_string()
        }
    );
    let Reported::Held { why } = reported_of(Some(&kept(Outcome::Held(Why::Older {
        daemon: "v0.1.0-a".to_string(),
        own: "v0.2.0-b".to_string(),
    })))) else {
        panic!("held");
    };
    assert!(
        why.contains("v0.1.0-a") && why.contains("v0.2.0-b"),
        "{why}"
    );
    assert!(matches!(
        reported_of(Some(&kept(Outcome::HeldBehind))),
        Reported::Held { .. }
    ));
    assert!(matches!(
        reported_of(Some(&kept(Outcome::NotHeld(NotHeld::Foreign)))),
        Reported::Lost { .. }
    ));
    assert!(matches!(reported_of(None), Reported::Lost { .. }));
}

/// A report's external id is read back from its command book, and an empty book has none.
#[test]
fn a_reports_external_id_is_its_books() {
    let book = report_book(&launch(), &Report::Started { pid: 7 }).unwrap();
    assert_eq!(external_id_of(&book), format!("started:{RUN}"));
    assert_eq!(
        external_id_of(&angzarr_embedded::v1::ReferenceBook::default()),
        ""
    );
}

/// A frontend stopped at the daemon's ask says so with the stopped-by-daemon notice.
#[test]
fn a_frontend_says_why_it_stopped() {
    assert!(matches!(
        StopCause::Asked.notice(),
        library_application::Notice::StoppedByDaemon
    ));
}

/// A watch the daemon refuses over the revision of what the frontend offers is a loud notice
/// naming the refusal's code; a refusal of any other kind (a run this daemon does not know) and a
/// failed call are not about the offer, and are not that notice.
#[test]
fn a_watch_refused_over_the_offer_is_a_notice_naming_the_refusal() {
    use daemon_ports::{Any, Called};
    let accepts = daemon_api_contract::accepts();
    let newer = Called::Refused {
        code: 9,
        refusal: Any::from_msg(&v1::ClientRevisionNewer {
            package: "ctxloom.sessions.v99".to_string(),
            current: 1,
            accepts: accepts.clone(),
        })
        .unwrap(),
    };
    let unliftable = Called::Refused {
        code: 9,
        refusal: Any::from_msg(&v1::ClientRevisionUnliftable {
            package: "ctxloom.v1".to_string(),
            floor: 2,
            accepts,
        })
        .unwrap(),
    };
    for (called, code) in [
        (newer, "daemon-api-contract-client-revision-newer"),
        (unliftable, "daemon-api-contract-client-revision-unliftable"),
    ] {
        let notice = refused_by_revision(&called).expect("a notice");
        assert!(matches!(
            notice,
            library_application::Notice::FollowRefused { .. }
        ));
        let text = coded_diagnostic::Report::of(&notice).to_string();
        assert!(text.contains(code), "{text}");
    }
    let not_found = Called::Refused {
        code: 5,
        refusal: Any::from_msg(&v1::RunNotFound {
            name: "runs/none".to_string(),
        })
        .unwrap(),
    };
    assert!(refused_by_revision(&not_found).is_none());
    assert!(refused_by_revision(&Called::Unauthenticated).is_none());
}

fn waiting_ask(name: &str) -> v1::Approval {
    v1::Approval {
        name: format!("projects/calm-quiet-heron/approvals/{name}"),
        child: "projects/calm-quiet-heron/sessions/brisk-copper-moth".to_string(),
        tool_name: "Bash".to_string(),
        state: "waiting".to_string(),
        ..v1::Approval::default()
    }
}

fn asks_record(wiring: &crate::Wiring) -> String {
    wiring
        .fs()
        .read_to_string(&wiring.home().join("test-frontend-asks"))
        .unwrap_or_default()
}

/// Each new waiting ask rings the bell once and is recorded, followed by the look; the same asks again ring nothing and record only another look.
#[test]
fn test_a_look_rings_the_bell_once_for_each_new_ask_and_records_it_then_the_look() {
    let world = crate::fixtures::World::new("asks");
    let wiring = world.wiring();
    crate::fixtures::mkdirs(wiring.home());
    let mut told = crate::frontend_asks::AsksTold::default();
    let mut rung = 0;
    let asks = [waiting_ask("ask-a-b"), waiting_ask("ask-c-d")];

    super::tell_news(&mut told, &asks, &wiring, || rung += 1);
    assert_eq!(rung, 2);
    assert_eq!(asks_record(&wiring), "told ask-a-b\ntold ask-c-d\nlook\n");

    // The same asks again: no bell, the look recorded after the rest.
    super::tell_news(&mut told, &asks, &wiring, || rung += 1);
    assert_eq!(rung, 2);
    assert_eq!(
        asks_record(&wiring),
        "told ask-a-b\ntold ask-c-d\nlook\nlook\n"
    );
}

/// The frontend's watch of its run names the holder of the lease it took, so the daemon counts the stream as the frontend's life; and it resumes from where it left off.
#[test]
fn the_frontends_watch_names_the_holder_of_its_lease() {
    let request = super::watching("projects/p/runs/r-1", 7, "frontend:4242");
    assert_eq!(
        request,
        v1::WatchRunRequest {
            name: "projects/p/runs/r-1".to_string(),
            from_position: 7,
            holder: "frontend:4242".to_string(),
        }
    );
}

/// A watch that says the run's end, and nothing after.
struct Ends(Option<v1::RunEvent>);

impl daemon_ports::RunEvents for Ends {
    fn next(&mut self) -> daemon_ports::NextEvent<'_> {
        let event = self.0.take().map(Ok);
        Box::pin(async move { event })
    }
}

/// What the frontend said, and whether its TUI was asked to stop, once its watch told it the
/// run's end while its TUI ran (or did not).
async fn heard_the_end(running: bool) -> (Vec<library_application::Notice>, bool) {
    let stop = host_launcher::Stop::new();
    let stopped = std::sync::Mutex::new(None);
    let followed = std::sync::Mutex::new(super::Followed::default());
    let tui = super::Tui {
        harp: "amber-quiet-heron".to_string(),
        running: std::sync::Arc::new(running.into()),
    };
    let mut never: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> =
        Box::pin(std::future::pending());
    let events = Ends(Some(v1::RunEvent {
        position: 9,
        event: Some(v1::run_event::Event::End(v1::RunEnd::default())),
    }));
    let over = super::heard_out(
        Box::new(events),
        (&stop, &stopped),
        &mut never,
        (&followed, &mut run_control::client::Pages::default()),
        &tui,
    )
    .await;
    assert!(over, "the run's end ends its watch");
    let followed = followed.into_inner().unwrap();
    assert!(followed.end.is_some(), "the end is kept");
    (followed.notices, stop.is_requested())
}

/// A run that ends while its TUI still runs is said, and the TUI is left running: stopping it
/// could lose the human's work.
#[tokio::test]
async fn a_run_that_ends_under_a_live_tui_is_said_and_the_tui_is_left_running() {
    let (notices, stopped) = heard_the_end(true).await;
    assert!(
        matches!(
            notices.as_slice(),
            [library_application::Notice::RunEndedUnderTerminal { harp }] if harp == "amber-quiet-heron"
        ),
        "{} notices",
        notices.len()
    );
    assert!(!stopped, "the TUI is not asked to stop");
}

/// A run's normal end, heard once its TUI has exited, says nothing new.
#[tokio::test]
async fn a_run_that_ends_after_its_tui_says_nothing() {
    let (notices, stopped) = heard_the_end(false).await;
    assert!(notices.is_empty(), "{} notices", notices.len());
    assert!(!stopped);
}

/// A run is over when its session is ended, or in a state the daemon cannot prove, at that run's
/// incarnation, or is at a later one; a live session, or one not yet told of the run, is not.
#[test]
fn a_run_is_over_when_its_session_is_no_longer_live_on_it() {
    use v1::session::State;
    let session = |state: State, incarnation| v1::Session {
        state: state as i32,
        incarnation,
        ..v1::Session::default()
    };
    assert!(super::over_at(&session(State::Ended, 2), 2));
    assert!(super::over_at(&session(State::Unknown, 2), 2));
    assert!(super::over_at(&session(State::Live, 3), 2));
    assert!(!super::over_at(&session(State::Live, 2), 2));
    assert!(!super::over_at(&session(State::Unspecified, 2), 2));
    assert!(!super::over_at(&session(State::Ended, 1), 2));
}

/// What the frontend shows on the terminal under a live TUI is words and what to do, never a code.
#[test]
fn a_notice_shown_under_the_tui_is_in_words() {
    let shown = super::words_of(&library_application::Notice::RunEndedUnderTerminal {
        harp: "amber-quiet-heron".to_string(),
    });
    assert!(
        shown.contains(
            "ctxloom no longer follows this session: its run has ended, though the engine is still open here. Messages and stops sent to it will not arrive."
        ),
        "{shown}"
    );
    assert!(
        shown.contains(
            "Finish here and exit, then `ctxloom run --session amber-quiet-heron` to continue this session."
        ),
        "{shown}"
    );
    assert!(!shown.contains("library-application-"), "{shown}");
}

fn run_not_found() -> daemon_ports::Called {
    daemon_ports::Called::Refused {
        code: 5,
        refusal: daemon_ports::Any::from_msg(&v1::RunNotFound {
            name: "projects/p/runs/r-1".to_string(),
        })
        .unwrap(),
    }
}

/// What `follow_via` did over `answers`, one for each time it opened the watch
/// (the last repeated): how many times it opened, and what it left in `followed`.
async fn followed_over(
    answers: Vec<Option<Result<Box<dyn daemon_ports::RunEvents>, daemon_ports::Called>>>,
) -> (usize, super::Followed) {
    let stop = host_launcher::Stop::new();
    let stopped = std::sync::Mutex::new(None);
    let followed = std::sync::Mutex::new(super::Followed::default());
    let tui = super::Tui {
        harp: "amber-quiet-heron".to_string(),
        running: std::sync::Arc::new(false.into()),
    };
    let over = super::Over::default();
    let opened = std::sync::atomic::AtomicUsize::new(0);
    let answers = std::sync::Mutex::new(
        answers
            .into_iter()
            .collect::<std::collections::VecDeque<_>>(),
    );
    let open = |_from: u64| {
        opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut answers = answers.lock().unwrap();
        // The last answer stays.
        let next = if answers.len() > 1 {
            answers.pop_front().unwrap()
        } else {
            match answers.front() {
                Some(Some(Err(called))) => Some(Err(called.clone())),
                _ => answers.pop_front().unwrap_or(None),
            }
        };
        std::future::ready(next)
    };
    super::follow_via(
        open,
        super::Backoff::new(
            std::time::Duration::from_millis(1),
            std::time::Duration::from_millis(1),
        ),
        (&stop, &stopped),
        (&over, &tui),
        &followed,
    )
    .await;
    (
        opened.load(std::sync::atomic::Ordering::SeqCst),
        followed.into_inner().unwrap(),
    )
}

/// B3: a new daemon whose board does not know the run yet is asked again, and the run it then
/// knows is followed to its end: the terminal does not stop following on the first "not found".
#[tokio::test(start_paused = true)]
async fn a_run_a_new_daemon_does_not_know_yet_is_followed_once_it_does() {
    let ends = Ends(Some(v1::RunEvent {
        position: 1,
        event: Some(v1::run_event::Event::End(v1::RunEnd::default())),
    }));
    let (opened, followed) = followed_over(vec![
        Some(Err(run_not_found())),
        Some(Err(run_not_found())),
        Some(Ok(Box::new(ends))),
    ])
    .await;
    assert_eq!(opened, 3);
    assert!(followed.end.is_some(), "the run's end is heard");
    assert!(followed.notices.is_empty());
}

/// B3: a run the daemon never comes to know ends the retry, after the bound, and is said.
#[tokio::test(start_paused = true)]
async fn a_run_the_daemon_never_knows_ends_the_retry_after_the_bound_and_is_said() {
    let (opened, followed) = followed_over(vec![Some(Err(run_not_found()))]).await;
    assert_eq!(opened as u32, super::UNKNOWN_RUN_TRIES);
    assert!(
        matches!(
            followed.notices.as_slice(),
            [library_application::Notice::FollowNotFound { .. }]
        ),
        "{} notices",
        followed.notices.len()
    );
}

/// B3: another refusal stays as it was: nothing more is said of the run, and nothing is retried.
#[tokio::test(start_paused = true)]
async fn another_refusal_of_the_watch_ends_it_with_no_retry() {
    let other = daemon_ports::Called::Refused {
        code: 3,
        refusal: daemon_ports::Any::from_msg(&v1::ProjectUnknown::default()).unwrap(),
    };
    let (opened, followed) = followed_over(vec![Some(Err(other))]).await;
    assert_eq!(opened, 1);
    assert!(followed.notices.is_empty());
}

/// B4: a daemon that refuses this frontend's watches refuses each of them (the run's, the asks',
/// the feed's): the person is told once while the command runs, in words first and then the full
/// coded report after them (the scenario in `cli/daemon_compat.feature` reads both codes).
#[test]
fn a_refused_watch_is_said_once_in_words_then_the_code() {
    let followed = std::sync::Mutex::new(super::Followed::default());
    let refused = || {
        super::refused_by_revision(&daemon_ports::Called::Refused {
            code: 9,
            refusal: daemon_ports::Any::from_msg(&v1::ClientRevisionNewer {
                package: "ctxloom.sessions.v99".to_string(),
                current: 1,
                accepts: daemon_api_contract::accepts(),
            })
            .unwrap(),
        })
        .expect("a refusal over the offer")
    };
    let shown = super::refusal_words(&followed, refused()).expect("the first is said");
    let words = shown.find("this terminal no longer follows its session");
    let code = shown.find("library-application-notice-follow-refused");
    assert!(
        words.is_some() && code.is_some() && words < code,
        "words, then the code: {shown}"
    );
    assert!(shown.contains("ctxloom daemon stop"), "{shown}");
    assert!(
        shown.contains("daemon-api-contract-client-revision-newer"),
        "the nested code stays: {shown}"
    );
    assert_eq!(super::refusal_words(&followed, refused()), None);
    assert_eq!(followed.into_inner().unwrap().notices.len(), 1);
}

/// A person who exits the TUI while the watch waits out a backoff is not kept waiting on it:
/// the wait is raced against the TUI's end (paused time: a wait not raced shows as the hour).
#[tokio::test(start_paused = true)]
async fn a_backoff_wait_ends_when_the_tui_is_over() {
    let stop = host_launcher::Stop::new();
    let stopped = std::sync::Mutex::new(None);
    let followed = std::sync::Mutex::new(super::Followed::default());
    let tui = super::Tui {
        harp: "amber-quiet-heron".to_string(),
        running: std::sync::Arc::new(false.into()),
    };
    let over = super::Over::default();
    let asked = std::cell::Cell::new(0);
    let open = |_from: u64| {
        asked.set(asked.get() + 1);
        std::future::ready(Some(Err(run_not_found())))
    };
    let began = tokio::time::Instant::now();
    tokio::join!(
        super::follow_via(
            open,
            super::Backoff::new(
                std::time::Duration::from_secs(3600),
                std::time::Duration::from_secs(3600),
            ),
            (&stop, &stopped),
            (&over, &tui),
            &followed,
        ),
        async {
            tokio::task::yield_now().await;
            over.set();
        }
    );
    assert!(
        began.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
    // Asked once more after the exit: a daemon back by then still tells the run's last word.
    assert_eq!(asked.get(), 2);
}
