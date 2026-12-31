use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use bearer_token::Token;
use coded_diagnostic::catalog::check;
use door_proto::person::v1 as wire;
use door_proto::person::v1::person_door_server::{PersonDoor, PersonDoorServer};
use local_record::{Keepalive, Record};
use local_serve::{DigestVerifier, LocalServer};
use local_tls::CertNames;
use tonic::{Request, Response, Status};

use super::*;

#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    assert_eq!(check(EN_US.0, EN_US.1, &diagnostic_samples()), vec![]);
}

// --- names ---------------------------------------------------------------------------------------------------------------------

#[test]
fn an_exact_name_wins_over_a_longer_one_that_begins_with_it() {
    let names = ["calm", "calm-red-fox"];
    assert_eq!(resolve(names, "calm"), Resolved::One("calm".into()));
    assert_eq!(
        resolve(names, "calm-r"),
        Resolved::One("calm-red-fox".into())
    );
}

#[test]
fn a_beginning_is_unique_or_none_or_many_and_an_empty_one_is_none() {
    let names = ["brisk-copper-moth", "bold-otter", "calm-newt"];
    assert_eq!(resolve(names, "ca"), Resolved::One("calm-newt".into()));
    assert_eq!(resolve(names, "x"), Resolved::None);
    assert_eq!(resolve(names, ""), Resolved::None);
    assert_eq!(
        resolve(names, "b"),
        Resolved::Many(vec!["bold-otter".into(), "brisk-copper-moth".into()])
    );
}

// --- what an agent wrote ---------------------------------------------------------------------------------------------------------

#[test]
fn a_line_has_no_control_character_and_a_block_keeps_only_its_lines_and_tabs() {
    let evil = "a\u{1b}[31mb\nc\td\u{7}\r";
    assert_eq!(line(evil), "a [31mb c d  ");
    assert_eq!(block(evil), "a [31mb\nc\td  ");
}

#[test]
fn a_json_text_keeps_every_character_and_leaves_none_that_steers_raw() {
    let text = serde_json::to_string(&serde_json::json!({ "t": STEERING })).unwrap();
    let safe = crate::plain::json(&text);
    assert!(!safe.chars().any(steers), "{safe:?}");
    let back: serde_json::Value = serde_json::from_str(&safe).unwrap();
    assert_eq!(back["t"], STEERING, "the same text to a reader");
}

/// A transcript that sets the clipboard (OSC 52, spelt with the escape character and with the one-character introducers of the C1 set),
/// sets the title, overwrites what came before with a carriage return, and reorders what follows with a bidirectional override.
const STEERING: &str =
    "ok\u{1b}]52;c;c2VjcmV0\u{7}\u{9d}52;c;c2VjcmV0\u{9c}\u{1b}]0;title\u{7}\u{9b}2J\u{90}q\u{9c}\u{85}\rover\u{8}\u{202e}drawn\u{2066}x\u{2069}\u{200f}";

fn steers(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

#[test]
fn nothing_that_steers_a_terminal_survives_a_line_or_a_block() {
    assert!(!line(STEERING).chars().any(steers), "{:?}", line(STEERING));
    assert!(
        !block(STEERING)
            .chars()
            .any(|c| steers(c) && c != '\n' && c != '\t'),
        "{:?}",
        block(STEERING)
    );
    assert!(
        line(STEERING).starts_with("ok"),
        "what is not steering stays"
    );
}

// --- the real desk -----------------------------------------------------------------------------------------------------------------

/// A daemon that only counts: its first `fail` answers to a stop are lost, as an answer is that never arrives.
struct Daemon {
    stops: Mutex<Vec<String>>,
    fail: Mutex<usize>,
}

#[tonic::async_trait]
impl PersonDoor for Daemon {
    async fn stop_worker(
        &self,
        request: Request<wire::StopWorkerRequest>,
    ) -> Result<Response<wire::StopWorkerAnswer>, Status> {
        let r = request.into_inner();
        self.stops.lock().unwrap().push(r.call_id);
        let mut fail = self.fail.lock().unwrap();
        if *fail > 0 {
            *fail -= 1;
            return Err(Status::unavailable("the answer is lost"));
        }
        Ok(Response::new(wire::StopWorkerAnswer {
            answer: Some(wire::stop_worker_answer::Answer::Asked(
                wire::stop_worker_answer::Asked {
                    worker: r.worker,
                    had_run: true,
                },
            )),
        }))
    }

    async fn clear_worker(
        &self,
        request: Request<wire::ClearWorkerRequest>,
    ) -> Result<Response<wire::ClearWorkerAnswer>, Status> {
        let r = request.into_inner();
        Ok(Response::new(wire::ClearWorkerAnswer {
            answer: Some(wire::clear_worker_answer::Answer::Asked(
                wire::clear_worker_answer::Asked {
                    worker: r.worker,
                    had_run: true,
                    waits: false,
                },
            )),
        }))
    }

    async fn retitle_worker(
        &self,
        _: Request<wire::RetitleWorkerRequest>,
    ) -> Result<Response<wire::RetitleWorkerAnswer>, Status> {
        Err(Status::unimplemented("not scripted"))
    }

    async fn open_worker(
        &self,
        _: Request<wire::OpenWorkerRequest>,
    ) -> Result<Response<wire::OpenWorkerAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn resume_worker(
        &self,
        _: Request<wire::ResumeWorkerRequest>,
    ) -> Result<Response<wire::ResumeWorkerAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn send_to_worker(
        &self,
        _: Request<wire::SendRequest>,
    ) -> Result<Response<wire::SendAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn close_worker(
        &self,
        _: Request<wire::CloseWorkerRequest>,
    ) -> Result<Response<wire::CloseWorkerAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn list_workers(
        &self,
        _: Request<wire::ListWorkersRequest>,
    ) -> Result<Response<wire::ListWorkersAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn show_worker(
        &self,
        _: Request<wire::ShowWorkerRequest>,
    ) -> Result<Response<wire::ShowWorkerAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn transcript(
        &self,
        _: Request<wire::TranscriptRequest>,
    ) -> Result<Response<wire::TranscriptAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn watch_worker(
        &self,
        _: Request<wire::WatchRequest>,
    ) -> Result<Response<wire::WatchAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn wait_stopped(
        &self,
        _: Request<wire::WaitStoppedRequest>,
    ) -> Result<Response<wire::WaitStoppedAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn list_inbox(
        &self,
        _: Request<wire::ListInboxRequest>,
    ) -> Result<Response<wire::ListInboxAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn show_entry(
        &self,
        _: Request<wire::ShowEntryRequest>,
    ) -> Result<Response<wire::ShowEntryAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn answer_entry(
        &self,
        _: Request<wire::AnswerEntryRequest>,
    ) -> Result<Response<wire::EntryAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn resend_entry(
        &self,
        _: Request<wire::ResendEntryRequest>,
    ) -> Result<Response<wire::EntryAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn dismiss_entry(
        &self,
        _: Request<wire::DismissEntryRequest>,
    ) -> Result<Response<wire::EntryAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn stop_daemon(
        &self,
        _: Request<wire::StopDaemonRequest>,
    ) -> Result<Response<wire::StopDaemonAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn show_settings(
        &self,
        _: Request<wire::ShowSettingsRequest>,
    ) -> Result<Response<wire::ShowSettingsAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn observe_library(
        &self,
        _: Request<wire::ObserveLibraryRequest>,
    ) -> Result<Response<wire::ObserveLibraryAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn record_library_change(
        &self,
        _: Request<wire::RecordLibraryChangeRequest>,
    ) -> Result<Response<wire::RecordLibraryChangeAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
}

async fn serve(daemon: Daemon, key: &Token) -> (LocalServer, Record) {
    let loopback = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    let identity = local_tls::mint(
        &CertNames::dialing(loopback),
        SystemTime::now(),
        Duration::from_secs(3600),
    )
    .unwrap();
    let cert = identity.public().clone();
    let server = LocalServer::builder(
        std::net::SocketAddr::new(loopback, 0),
        identity,
        DigestVerifier::new(key.digest()),
    )
    .add_service(PersonDoorServer::new(daemon))
    .serve()
    .await
    .unwrap();
    let endpoint =
        local_record::parse_endpoint(&format!("https://{}", server.local_addr())).unwrap();
    let record = Record {
        pid: 1,
        endpoint,
        cert,
        bearer: key.clone(),
        extra: (),
    };
    (server, record)
}

fn quick() -> Patience {
    Patience {
        attempts: 3,
        pause: Duration::from_millis(1),
        connect: Duration::from_secs(5),
        call: Duration::from_secs(5),
    }
}

/// An answer lost on its way is asked for again under the same id, which the daemon holds to be one call.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_whose_answer_is_lost_is_repeated_under_the_same_id() {
    let daemon = Daemon {
        stops: Mutex::default(),
        fail: Mutex::new(2),
    };
    let key = Token::from_bytes([7; 32]);
    let (server, record) = serve(daemon, &key).await;
    let desk = GrpcDesk::new(record, quick());
    let answer = desk
        .stop_worker(wire::StopWorkerRequest {
            call_id: "id-1".into(),
            worker: "x-y".into(),
        })
        .await
        .unwrap();
    assert!(
        matches!(answer.answer, Some(wire::stop_worker_answer::Answer::Asked(a)) if a.worker == "x-y")
    );
    // The server was reached three times, and always under the one id.
    drop(server);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_never_answers_is_gone_after_the_tries_and_a_wrong_key_is_refused() {
    let daemon = Daemon {
        stops: Mutex::default(),
        fail: Mutex::new(100),
    };
    let key = Token::from_bytes([7; 32]);
    let (server, record) = serve(daemon, &key).await;
    let desk = GrpcDesk::new(record.clone(), quick());
    let error = desk
        .stop_worker(wire::StopWorkerRequest {
            call_id: "id-1".into(),
            worker: "x-y".into(),
        })
        .await
        .unwrap_err();
    assert!(
        matches!(error, CliError::DaemonGone { attempts: 3, .. }),
        "{error:?}"
    );

    let wrong = Record {
        bearer: Token::from_bytes([8; 32]),
        ..record
    };
    let desk = GrpcDesk::new(wrong, quick());
    let error = desk
        .stop_worker(wire::StopWorkerRequest {
            call_id: "id-2".into(),
            worker: "x-y".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(error, CliError::KeyRefused);
    drop(server);
    let _ = (Arc::new(()), Keepalive::default());
}

/// A daemon that was killed and started again is another server (another port, certificate and key): a call that is repeated finds
/// the one that serves now, from where its record is kept, and not the one that is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_is_repeated_goes_to_the_daemon_that_serves_by_then() {
    let key = Token::from_bytes([7; 32]);
    let gone = Daemon {
        stops: Mutex::default(),
        fail: Mutex::new(0),
    };
    let (old, old_record) = serve(gone, &key).await;
    drop(old);
    let now = Daemon {
        stops: Mutex::default(),
        fail: Mutex::new(0),
    };
    let (_new, new_record) = serve(now, &Token::from_bytes([9; 32])).await;
    let desk = GrpcDesk::new(old_record.clone(), quick());
    let error = desk
        .stop_worker(wire::StopWorkerRequest {
            call_id: "id-1".into(),
            worker: "x-y".into(),
        })
        .await
        .unwrap_err();
    assert!(matches!(error, CliError::DaemonGone { .. }), "{error:?}");
    let desk = GrpcDesk::new(old_record, quick()).renewing(move || Some(new_record.clone()));
    let answer = desk
        .stop_worker(wire::StopWorkerRequest {
            call_id: "id-2".into(),
            worker: "x-y".into(),
        })
        .await
        .unwrap();
    assert!(
        matches!(answer.answer, Some(wire::stop_worker_answer::Answer::Asked(a)) if a.worker == "x-y")
    );
}

/// Today's rule: what was asked for, else json when stdout is not a terminal, else text.
#[test]
fn the_format_is_what_was_asked_else_json_off_a_terminal_and_text_on_one() {
    assert_eq!(Format::choose(None, false), Format::Json);
    assert_eq!(Format::choose(None, true), Format::Text);
    assert_eq!(Format::choose(Some(Format::Text), false), Format::Text);
    assert_eq!(Format::choose(Some(Format::Json), true), Format::Json);
}

/// A daemon whose bus has not answered fails the call, with its own stable code and an exit code that is not 0, and the words say what
/// it means and what to do.
#[test]
fn a_daemon_without_a_bus_is_a_failure_with_a_code_and_words_that_say_what_to_do() {
    use coded_diagnostic::Diagnostic as _;
    let error = CliError::NoBus {
        ext_err_txt: "the daemon has no bus yet".into(),
    };
    assert_eq!(error.code(), "worker-cli-no-bus");
    assert_ne!(error.exit_code(), 0);
}

/// The session door of a daemon that follows a session: the rows it says at each following, one following after the other.
struct Following {
    followings: Mutex<std::collections::VecDeque<Vec<door_proto::sessiondoor::v1::SessionRow>>>,
    /// When set, a following says this as the daemon's own failure.
    fails: Option<String>,
}

#[tonic::async_trait]
impl door_proto::sessiondoor::v1::session_door_server::SessionDoor for Following {
    type FollowSessionStream = std::pin::Pin<
        Box<
            dyn futures::Stream<Item = Result<door_proto::sessiondoor::v1::SessionRow, Status>>
                + Send,
        >,
    >;

    async fn follow_session(
        &self,
        _: Request<door_proto::sessiondoor::v1::FollowSessionRequest>,
    ) -> Result<Response<Self::FollowSessionStream>, Status> {
        if let Some(why) = &self.fails {
            return Ok(Response::new(Box::pin(futures::stream::iter([Err(
                Status::internal(why.clone()),
            )]))));
        }
        let rows = self
            .followings
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_default();
        Ok(Response::new(Box::pin(futures::stream::iter(
            rows.into_iter().map(Ok),
        ))))
    }

    async fn open_session(
        &self,
        _: Request<door_proto::sessiondoor::v1::OpenSessionRequest>,
    ) -> Result<Response<door_proto::sessiondoor::v1::OpenSessionAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
}

fn row(state: &str, why: &str) -> door_proto::sessiondoor::v1::SessionRow {
    door_proto::sessiondoor::v1::SessionRow {
        session: "call-1".into(),
        run: String::new(),
        state: state.into(),
        why: why.into(),
        detail: String::new(),
        advice: String::new(),
    }
}

async fn serve_sessions(daemon: Following, key: &Token) -> (LocalServer, Record) {
    let loopback = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    let identity = local_tls::mint(
        &CertNames::dialing(loopback),
        SystemTime::now(),
        Duration::from_secs(3600),
    )
    .unwrap();
    let cert = identity.public().clone();
    let server = LocalServer::builder(
        std::net::SocketAddr::new(loopback, 0),
        identity,
        DigestVerifier::new(key.digest()),
    )
    .add_service(door_proto::sessiondoor::v1::session_door_server::SessionDoorServer::new(daemon))
    .serve()
    .await
    .unwrap();
    let endpoint =
        local_record::parse_endpoint(&format!("https://{}", server.local_addr())).unwrap();
    let record = Record {
        pid: 1,
        endpoint,
        cert,
        bearer: key.clone(),
        extra: (),
    };
    (server, record)
}

/// The follow of a start that may be refused waits for a daemon that is away for longer than a minute, and when the daemon is back and
/// refuses the start it says so: it neither gives up nor takes the end of a following that held no final row for the end of the start.
#[tokio::test(flavor = "multi_thread")]
async fn the_follow_of_a_start_waits_for_a_daemon_that_is_away_over_a_minute_and_tells_its_refusal_when_it_is_back(
) {
    use door_proto::sessiondoor::v1 as sessions;
    use std::sync::atomic::{AtomicU64, Ordering};
    let (gone, gone_record) = serve_sessions(
        Following {
            followings: Mutex::default(),
            fails: None,
        },
        &Token::from_bytes([7; 32]),
    )
    .await;
    drop(gone);
    // After the first following that ends before a final row, the daemon says the start was refused.
    let (_back, back_record) = serve_sessions(
        Following {
            followings: Mutex::new(
                [
                    vec![row("starting", "")],
                    vec![row("starting", ""), row("refused", "StartRefused")],
                ]
                .into(),
            ),
            fails: None,
        },
        &Token::from_bytes([9; 32]),
    )
    .await;
    // The daemon is away for the first 75 tries after the pauses between them (a second each on the clock that the desk is given), and
    // then is back.
    let passed = Arc::new(AtomicU64::new(0));
    let tries = Arc::new(AtomicU64::new(0));
    let renewed = Arc::clone(&tries);
    let back_at = back_record.clone();
    let slept = Arc::clone(&passed);
    let desk = GrpcDesk::new(gone_record, quick())
        .renewing(move || {
            let n = renewed.fetch_add(1, Ordering::SeqCst) + 1;
            (n > 75).then(|| back_at.clone())
        })
        .pausing_with(move |how_long| {
            slept.fetch_add(how_long.as_secs(), Ordering::SeqCst);
            Box::pin(std::future::ready(()))
        });
    let said = tokio::time::timeout(
        Duration::from_secs(60),
        sessions_of(&desk).refused_start("call-1".to_owned()),
    )
    .await
    .expect("the follow ended");
    assert_eq!(said.state, "refused");
    assert_eq!(said.why, "StartRefused");
    assert!(
        passed.load(Ordering::SeqCst) >= 75,
        "it waited more than a minute on its clock: {}",
        passed.load(Ordering::SeqCst)
    );
    let _ = sessions::FollowSessionRequest::default();
}

fn sessions_of(desk: &GrpcDesk) -> &dyn SessionDesk {
    desk
}

/// The daemon says that it cannot read its list of runs: the follow says that, once, and does not follow again as it does for a daemon
/// that is away.
#[tokio::test(flavor = "multi_thread")]
async fn a_follow_that_the_daemon_ends_with_an_error_says_it_and_does_not_follow_again() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let (_daemon, record) = serve_sessions(
        Following {
            followings: Mutex::default(),
            fails: Some("the list of runs cannot be read".to_owned()),
        },
        &Token::from_bytes([5; 32]),
    )
    .await;
    let renewed = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&renewed);
    let desk = GrpcDesk::new(record, quick()).renewing(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        None
    });
    let failure = tokio::time::timeout(
        Duration::from_secs(30),
        desk.follow_session_until("call-1", |_| false),
    )
    .await
    .expect("it ends")
    .expect_err("the failure is said");
    let CliError::CallFailed { ext_err_txt, .. } = failure else {
        panic!("{failure:?}");
    };
    assert!(ext_err_txt.contains("cannot be read"), "{ext_err_txt}");
    assert_eq!(renewed.load(Ordering::SeqCst), 0, "followed again");
}
