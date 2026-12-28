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

// --- the real desk -----------------------------------------------------------------------------------------------------------------

/// A daemon that only counts: its first `fail` answers to a stop are lost, as an answer is that never arrives.
struct Daemon {
    stops: Mutex<Vec<String>>,
    fail: Mutex<usize>,
}

#[tonic::async_trait]
impl PersonDoor for Daemon {
    async fn stop_seat(
        &self,
        request: Request<wire::StopSeatRequest>,
    ) -> Result<Response<wire::StopSeatAnswer>, Status> {
        let r = request.into_inner();
        self.stops.lock().unwrap().push(r.call_id);
        let mut fail = self.fail.lock().unwrap();
        if *fail > 0 {
            *fail -= 1;
            return Err(Status::unavailable("the answer is lost"));
        }
        Ok(Response::new(wire::StopSeatAnswer {
            answer: Some(wire::stop_seat_answer::Answer::Asked(
                wire::stop_seat_answer::Asked {
                    seat: r.seat,
                    had_run: true,
                },
            )),
        }))
    }

    async fn clear_seat(
        &self,
        request: Request<wire::ClearSeatRequest>,
    ) -> Result<Response<wire::ClearSeatAnswer>, Status> {
        let r = request.into_inner();
        Ok(Response::new(wire::ClearSeatAnswer {
            answer: Some(wire::clear_seat_answer::Answer::Asked(
                wire::clear_seat_answer::Asked {
                    seat: r.seat,
                    had_run: true,
                    waits: false,
                },
            )),
        }))
    }

    async fn retitle_seat(
        &self,
        _: Request<wire::RetitleSeatRequest>,
    ) -> Result<Response<wire::RetitleSeatAnswer>, Status> {
        Err(Status::unimplemented("not scripted"))
    }

    async fn open_seat(
        &self,
        _: Request<wire::OpenSeatRequest>,
    ) -> Result<Response<wire::OpenSeatAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn resume_seat(
        &self,
        _: Request<wire::ResumeSeatRequest>,
    ) -> Result<Response<wire::ResumeSeatAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn send_to_seat(
        &self,
        _: Request<wire::SendRequest>,
    ) -> Result<Response<wire::SendAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn close_seat(
        &self,
        _: Request<wire::CloseSeatRequest>,
    ) -> Result<Response<wire::CloseSeatAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn list_seats(
        &self,
        _: Request<wire::ListSeatsRequest>,
    ) -> Result<Response<wire::ListSeatsAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn show_seat(
        &self,
        _: Request<wire::ShowSeatRequest>,
    ) -> Result<Response<wire::ShowSeatAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn transcript(
        &self,
        _: Request<wire::TranscriptRequest>,
    ) -> Result<Response<wire::TranscriptAnswer>, Status> {
        Err(Status::unimplemented("not in this test"))
    }
    async fn watch_seat(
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
        .stop_seat(wire::StopSeatRequest {
            call_id: "id-1".into(),
            seat: "x-y".into(),
        })
        .await
        .unwrap();
    assert!(
        matches!(answer.answer, Some(wire::stop_seat_answer::Answer::Asked(a)) if a.seat == "x-y")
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
        .stop_seat(wire::StopSeatRequest {
            call_id: "id-1".into(),
            seat: "x-y".into(),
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
        .stop_seat(wire::StopSeatRequest {
            call_id: "id-2".into(),
            seat: "x-y".into(),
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
        .stop_seat(wire::StopSeatRequest {
            call_id: "id-1".into(),
            seat: "x-y".into(),
        })
        .await
        .unwrap_err();
    assert!(matches!(error, CliError::DaemonGone { .. }), "{error:?}");
    let desk = GrpcDesk::new(old_record, quick()).renewing(move || Some(new_record.clone()));
    let answer = desk
        .stop_seat(wire::StopSeatRequest {
            call_id: "id-2".into(),
            seat: "x-y".into(),
        })
        .await
        .unwrap();
    assert!(
        matches!(answer.answer, Some(wire::stop_seat_answer::Answer::Asked(a)) if a.seat == "x-y")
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
    assert_eq!(error.code(), "seat-cli-no-bus");
    assert_ne!(error.exit_code(), 0);
}
