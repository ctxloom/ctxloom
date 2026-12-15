//! The client against a fake daemon on a loopback TLS port: the pinned
//! certificate, the bearer it presents, each outcome read back.

use std::time::Duration;

use angzarr_embedded::v1::DeliveryOutcome;
use angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::{
    CommandHandlerCoordinatorService, CommandHandlerCoordinatorServiceServer,
};
use angzarr_proto_transport_distributed::v1::{
    command_result, command_sync_result, Accepted, AcceptedSync, CommandResult, CommandSyncResult,
    HandleSyncRequest, RecordSyncRequest,
};
use daemon_ports::{Called, DaemonApi};
use daemon_proto::service::ctxloom_server::{Ctxloom, CtxloomServer};
use daemon_proto::{v1, Packages};
use prost::{Message, Name};
use run_ports::{CommandSink, Delivery, Discovery, HeldCommand, Token};
use tonic::codegen::Bytes;
use tonic::transport::{Identity, Server, ServerTlsConfig};
use tonic::{Code, Request, Response, Status};

use super::{DaemonClient, RpcStatus};

/// What the client under test offers every daemon it calls.
const OFFER: &str = "ctxloom.v1,ctxloom.sessions.v1";

fn offer() -> Packages {
    Packages::read(OFFER).unwrap()
}

/// The `ctxloom-api` offer `request` carries.
fn offered<T>(request: &Request<T>) -> String {
    request
        .metadata()
        .get(daemon_proto::API_METADATA)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

fn token(byte: u8) -> Token {
    Token::from_bytes([byte; 32])
}

/// The warning the fake stands by, its `why` arg `why`.
fn standing(why: &str) -> v1::Notice {
    v1::Notice {
        code: "daemon-api-start-up-incomplete".to_string(),
        args: vec![v1::NeedArg {
            name: "why".to_string(),
            value: why.to_string(),
        }],
        text: String::new(),
    }
}

/// The read notice a session read of a projection behind carries.
fn as_of_notice() -> v1::Notice {
    v1::Notice {
        code: "daemon-api-as-of".to_string(),
        ..v1::Notice::default()
    }
}

/// `metadata` carrying the daemon's warnings (OD-55): the standing one,
/// named `why`, and a value that is no notice, passed over.
fn warned(metadata: &mut tonic::metadata::MetadataMap, why: &str) {
    let key = daemon_proto::WARNING_METADATA;
    metadata.append_bin(
        key,
        tonic::metadata::MetadataValue::from_bytes(&standing(why).encode_to_vec()),
    );
    metadata.append_bin(key, tonic::metadata::MetadataValue::from_bytes(&[0xff]));
}

/// A daemon that answers the bearer it was made with, and refuses a stop.
struct Fake {
    bearer: String,
}

impl Fake {
    /// Admits the bearer, and refuses a call that offers no packages as the
    /// daemon does.
    fn admit<T>(&self, request: &Request<T>) -> Result<(), Status> {
        let presented = request
            .metadata()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if presented != format!("Bearer {}", self.bearer) {
            return Err(Status::unauthenticated(""));
        }
        match offered(request).is_empty() {
            false => Ok(()),
            true => Err(Status::failed_precondition("no offer")),
        }
    }
}

#[tonic::async_trait]
impl Ctxloom for Fake {
    async fn get_daemon(
        &self,
        request: Request<v1::GetDaemonRequest>,
    ) -> Result<Response<v1::Daemon>, Status> {
        self.admit(&request)?;
        let endpoint = offered(&request);
        let mut response = Response::new(v1::Daemon {
            name: request.into_inner().name,
            pid: 99,
            endpoint,
            ..v1::Daemon::default()
        });
        warned(response.metadata_mut(), "answered");
        Ok(response)
    }

    async fn get_trust(
        &self,
        request: Request<v1::GetTrustRequest>,
    ) -> Result<Response<v1::Trust>, Status> {
        self.admit(&request)?;
        let etag = offered(&request);
        Ok(Response::new(v1::Trust {
            name: request.into_inner().name,
            trusted: true,
            etag,
            ..v1::Trust::default()
        }))
    }

    async fn create_approval(
        &self,
        request: Request<v1::CreateApprovalRequest>,
    ) -> Result<Response<v1::Approval>, Status> {
        self.admit(&request)?;
        let asked = request.into_inner();
        Ok(Response::new(v1::Approval {
            name: format!("{}/{}", asked.parent, asked.tool_name),
            ..v1::Approval::default()
        }))
    }

    async fn list_approvals(
        &self,
        request: Request<v1::ListApprovalsRequest>,
    ) -> Result<Response<v1::ListApprovalsResponse>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::ListApprovalsResponse {
            approvals: vec![v1::Approval {
                name: request.into_inner().parent,
                ..v1::Approval::default()
            }],
            ..v1::ListApprovalsResponse::default()
        }))
    }

    async fn answer_approval(
        &self,
        request: Request<v1::AnswerApprovalRequest>,
    ) -> Result<Response<v1::AnswerApprovalResponse>, Status> {
        self.admit(&request)?;
        let asked = request.into_inner();
        Ok(Response::new(v1::AnswerApprovalResponse {
            approval: Some(v1::Approval {
                name: asked.name,
                state: asked.option,
                ..v1::Approval::default()
            }),
            ..v1::AnswerApprovalResponse::default()
        }))
    }

    async fn wait_approval(
        &self,
        request: Request<v1::WaitApprovalRequest>,
    ) -> Result<Response<v1::Approval>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::Approval {
            name: request.into_inner().name,
            ..v1::Approval::default()
        }))
    }

    async fn redeliver_context(
        &self,
        request: Request<v1::RedeliverContextRequest>,
    ) -> Result<Response<v1::RedeliveredContext>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::RedeliveredContext {
            context: request.into_inner().carried_by,
            ..v1::RedeliveredContext::default()
        }))
    }

    async fn deliver_hook_context(
        &self,
        request: Request<v1::DeliverHookContextRequest>,
    ) -> Result<Response<v1::HookContext>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::HookContext {
            context: request.into_inner().carried_by,
            ..v1::HookContext::default()
        }))
    }

    async fn acknowledge_hook_delivery(
        &self,
        request: Request<v1::AcknowledgeHookDeliveryRequest>,
    ) -> Result<Response<v1::HookDeliveryAcknowledged>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::HookDeliveryAcknowledged {
            delivered: request.into_inner().message_ids,
        }))
    }

    async fn create_hand_off(
        &self,
        request: Request<v1::CreateHandOffRequest>,
    ) -> Result<Response<v1::HandOff>, Status> {
        self.admit(&request)?;
        let asked = request.into_inner();
        Ok(Response::new(v1::HandOff {
            name: asked.hand_off_id,
            engine: asked.owner,
            ..v1::HandOff::default()
        }))
    }

    async fn list_trusts(
        &self,
        request: Request<v1::ListTrustsRequest>,
    ) -> Result<Response<v1::ListTrustsResponse>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::ListTrustsResponse {
            trusts: vec![v1::Trust {
                name: "projects/calm-quiet-heron/trust".to_string(),
                ..v1::Trust::default()
            }],
            ..v1::ListTrustsResponse::default()
        }))
    }

    async fn close_session(
        &self,
        request: Request<v1::CloseSessionRequest>,
    ) -> Result<Response<v1::CloseSessionResponse>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::CloseSessionResponse {
            session: Some(v1::Session {
                name: request.into_inner().name,
                ..v1::Session::default()
            }),
            applied: Some(true),
        }))
    }

    async fn stop_session(
        &self,
        request: Request<v1::StopSessionRequest>,
    ) -> Result<Response<v1::StopSessionResponse>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::StopSessionResponse {
            session: Some(v1::Session {
                name: request.into_inner().name,
                ..v1::Session::default()
            }),
            applied: Some(true),
        }))
    }

    async fn import_seal_key(
        &self,
        request: Request<v1::ImportSealKeyRequest>,
    ) -> Result<Response<v1::ImportSealKeyResponse>, Status> {
        self.admit(&request)?;
        let asked = request.into_inner();
        Ok(Response::new(v1::ImportSealKeyResponse {
            key_id: format!("{}:{}", asked.project, asked.path),
            installed: true,
        }))
    }

    async fn stop_daemon(
        &self,
        request: Request<v1::StopDaemonRequest>,
    ) -> Result<Response<v1::Daemon>, Status> {
        self.admit(&request)?;
        let refusal = prost_types::Any::from_msg(&v1::DaemonHosting {
            runs: 1,
            harps: vec!["brisk-copper-moth".to_string()],
        })
        .unwrap();
        let details = RpcStatus {
            code: Code::FailedPrecondition as i32,
            message: "ctxloom.v1.DaemonHosting".to_string(),
            details: vec![refusal],
        };
        let mut status = Status::with_details(
            Code::FailedPrecondition,
            "ctxloom.v1.DaemonHosting",
            Bytes::from(details.encode_to_vec()),
        );
        warned(status.metadata_mut(), "refused");
        Err(status)
    }

    /// A project resolved: named by the cwd it was asked from.
    async fn get_session(
        &self,
        request: Request<v1::GetSessionRequest>,
    ) -> Result<Response<v1::Session>, Status> {
        self.admit(&request)?;
        let mut response = Response::new(v1::Session {
            name: request.into_inner().name,
            ..v1::Session::default()
        });
        response.metadata_mut().append_bin(
            daemon_proto::NOTICE_METADATA,
            tonic::metadata::MetadataValue::from_bytes(&as_of_notice().encode_to_vec()),
        );
        Ok(response)
    }

    async fn resolve_project(
        &self,
        request: Request<v1::ResolveProjectRequest>,
    ) -> Result<Response<v1::Project>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::Project {
            name: "projects/calm-quiet-heron".to_string(),
            root: request
                .into_inner()
                .caller
                .map(|caller| caller.cwd)
                .unwrap_or_default(),
            ..v1::Project::default()
        }))
    }

    /// One session under the parent asked, with the page token asked.
    async fn list_sessions(
        &self,
        request: Request<v1::ListSessionsRequest>,
    ) -> Result<Response<v1::ListSessionsResponse>, Status> {
        self.admit(&request)?;
        let request = request.into_inner();
        Ok(Response::new(v1::ListSessionsResponse {
            sessions: vec![v1::Session {
                name: format!("{}/sessions/listed", request.parent),
                ..v1::Session::default()
            }],
            next_page_token: request.page_token,
        }))
    }

    /// One session named by the words asked.
    async fn search_sessions(
        &self,
        request: Request<v1::SearchSessionsRequest>,
    ) -> Result<Response<v1::ListSessionsResponse>, Status> {
        self.admit(&request)?;
        let request = request.into_inner();
        Ok(Response::new(v1::ListSessionsResponse {
            sessions: vec![v1::Session {
                name: format!("{}/sessions/{}", request.parent, request.words.join("-")),
                ..v1::Session::default()
            }],
            ..v1::ListSessionsResponse::default()
        }))
    }

    /// A daemon that goes mid-call: its connection is dropped unanswered.
    async fn get_project(
        &self,
        request: Request<v1::GetProjectRequest>,
    ) -> Result<Response<v1::Project>, Status> {
        self.admit(&request)?;
        panic!("the daemon is gone mid-call");
    }

    /// A destroy takes longer than a read's deadline (its worktrees' git).
    async fn delete_session(
        &self,
        request: Request<v1::DeleteSessionRequest>,
    ) -> Result<Response<v1::DeleteSessionResponse>, Status> {
        self.admit(&request)?;
        tokio::time::sleep(SLOW).await;
        Ok(Response::new(v1::DeleteSessionResponse {
            name: request.into_inner().name,
            applied: Some(true),
            ..v1::DeleteSessionResponse::default()
        }))
    }

    async fn create_run(
        &self,
        request: Request<v1::CreateRunRequest>,
    ) -> Result<Response<v1::Run>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::Run {
            name: format!("{}/runs/r1", request.into_inner().parent),
            ..v1::Run::default()
        }))
    }

    async fn get_run(
        &self,
        request: Request<v1::GetRunRequest>,
    ) -> Result<Response<v1::Run>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::Run {
            name: request.into_inner().name,
            ..v1::Run::default()
        }))
    }

    /// Two events, then (for a run named `broken`) the daemon's status
    /// ending the stream early, else its end.
    async fn watch_run(
        &self,
        request: Request<v1::WatchRunRequest>,
    ) -> Result<Response<tonic::codegen::BoxStream<v1::RunEvent>>, Status> {
        self.admit(&request)?;
        let broken = request.into_inner().name == "broken";
        let event = |event| {
            Ok(v1::RunEvent {
                event: Some(event),
                ..Default::default()
            })
        };
        let mut events = vec![
            event(v1::run_event::Event::Reply("HELLO".to_string())),
            event(v1::run_event::Event::End(v1::RunEnd::default())),
        ];
        if broken {
            events[1] = Err(Status::internal("the run broke"));
        }
        Ok(Response::new(Box::pin(tokio_stream::iter(events))))
    }

    /// One change, then (for the parent `users/me`) the daemon's status
    /// ending the stream early, else its end (step 10c G7).
    async fn watch_library(
        &self,
        request: Request<v1::WatchLibraryRequest>,
    ) -> Result<Response<tonic::codegen::BoxStream<v1::LibraryChange>>, Status> {
        self.admit(&request)?;
        let parent = request.into_inner().parent;
        let mut changes = vec![Ok(v1::LibraryChange {
            tree: format!("{parent}/library"),
            sequence: 7,
            ..v1::LibraryChange::default()
        })];
        if parent == "users/me" {
            changes.push(Err(Status::internal("the watch broke")));
        }
        Ok(Response::new(Box::pin(tokio_stream::iter(changes))))
    }

    /// Two signals of the session watched, then the stream's end.
    async fn watch_session(
        &self,
        request: Request<v1::WatchSessionRequest>,
    ) -> Result<Response<tonic::codegen::BoxStream<v1::SessionSignal>>, Status> {
        self.admit(&request)?;
        let signal = |wakes: &[&str]| {
            Ok(v1::SessionSignal {
                wakes: wakes.iter().map(ToString::to_string).collect(),
                outstanding_wake: String::new(),
                woken: Vec::new(),
            })
        };
        let signals = vec![signal(&[]), signal(&["m1"])];
        Ok(Response::new(Box::pin(tokio_stream::iter(signals))))
    }

    /// The project's asks as two lists, then the stream's end.
    async fn watch_approvals(
        &self,
        request: Request<v1::WatchApprovalsRequest>,
    ) -> Result<Response<tonic::codegen::BoxStream<v1::ListApprovalsResponse>>, Status> {
        self.admit(&request)?;
        let parent = request.into_inner().parent;
        let listing = |asks: &[&str]| {
            Ok(v1::ListApprovalsResponse {
                approvals: asks
                    .iter()
                    .map(|ask| v1::Approval {
                        name: format!("{parent}/approvals/{ask}"),
                        ..v1::Approval::default()
                    })
                    .collect(),
                ..v1::ListApprovalsResponse::default()
            })
        };
        let lists = vec![listing(&[]), listing(&["ask-tidy-wren"])];
        Ok(Response::new(Box::pin(tokio_stream::iter(lists))))
    }

    async fn sweep_sessions(
        &self,
        request: Request<v1::SweepSessionsRequest>,
    ) -> Result<Response<v1::SweepSessionsResponse>, Status> {
        self.admit(&request)?;
        tokio::time::sleep(SLOW).await;
        Ok(Response::new(v1::SweepSessionsResponse {
            purge_cutoff: "2026-01-01".to_string(),
            ..v1::SweepSessionsResponse::default()
        }))
    }

    /// The transcript of the session asked: one line naming it.
    async fn get_transcript(
        &self,
        request: Request<v1::GetTranscriptRequest>,
    ) -> Result<Response<v1::Transcript>, Status> {
        self.admit(&request)?;
        let name = request.into_inner().name;
        Ok(Response::new(v1::Transcript {
            entries: vec![v1::LogEntry {
                entry: Some(v1::log_entry::Entry::Prompt(v1::LogPrompt {
                    prompt_id: "p".to_string(),
                    text: format!("of {name}"),
                })),
                ..v1::LogEntry::default()
            }],
            name,
        }))
    }

    /// The context of the agent asked.
    async fn assemble_context(
        &self,
        request: Request<v1::AssembleContextRequest>,
    ) -> Result<Response<v1::AssembledContext>, Status> {
        self.admit(&request)?;
        Ok(Response::new(v1::AssembledContext {
            context: format!("context of {}", request.into_inner().agent),
            tokens: 7,
            ..v1::AssembledContext::default()
        }))
    }

    /// One agent, the read's notice beside it (step 10a U2).
    async fn list_agents(
        &self,
        request: Request<v1::ListAgentsRequest>,
    ) -> Result<Response<v1::ListAgentsResponse>, Status> {
        self.admit(&request)?;
        let mut response = Response::new(v1::ListAgentsResponse {
            agents: vec![v1::Agent {
                name: format!("{}/agents/dev", request.into_inner().parent),
                ..<v1::Agent as Default>::default()
            }],
            next_page_token: String::new(),
        });
        let notice = v1::Notice {
            code: "library-api-notice-tree-in-motion".to_string(),
            ..v1::Notice::default()
        };
        response.metadata_mut().append_bin(
            daemon_proto::NOTICE_METADATA,
            tonic::metadata::MetadataValue::from_bytes(&notice.encode_to_vec()),
        );
        Ok(response)
    }
}

/// The coordinator beside the service: a sync answers each projector named,
/// a DUPLICATE when the first is `again`.
struct Coordinator {
    bearer: String,
}

#[tonic::async_trait]
impl CommandHandlerCoordinatorService for Coordinator {
    async fn handle(
        &self,
        request: Request<angzarr_embedded::v1::CommandBook>,
    ) -> Result<Response<CommandResult>, Status> {
        Fake {
            bearer: self.bearer.clone(),
        }
        .admit(&request)?;
        let offer = offered(&request);
        // A book that names no domain is the one this daemon does not serve.
        let delivery = match request
            .into_inner()
            .cover
            .map(|cover| cover.aggregate)
            .as_deref()
        {
            Some("again") => DeliveryOutcome::Duplicate,
            Some("sessions") => DeliveryOutcome::Applied,
            // Applied only to a client offering what the tests' client does.
            Some("offered") if offer == OFFER => DeliveryOutcome::Applied,
            _ => return Err(Status::unimplemented("handle")),
        };
        Ok(Response::new(CommandResult {
            answer: Some(command_result::Answer::Accepted(Accepted {
                events: None,
                delivery: delivery as i32,
            })),
        }))
    }

    async fn handle_async(
        &self,
        _request: Request<angzarr_embedded::v1::CommandBook>,
    ) -> Result<Response<()>, Status> {
        Err(Status::unimplemented("handle_async"))
    }

    async fn handle_sync(
        &self,
        request: Request<HandleSyncRequest>,
    ) -> Result<Response<CommandSyncResult>, Status> {
        Fake {
            bearer: self.bearer.clone(),
        }
        .admit(&request)?;
        let projectors = request.into_inner().projectors;
        let delivery = match projectors.first().map(String::as_str) {
            Some("again") => DeliveryOutcome::Duplicate,
            _ => DeliveryOutcome::Applied,
        };
        Ok(Response::new(CommandSyncResult {
            answer: Some(command_sync_result::Answer::Accepted(AcceptedSync {
                events: None,
                delivery: delivery as i32,
                projections: projectors
                    .into_iter()
                    .map(|projector| angzarr_embedded::v1::Projection {
                        projector,
                        ..angzarr_embedded::v1::Projection::default()
                    })
                    .collect(),
            })),
        }))
    }

    async fn record(
        &self,
        _request: Request<angzarr_embedded::v1::ReferenceBook>,
    ) -> Result<Response<Accepted>, Status> {
        Err(Status::unimplemented("record"))
    }

    async fn record_sync(
        &self,
        _request: Request<RecordSyncRequest>,
    ) -> Result<Response<AcceptedSync>, Status> {
        Err(Status::unimplemented("record_sync"))
    }
}

/// How long the fake's destroys take.
const SLOW: Duration = Duration::from_millis(600);

fn certificate() -> local_record::TlsIdentity {
    local_tls::mint(
        &local_tls::CertNames::dialing("127.0.0.1".parse().unwrap()),
        std::time::SystemTime::now(),
        Duration::from_secs(3600),
    )
    .unwrap()
}

/// Serve the fake with `certificate`; the discovery a client reads.
async fn serve(certificate: &local_record::TlsIdentity, bearer: &Token) -> Discovery {
    serve_counting(certificate, bearer).await.0
}

/// [`serve`], also counting the TCP connections the listener accepts: each
/// channel a client opens is one.
async fn serve_counting(
    certificate: &local_record::TlsIdentity,
    bearer: &Token,
) -> (Discovery, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&accepted);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let identity = Identity::from_pem(certificate.cert_pem(), certificate.key_pem());
    let server = Server::builder()
        .tls_config(ServerTlsConfig::new().identity(identity))
        .unwrap()
        .add_service(CtxloomServer::new(Fake {
            bearer: bearer.to_text().to_string(),
        }))
        .add_service(
            daemon_proto::service::v2::ctxloom_service_server::CtxloomServiceServer::new(
                daemon_proto::Lifting::new(
                    Fake {
                        bearer: bearer.to_text().to_string(),
                    },
                    |lifted| Status::invalid_argument(lifted.to_string()),
                    |lifted| Status::internal(lifted.to_string()),
                ),
            ),
        )
        .add_service(CommandHandlerCoordinatorServiceServer::new(Coordinator {
            bearer: bearer.to_text().to_string(),
        }))
        .serve_with_incoming(tokio_stream::StreamExt::map(
            tokio_stream::wrappers::TcpListenerStream::new(listener),
            move |accepted| {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                accepted
            },
        ));
    tokio::spawn(server);
    let found = Discovery {
        stamp: "0.1.0+a".to_string(),
        pid: 99,
        endpoint: format!("https://127.0.0.1:{port}"),
        cert: certificate.public().clone(),
        bearer: bearer.clone(),
        home: "/home".to_string(),
    };
    (found, accepted)
}

/// A hook's context call, its ack and a coordinator write, made by one client that shares the
/// process's channel, open exactly one channel: the daemon accepts one connection, not one per
/// call.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_sharing_client_opens_one_channel_for_every_call() {
    let (found, accepted) = serve_counting(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer()).sharing();
    for _ in 0..2 {
        client
            .get_trust(v1::GetTrustRequest::default())
            .await
            .unwrap();
    }
    client
        .get_daemon(v1::GetDaemonRequest::default())
        .await
        .unwrap();
    assert!(client
        .handle(angzarr_embedded::v1::CommandBook {
            cover: Some(angzarr_embedded::v1::Cover {
                aggregate: "offered".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .unwrap());
    assert_eq!(
        accepted.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "one channel for every call"
    );
}

/// A client that does not share dials a channel per call, as ever: sharing is the hook's choice,
/// not every client's.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_client_that_does_not_share_dials_per_call() {
    let (found, accepted) = serve_counting(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    for _ in 0..3 {
        client
            .get_trust(v1::GetTrustRequest::default())
            .await
            .unwrap();
    }
    assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 3);
}

const WITHIN: Duration = Duration::from_secs(5);

/// Every call carries the client's offer as `ctxloom-api`, which the daemon judges each call by; a
/// lifecycle call (GetDaemon, StopDaemon) offers the daemon API's family alone so a newer client
/// can still ask an older daemon to stop (OD-3), and a coordinator call offers it whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn every_call_offers_the_clients_packages_and_a_lifecycle_call_the_api_family_alone() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let daemon = client
        .get_daemon(v1::GetDaemonRequest::default())
        .await
        .unwrap();
    assert_eq!(daemon.endpoint, "ctxloom.v1", "a lifecycle call");
    let trust = client
        .get_trust(v1::GetTrustRequest::default())
        .await
        .unwrap();
    assert_eq!(trust.etag, OFFER, "a call of any other kind");
    let book = angzarr_embedded::v1::CommandBook {
        cover: Some(angzarr_embedded::v1::Cover {
            aggregate: "offered".to_string(),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(client.handle(book).await.unwrap(), "a coordinator call");
}

/// A call over the pinned certificate with the user bearer is answered by the daemon.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_call_pins_the_certificate_and_presents_the_bearer() {
    let found = serve(&certificate(), &token(0xab)).await;
    let daemon = DaemonClient::new(&found, WITHIN, offer())
        .get_daemon(v1::GetDaemonRequest {
            name: "daemon".to_string(),
        })
        .await
        .unwrap();
    assert_eq!((daemon.name.as_str(), daemon.pid), ("daemon", 99));
}

/// A refusal comes back as its typed message under its status code (S11).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_refusal_comes_back_as_its_typed_message() {
    let found = serve(&certificate(), &token(0xab)).await;
    let called = DaemonClient::new(&found, WITHIN, offer())
        .stop_daemon(v1::StopDaemonRequest::default())
        .await
        .unwrap_err();
    let Called::Refused { code, .. } = &called else {
        panic!("not refused: {called:?}")
    };
    assert_eq!(*code, Code::FailedPrecondition as i32);
    let hosting = called.refusal::<v1::DaemonHosting>().unwrap();
    assert_eq!(hosting.harps, ["brisk-copper-moth"]);
}

/// Another bearer is `Unauthenticated`, and a method the daemon does not serve is `Unimplemented`
/// naming it.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn another_bearer_and_an_unserved_method_are_said() {
    let found = serve(&certificate(), &token(0xab)).await;
    let other = Discovery {
        bearer: token(0xcd),
        ..found.clone()
    };
    assert_eq!(
        DaemonClient::new(&other, WITHIN, offer())
            .get_daemon(v1::GetDaemonRequest::default())
            .await,
        Err(Called::Unauthenticated)
    );
    assert_eq!(
        DaemonClient::new(&found, WITHIN, offer())
            .get_approval(v1::GetApprovalRequest::default())
            .await,
        Err(Called::Unimplemented {
            method: "/ctxloom.v1.Ctxloom/GetApproval".to_string()
        })
    );
    assert_eq!(
        DaemonClient::new(&found, WITHIN, offer())
            .send_message(v1::SendMessageRequest::default())
            .await,
        Err(Called::Unimplemented {
            method: "/ctxloom.v1.Ctxloom/SendMessage".to_string()
        })
    );
}

/// A daemon presenting a certificate other than the pinned one is not trusted: it is unreachable.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn another_certificate_is_not_trusted() {
    let found = serve(&certificate(), &token(0xab)).await;
    let pinned_elsewhere = Discovery {
        cert: certificate().public().clone(),
        ..found
    };
    let called = DaemonClient::new(&pinned_elsewhere, WITHIN, offer())
        .get_daemon(v1::GetDaemonRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(called, Called::Unreachable { .. }), "{called:?}");
}

/// Nothing listening at the endpoint is unreachable.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn nothing_at_the_endpoint_is_unreachable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let found = Discovery {
        endpoint: format!("https://127.0.0.1:{port}"),
        ..serve(&certificate(), &token(0xab)).await
    };
    let called = DaemonClient::new(&found, WITHIN, offer())
        .get_daemon(v1::GetDaemonRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(called, Called::Unreachable { .. }), "{called:?}");
}

/// The client's Debug names the daemon's endpoint and shows the bearer as redacted, never its text.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_debug_withholds_the_bearer() {
    let found = serve(&certificate(), &token(0xab)).await;
    let shown = format!("{:?}", DaemonClient::new(&found, WITHIN, offer()));
    assert!(!shown.contains(&*token(0xab).to_text()), "{shown}");
    // It says which daemon, and that the bearer is withheld.
    assert!(shown.starts_with("DaemonClient {"), "{shown}");
    assert!(shown.contains(&found.endpoint), "{shown}");
    assert!(shown.contains("bearer: \"<redacted>\""), "{shown}");
}

/// angzarr's own UNAUTHENTICATED carries a google.rpc.ErrorInfo detail; it is no typed refusal and
/// reads as unauthenticated.
#[test]
fn an_error_info_detail_is_no_typed_refusal() {
    let info = prost_types::Any {
        type_url: "type.googleapis.com/google.rpc.ErrorInfo".to_string(),
        value: vec![10, 1, 120],
    };
    let details = RpcStatus {
        code: Code::Unauthenticated as i32,
        message: "k".to_string(),
        details: vec![info],
    };
    let status = Status::with_details(
        Code::Unauthenticated,
        "k",
        Bytes::from(details.encode_to_vec()),
    );
    assert_eq!(super::called("GetDaemon", &status), Called::Unauthenticated);
}

/// The coordinator refuses a command naming its refusal's type alone, in its ErrorInfo's
/// `refusal_type`, and that reads back as a typed refusal of that type with no fields under the
/// status's code; an ErrorInfo naming no type is no refusal (step 8 U1).
#[test]
fn a_refusal_the_coordinator_names_by_its_type_reads_back_as_that_refusal() {
    let info = |metadata: &[(&str, &str)]| {
        let info = super::ErrorInfo {
            metadata: metadata
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..super::ErrorInfo::default()
        };
        prost_types::Any {
            type_url: "type.googleapis.com/google.rpc.ErrorInfo".to_string(),
            value: info.encode_to_vec(),
        }
    };
    let status_of = |details: Vec<prost_types::Any>| {
        let rpc = RpcStatus {
            code: Code::FailedPrecondition as i32,
            message: "ANGZARR_REASON_COMMAND_REFUSED".to_string(),
            details,
        };
        Status::with_details(
            Code::FailedPrecondition,
            "ANGZARR_REASON_COMMAND_REFUSED",
            Bytes::from(rpc.encode_to_vec()),
        )
    };
    let named = status_of(vec![info(&[(
        "refusal_type",
        "ctxloom.trust.v1.PlanStale",
    )])]);
    assert_eq!(
        super::called("HandleSync", &named),
        Called::Refused {
            code: Code::FailedPrecondition as i32,
            refusal: prost_types::Any {
                type_url: "type.googleapis.com/ctxloom.trust.v1.PlanStale".to_string(),
                value: Vec::new(),
            },
        }
    );
    // An ErrorInfo naming no refusal is no refusal.
    for unnamed in [info(&[]), info(&[("refusal_type", "")])] {
        assert!(
            matches!(
                super::called("HandleSync", &status_of(vec![unnamed])),
                Called::Failed { .. }
            ),
            "an ErrorInfo naming no type"
        );
    }
}

/// A destroy has a deadline of its own, longer than a read's: one that takes longer than `within`
/// is still answered within `destroying`, and one that outlasts that too is unanswered, not
/// unreachable, since a daemon was reached and the call must not be tried again as one.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_destroy_is_bounded_by_its_own_deadline_not_a_reads() {
    let found = serve(&certificate(), &token(0xab)).await;
    let quick = Duration::from_millis(200);
    let client = DaemonClient::new(&found, quick, offer()).destroying(Duration::from_secs(10));
    let done = client
        .delete_session(v1::DeleteSessionRequest {
            name: "projects/p/sessions/s".to_string(),
            ..v1::DeleteSessionRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(done.applied, Some(true));
    let swept = client
        .sweep_sessions(v1::SweepSessionsRequest::default())
        .await
        .unwrap();
    assert_eq!(swept.purge_cutoff, "2026-01-01");

    let short = DaemonClient::new(&found, Duration::from_secs(10), offer()).destroying(quick);
    let late = short
        .delete_session(v1::DeleteSessionRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(late, Called::Unanswered { .. }), "{late:?}");
    let late = short
        .sweep_sessions(v1::SweepSessionsRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(late, Called::Unanswered { .. }), "{late:?}");
}

/// A daemon gone mid-call (its connection dropped unanswered) is unreachable, as one not there, so
/// a client asks again or says none serves instead of reporting a failed call.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_daemon_gone_mid_call_is_unreachable() {
    let found = serve(&certificate(), &token(0xab)).await;
    let gone = DaemonClient::new(&found, WITHIN, offer())
        .get_project(v1::GetProjectRequest::default())
        .await
        .unwrap_err();
    assert!(matches!(gone, Called::Unreachable { .. }), "{gone:?}");
}

/// A project resolution, a session listing (with its page token) and a search come back as the
/// daemon answered them.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_project_a_listing_and_a_search_are_answered() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let project = client
        .resolve_project(v1::ResolveProjectRequest {
            caller: Some(v1::Caller {
                cwd: "/work/calm".to_string(),
                ..v1::Caller::default()
            }),
            ..v1::ResolveProjectRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(project.name, "projects/calm-quiet-heron");
    assert_eq!(project.root, "/work/calm");
    let listed = client
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            page_token: "next".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(
        listed.sessions[0].name,
        "projects/calm-quiet-heron/sessions/listed"
    );
    assert_eq!(listed.next_page_token, "next");
    let searched = client
        .search_sessions(v1::SearchSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            words: vec!["auth".to_string(), "refactor".to_string()],
            ..v1::SearchSessionsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(
        searched.sessions[0].name,
        "projects/calm-quiet-heron/sessions/auth-refactor"
    );
}

/// A client filling its caller fills every request made on the user's behalf that names none of its
/// own, and leaves one the request names (owner ruling 2026-11-18).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_filling_client_fills_each_requests_caller_where_it_names_none() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer()).filling(v1::Caller {
        cwd: "/work/filled".to_string(),
        ..v1::Caller::default()
    });
    let filled = client
        .resolve_project(v1::ResolveProjectRequest::default())
        .await
        .unwrap();
    assert_eq!(filled.root, "/work/filled");
    let own = client
        .resolve_project(v1::ResolveProjectRequest {
            caller: Some(v1::Caller {
                cwd: "/work/own".to_string(),
                ..v1::Caller::default()
            }),
            ..v1::ResolveProjectRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(own.root, "/work/own");
}

/// An error with the cause it was raised from.
#[derive(Debug)]
struct Wrapped(&'static str, Option<Box<Wrapped>>);

impl std::fmt::Display for Wrapped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Wrapped {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.1.as_deref().map(|cause| cause as _)
    }
}

/// A transport error is told with every cause it came from, on one line.
#[test]
fn an_error_is_told_with_its_causes() {
    let error = Wrapped(
        "transport error",
        Some(Box::new(Wrapped(
            "connection reset",
            Some(Box::new(Wrapped("broken pipe", None))),
        ))),
    );
    assert_eq!(
        super::chain(&error),
        "transport error: connection reset: broken pipe"
    );
    assert_eq!(super::chain(&Wrapped("alone", None)), "alone");
}

/// A transcript and a context assembly come back as the daemon answered them.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_transcript_and_an_assembly_are_answered() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let transcript = client
        .get_transcript(v1::GetTranscriptRequest {
            name: "projects/p/sessions/s".to_string(),
        })
        .await
        .unwrap();
    assert_eq!(transcript.name, "projects/p/sessions/s");
    assert_eq!(transcript.entries.len(), 1);
    let assembled = client
        .assemble_context(v1::AssembleContextRequest {
            agent: "reviewer".to_string(),
            ..v1::AssembleContextRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(assembled.context, "context of reviewer");
    assert_eq!(assembled.tokens, 7);
}

/// A library read comes back with the notices its metadata carried, in order (step 10a U2).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_library_read_comes_back_with_its_notices() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let read = client
        .list_agents(v1::ListAgentsRequest {
            parent: "projects/p".to_string(),
            ..v1::ListAgentsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(read.answer.agents[0].name, "projects/p/agents/dev");
    let codes: Vec<&str> = read.notices.iter().map(|n| n.code.as_str()).collect();
    assert_eq!(codes, ["library-api-notice-tree-in-motion"]);
}

/// A sync is applied unless the coordinator found it a DUPLICATE, and carries each projector's
/// projection.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_sync_says_applied_or_duplicate_with_its_projections() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let book = angzarr_embedded::v1::CommandBook::default();
    let applied = client
        .handle_sync(book.clone(), vec!["session-index".to_string()])
        .await
        .unwrap();
    assert!(applied.applied);
    assert_eq!(applied.projections.len(), 1);
    assert_eq!(applied.projections[0].projector, "session-index");
    let again = client
        .handle_sync(book, vec!["again".to_string()])
        .await
        .unwrap();
    assert!(!again.applied);
}

/// A run is created and read as answered, and a watch gives each event in order and then none; a
/// status that ends the stream early is what it came to, as any call's is (U4).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_run_is_created_read_and_watched() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let run = client
        .create_run(v1::CreateRunRequest {
            parent: "projects/calm-otter".to_string(),
            ..v1::CreateRunRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(run.name, "projects/calm-otter/runs/r1");
    let got = client
        .get_run(v1::GetRunRequest {
            name: run.name.clone(),
        })
        .await
        .unwrap();
    assert_eq!(got.name, run.name);
    let mut events = client
        .watch_run(v1::WatchRunRequest {
            name: run.name,
            ..Default::default()
        })
        .await
        .unwrap();
    let first = events.next().await.unwrap().unwrap();
    assert_eq!(
        first.event,
        Some(v1::run_event::Event::Reply("HELLO".to_string()))
    );
    let end = events.next().await.unwrap().unwrap();
    assert!(matches!(end.event, Some(v1::run_event::Event::End(_))));
    assert!(events.next().await.is_none(), "nothing after the end");
    let mut broken = client
        .watch_run(v1::WatchRunRequest {
            name: "broken".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(broken.next().await.unwrap().is_ok());
    assert!(matches!(
        broken.next().await.unwrap(),
        Err(Called::Failed { code, .. }) if code == Code::Internal as i32
    ));
}

/// A watched session streams its signals as they come, then ends (the terminal wake).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_session_is_watched_its_signals_as_they_come() {
    let found = serve(&certificate(), &token(0xab)).await;
    let mut signals = DaemonClient::new(&found, WITHIN, offer())
        .watch_session(v1::WatchSessionRequest {
            name: "projects/calm-otter/sessions/amber-swift-owl".to_string(),
        })
        .await
        .unwrap();
    assert!(signals.next().await.unwrap().unwrap().wakes.is_empty());
    assert_eq!(signals.next().await.unwrap().unwrap().wakes, ["m1"]);
    assert!(signals.next().await.is_none(), "the stream ended");
}

/// A project's asks watched stream as lists, the one the watch opens with and each after (the
/// terminal's bell).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_projects_asks_are_watched_each_list_as_it_comes() {
    let found = serve(&certificate(), &token(0xab)).await;
    let mut asks = DaemonClient::new(&found, WITHIN, offer())
        .watch_approvals(v1::WatchApprovalsRequest {
            parent: "projects/calm-otter".to_string(),
            waiting: true,
            ..v1::WatchApprovalsRequest::default()
        })
        .await
        .unwrap();
    assert!(asks.next().await.unwrap().unwrap().approvals.is_empty());
    let second = asks.next().await.unwrap().unwrap();
    assert_eq!(
        second.approvals[0].name,
        "projects/calm-otter/approvals/ask-tidy-wren"
    );
    assert!(asks.next().await.is_none(), "the stream ended");
}

/// A one-shot's stop is the coordinator's `Handle`; a daemon that serves no coordinator answers
/// `Unimplemented` naming it (U4).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_handle_to_a_daemon_with_no_coordinator_is_unimplemented() {
    let found = serve(&certificate(), &token(0xab)).await;
    let called = DaemonClient::new(&found, WITHIN, offer())
        .handle(daemon_ports::CommandBook::default())
        .await
        .unwrap_err();
    assert!(
        matches!(&called, Called::Unimplemented { method } if method.ends_with("/Handle")),
        "{called:?}"
    );
}

/// What a hearing client was told, call by call.
fn heard_by() -> (
    super::Hears,
    std::sync::Arc<std::sync::Mutex<Vec<Vec<v1::Notice>>>>,
) {
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let told = std::sync::Arc::clone(&heard);
    let hears: super::Hears = std::sync::Arc::new(move |notices| {
        told.lock().unwrap().push(notices);
    });
    (hears, heard)
}

/// The daemon's warnings ride its answers' metadata: a hearing client is told each answer's, an
/// answer's and a refusal's alike, a value that is no notice is passed over, and an answer with
/// none tells nothing (OD-55).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_hearing_client_is_told_each_answers_warnings() {
    let found = serve(&certificate(), &token(0xab)).await;
    let (hears, heard) = heard_by();
    let client = DaemonClient::new(&found, WITHIN, offer()).hearing(hears);
    client
        .get_daemon(v1::GetDaemonRequest::default())
        .await
        .unwrap();
    client
        .stop_daemon(v1::StopDaemonRequest::default())
        .await
        .unwrap_err();
    client
        .resolve_project(v1::ResolveProjectRequest::default())
        .await
        .unwrap();
    assert_eq!(
        *heard.lock().unwrap(),
        [vec![standing("answered")], vec![standing("refused")]]
    );
}

/// The warnings in a response's metadata are read back as its notices, in order, and none when
/// absent.
#[test]
fn the_warnings_in_metadata_are_its_notices_in_order() {
    let mut metadata = tonic::metadata::MetadataMap::new();
    assert!(super::warnings_in(&metadata).is_empty());
    warned(&mut metadata, "one");
    warned(&mut metadata, "two");
    assert_eq!(
        super::warnings_in(&metadata),
        [standing("one"), standing("two")]
    );
}

/// An answer's metadata names the daemon's release and the packages it agreed to; one that names
/// neither, or names packages that do not read, says so as `None`.
#[test]
fn the_release_and_agreed_packages_in_metadata_are_read_back() {
    let mut metadata = tonic::metadata::MetadataMap::new();
    assert_eq!(super::served_by(&metadata), super::ServedBy::default());
    metadata.insert("ctxloom-version", "v1.2.3-abc".parse().unwrap());
    metadata.insert(
        "ctxloom-api",
        "ctxloom.v1,ctxloom.sessions.v1".parse().unwrap(),
    );
    assert_eq!(
        super::served_by(&metadata),
        super::ServedBy {
            version: Some("v1.2.3-abc".to_string()),
            agreed: Some(Packages::of(["ctxloom.v1", "ctxloom.sessions.v1"])),
        }
    );
    metadata.insert("ctxloom-api", "seven".parse().unwrap());
    assert_eq!(super::served_by(&metadata).agreed, None);
}

/// Each error the daemon answers through `run_ports::Infrastructure` is read back from its status
/// alone as the matching `Called` (owner ruling 2026-11-14: one root for infrastructure errors).
#[test]
fn each_infrastructure_error_the_daemon_answers_is_read_back() {
    use run_ports::Infrastructure;
    for error in Infrastructure::ALL {
        let status = Status::new(Code::from_i32(error.status()), "said");
        let called = super::called("GetDaemon", &status);
        match error {
            Infrastructure::Unauthenticated => assert_eq!(called, Called::Unauthenticated),
            Infrastructure::Unimplemented => assert_eq!(
                called,
                Called::Unimplemented {
                    method: format!("{}GetDaemon", super::SERVICE)
                }
            ),
            Infrastructure::TimedOut => assert_eq!(
                called,
                Called::Unanswered {
                    detail: "said".to_string()
                },
                "{error:?}"
            ),
            Infrastructure::Unavailable => assert_eq!(
                called,
                Called::Unreachable {
                    detail: "said".to_string()
                },
                "{error:?}"
            ),
            _ => assert_eq!(
                called,
                Called::Failed {
                    code: error.status(),
                    detail: "said".to_string()
                },
                "{error:?}"
            ),
        }
    }
}

/// A failure the daemon said in a diagnostic of its own (its ErrorInfo's reason the code, its
/// metadata the args) is that diagnostic, so a command says it and exits with its code; it travels
/// failed-precondition and is never read as a typed refusal of that status (step 10a U2, owner
/// ruling 2026-11-17).
#[test]
fn a_diagnosed_failure_is_its_diagnostic() {
    let info = super::ErrorInfo {
        reason: "library-application-bundle-unreadable".to_string(),
        domain: super::DIAGNOSED_DOMAIN.to_string(),
        metadata: [("ask".to_string(), "demo".to_string())]
            .into_iter()
            .collect(),
    };
    let rpc = RpcStatus {
        code: Code::FailedPrecondition as i32,
        message: "library-application-bundle-unreadable".to_string(),
        details: vec![prost_types::Any {
            type_url: "type.googleapis.com/google.rpc.ErrorInfo".to_string(),
            value: info.encode_to_vec(),
        }],
    };
    let status = Status::with_details(
        Code::FailedPrecondition,
        "library-application-bundle-unreadable",
        Bytes::from(rpc.encode_to_vec()),
    );
    let called = super::called("ListBundles", &status);
    assert_eq!(
        called,
        Called::Diagnosed {
            code: "library-application-bundle-unreadable".to_string(),
            args: vec![("ask".to_string(), "demo".to_string())],
        }
    );
    let Called::Diagnosed { code, .. } = &called else {
        panic!("{called:?}");
    };
    assert_eq!(code, "library-application-bundle-unreadable");
}

/// A library's changes are streamed as the daemon sends them until its end, and a stream the daemon
/// breaks ends in what it came to (step 10c G7).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_librarys_changes_are_watched_until_the_stream_ends() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let mut changes = client
        .watch_library(v1::WatchLibraryRequest {
            parent: "projects/calm-otter".to_string(),
            ..v1::WatchLibraryRequest::default()
        })
        .await
        .unwrap();
    let first = changes.next().await.unwrap().unwrap();
    assert_eq!(first.tree, "projects/calm-otter/library");
    assert_eq!(first.sequence, 7);
    assert!(changes.next().await.is_none(), "nothing after the end");
    let mut broken = client
        .watch_library(v1::WatchLibraryRequest {
            parent: "users/me".to_string(),
            ..v1::WatchLibraryRequest::default()
        })
        .await
        .unwrap();
    assert!(broken.next().await.unwrap().is_ok());
    assert!(matches!(
        broken.next().await.unwrap(),
        Err(Called::Failed { code, .. }) if code == Code::Internal as i32
    ));
}

/// A read answered from a projection that is behind carries its "as of" notice in the read notices,
/// and a hearing client is told it with the warnings, so the command says it once on stderr.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_hearing_client_is_told_the_as_of_notice_a_read_carries() {
    let found = serve(&certificate(), &token(0xab)).await;
    let (hears, heard) = heard_by();
    let client = DaemonClient::new(&found, WITHIN, offer()).hearing(hears);
    client
        .get_session(v1::GetSessionRequest::default())
        .await
        .unwrap();
    assert_eq!(*heard.lock().unwrap(), [vec![as_of_notice()]]);
}

/// A trusts listing, a session close, a session stop and a seal-key import are each answered as
/// the daemon answers them.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_trusts_listing_a_close_a_stop_and_an_import_are_answered() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let trusts = client
        .list_trusts(v1::ListTrustsRequest::default())
        .await
        .unwrap();
    assert_eq!(trusts.trusts[0].name, "projects/calm-quiet-heron/trust");
    let closed = client
        .close_session(v1::CloseSessionRequest {
            name: "projects/p/sessions/s".to_string(),
            ..v1::CloseSessionRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(closed.applied, Some(true));
    assert_eq!(closed.session.unwrap().name, "projects/p/sessions/s");
    let stopped = client
        .stop_session(v1::StopSessionRequest {
            name: "projects/p/sessions/t".to_string(),
            ..v1::StopSessionRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(stopped.applied, Some(true));
    assert_eq!(stopped.session.unwrap().name, "projects/p/sessions/t");
    let imported = client
        .import_seal_key(v1::ImportSealKeyRequest {
            project: "calm-quiet-heron".to_string(),
            path: "/h/seal.key".to_string(),
            ..v1::ImportSealKeyRequest::default()
        })
        .await
        .unwrap();
    assert!(imported.installed);
    assert_eq!(imported.key_id, "calm-quiet-heron:/h/seal.key");
}

/// A handle is applied unless the coordinator found it a DUPLICATE.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_handle_says_applied_or_duplicate() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let book = |domain: &str| angzarr_embedded::v1::CommandBook {
        cover: Some(angzarr_embedded::v1::Cover {
            aggregate: domain.to_string(),
            ..angzarr_embedded::v1::Cover::default()
        }),
        ..angzarr_embedded::v1::CommandBook::default()
    };
    assert!(client.handle(book("sessions")).await.unwrap());
    assert!(!client.handle(book("again")).await.unwrap());
}

/// What is left of a deadline that is an instant is its distance from now, and nothing once it is
/// past or unset.
#[test]
fn what_remains_of_a_deadline_is_its_distance_from_now_and_nothing_once_past() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let ahead = super::remaining(daemon_ports::Until {
        seconds: i64::try_from(now.as_secs() + 600).unwrap(),
        nanos: 0,
    });
    assert!(
        ahead > Duration::from_secs(590) && ahead <= Duration::from_secs(600),
        "{ahead:?}"
    );
    let behind = super::remaining(daemon_ports::Until {
        seconds: i64::try_from(now.as_secs() - 600).unwrap(),
        nanos: 0,
    });
    assert_eq!(behind, Duration::ZERO);
    let unset = super::remaining(daemon_ports::Until::default());
    assert_eq!(unset, Duration::ZERO);
}

/// A trust, an approval's life (asked, listed, answered, waited on), a hook's context redelivery
/// and acknowledgement, and a hand-off are each answered as the daemon answers them.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn trusts_approvals_hooks_and_hand_offs_are_answered_as_the_daemon_answers() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let trust = client
        .get_trust(v1::GetTrustRequest {
            name: "projects/p/trust".to_string(),
        })
        .await
        .unwrap();
    assert_eq!(trust.name, "projects/p/trust");
    assert!(trust.trusted);
    let asked = client
        .create_approval(v1::CreateApprovalRequest {
            parent: "projects/p".to_string(),
            tool_name: "Bash".to_string(),
            ..v1::CreateApprovalRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(asked.name, "projects/p/Bash");
    let listed = client
        .list_approvals(v1::ListApprovalsRequest {
            parent: "projects/p".to_string(),
            ..v1::ListApprovalsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(listed.approvals[0].name, "projects/p");
    let answered = client
        .answer_approval(v1::AnswerApprovalRequest {
            name: "projects/p/approvals/ask-a-b".to_string(),
            option: "allow-once".to_string(),
            ..v1::AnswerApprovalRequest::default()
        })
        .await
        .unwrap();
    let approval = answered.approval.unwrap();
    assert_eq!(
        (approval.name.as_str(), approval.state.as_str()),
        ("projects/p/approvals/ask-a-b", "allow-once")
    );
    let until = daemon_ports::Until {
        seconds: i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                + 60,
        )
        .unwrap(),
        nanos: 0,
    };
    let waited = client
        .wait_approval(
            v1::WaitApprovalRequest {
                name: "projects/p/approvals/ask-a-b".to_string(),
            },
            until,
        )
        .await
        .unwrap();
    assert_eq!(waited.name, "projects/p/approvals/ask-a-b");
    let redelivered = client
        .redeliver_context(v1::RedeliverContextRequest {
            carried_by: "hook".to_string(),
            ..v1::RedeliverContextRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(redelivered.context, "hook");
    let hooked = client
        .deliver_hook_context(v1::DeliverHookContextRequest {
            carried_by: "hook-2".to_string(),
            ..v1::DeliverHookContextRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(hooked.context, "hook-2");
    let acknowledged = client
        .acknowledge_hook_delivery(v1::AcknowledgeHookDeliveryRequest {
            message_ids: vec!["m1".to_string()],
            ..v1::AcknowledgeHookDeliveryRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(acknowledged.delivered, ["m1"]);
    let handed = client
        .create_hand_off(v1::CreateHandOffRequest {
            hand_off_id: "h-1".to_string(),
            owner: "amber-quiet-heron".to_string(),
            ..v1::CreateHandOffRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(
        (handed.name.as_str(), handed.engine.as_str()),
        ("h-1", "amber-quiet-heron")
    );
}

// ------------------------------------------------- held commands, delivered

const SESSION: &str = "projects/amber-quiet-heron/sessions/brisk-copper-moth";

/// A command held with a book of `domain`, under `key`.
fn held_book(domain: &str) -> HeldCommand {
    let book = angzarr_embedded::v1::CommandBook {
        cover: Some(angzarr_embedded::v1::Cover {
            aggregate: domain.to_string(),
            ..angzarr_embedded::v1::Cover::default()
        }),
        ..angzarr_embedded::v1::CommandBook::default()
    };
    HeldCommand::of_book("v0.2.0-aaaaaaa", SESSION, "retitle:1", &book, None)
}

/// A command held as the daemon-API request `request`.
fn held_request<M: prost::Name>(request: &M) -> HeldCommand {
    HeldCommand::of_request(
        "v0.2.0-aaaaaaa",
        SESSION,
        "close:1",
        format!("type.googleapis.com/{}", M::full_name()),
        request.encode_to_vec(),
        None,
    )
}

/// The delivery of `command` through `client`, on a thread that is no
/// runtime's (the sink blocks).
async fn delivered(client: DaemonClient, command: HeldCommand) -> Delivery {
    tokio::task::spawn_blocking(move || client.deliver_command(&command, WITHIN))
        .await
        .unwrap()
}

/// A held command is delivered under the offer it was written under, not the flusher's, so a flush
/// by another process presents what the writer did; one that recorded none is delivered under the
/// flusher's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_command_is_delivered_under_the_offer_it_was_held_under() {
    let found = serve(&certificate(), &token(0xab)).await;
    let flusher = DaemonClient::new(&found, WITHIN, Packages::of(["ctxloom.v1"]));
    assert_eq!(
        delivered(flusher.clone(), held_book("offered").offering(offer())).await,
        Delivery::Applied,
        "the writer's offer is the one presented"
    );
    assert!(
        matches!(
            delivered(flusher, held_book("offered")).await,
            Delivery::Refused { .. }
        ),
        "with none recorded the flusher's own is presented, which this daemon's coordinator does not take"
    );
    let writer = DaemonClient::new(&found, WITHIN, offer());
    assert_eq!(
        delivered(writer, held_book("offered")).await,
        Delivery::Applied
    );
}

/// A held book goes through the coordinator the daemon serves, keyed as it was held: the daemon
/// applying it is `Applied`, and its answer DUPLICATE is `Duplicate`, settled and not an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_book_is_applied_or_a_duplicate() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    assert_eq!(
        delivered(client.clone(), held_book("sessions")).await,
        Delivery::Applied
    );
    assert_eq!(
        delivered(client, held_book("again")).await,
        Delivery::Duplicate
    );
}

/// A held daemon-API request is read back by its type URL and sent as the method it is the request
/// of, and the daemon's answer is the delivery.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_request_is_sent_as_its_method() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let close = v1::CloseSessionRequest {
        name: SESSION.to_string(),
        ..v1::CloseSessionRequest::default()
    };
    assert_eq!(
        delivered(client.clone(), held_request(&close)).await,
        Delivery::Applied,
        "the fake closes it: applied"
    );
    let ack = v1::AcknowledgeHookDeliveryRequest::default();
    assert_eq!(
        delivered(client, held_request(&ack)).await,
        Delivery::Applied
    );
}

/// The daemon refusing a command, or not serving its method, is final: the delivery is `Refused`
/// with the words of what the daemon said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_the_daemon_will_not_take_is_refused() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let Delivery::Refused { detail } = delivered(client.clone(), held_book("nowhere")).await else {
        panic!("a book to a domain nobody serves is refused")
    };
    assert!(detail.contains("Handle"), "{detail}");
    let Delivery::Refused { .. } =
        delivered(client, held_request(&v1::SendMessageRequest::default())).await
    else {
        panic!("a method the daemon does not serve is refused")
    };
}

/// A held request of a type this client does not send, or a book or request that does not decode,
/// can never be delivered, so it is `Refused` and named, to be set aside and said instead of held
/// for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_command_that_cannot_be_read_is_refused() {
    let found = serve(&certificate(), &token(0xab)).await;
    let client = DaemonClient::new(&found, WITHIN, offer());
    let unknown = HeldCommand::of_request(
        "v0.2.0-aaaaaaa",
        SESSION,
        "k",
        "type.googleapis.com/ctxloom.v1.NoSuchRequest",
        Vec::new(),
        None,
    );
    let Delivery::Refused { detail } = delivered(client.clone(), unknown).await else {
        panic!("an unknown type URL is refused")
    };
    assert!(detail.contains("NoSuchRequest"), "{detail}");
    let torn = HeldCommand {
        body: run_ports::HeldBody::Book(vec![0xff, 0xff, 0xff]),
        ..held_book("sessions")
    };
    let Delivery::Refused { .. } = delivered(client.clone(), torn).await else {
        panic!("a book that does not decode is refused")
    };
    let torn = HeldCommand::of_request(
        "v0.2.0-aaaaaaa",
        SESSION,
        "k",
        format!(
            "type.googleapis.com/{}",
            v1::CloseSessionRequest::full_name()
        ),
        vec![0xff, 0xff, 0xff],
        None,
    );
    let Delivery::Refused { .. } = delivered(client, torn).await else {
        panic!("a request that does not decode is refused")
    };
}

/// Nobody there, or a credential the daemon did not take (a daemon restarted since the discovery
/// file was read), settles nothing: the delivery is `Unavailable` and the command stays held for
/// the next flush.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_daemon_or_another_bearer_leaves_the_command_held() {
    let found = serve(&certificate(), &token(0xab)).await;
    let other = Discovery {
        bearer: token(0xcd),
        ..found.clone()
    };
    let Delivery::Unavailable { .. } = delivered(
        DaemonClient::new(&other, WITHIN, offer()),
        held_book("sessions"),
    )
    .await
    else {
        panic!("another bearer is unavailable")
    };
    let nobody = Discovery {
        endpoint: "https://127.0.0.1:1".to_string(),
        ..found
    };
    let Delivery::Unavailable { .. } = delivered(
        DaemonClient::new(&nobody, WITHIN, offer()),
        held_book("sessions"),
    )
    .await
    else {
        panic!("nothing listening is unavailable")
    };
}

/// What the daemon's answers mean to a held command: a daemon draining, home-gone or older than the
/// command's offer has not judged it and it stays held; a client too old, or one that offered
/// nothing, can never be served and is set aside; a domain refusal and non-transient statuses are
/// final; transient statuses are unsettled.
#[test]
fn each_answer_of_the_daemon_is_read_for_a_held_command() {
    use super::delivery_of_called;
    let refused_with = |name: String| Called::Refused {
        code: Code::FailedPrecondition as i32,
        refusal: prost_types::Any {
            type_url: format!("type.googleapis.com/{name}"),
            value: Vec::new(),
        },
    };
    for unjudged in [
        v1::DaemonDraining::full_name(),
        v1::DaemonHomeGone::full_name(),
        v1::ClientRevisionNewer::full_name(),
    ] {
        let called = refused_with(unjudged.clone());
        assert!(
            matches!(delivery_of_called(&called), Delivery::Unavailable { .. }),
            "{unjudged} is the daemon's, not the domain's: the command stays held"
        );
    }
    for never in [
        v1::ClientRevisionUnliftable::full_name(),
        v1::ClientRevisionUnoffered::full_name(),
    ] {
        let Delivery::Unaccepted { refusal } = delivery_of_called(&refused_with(never.clone()))
        else {
            panic!("{never} cannot be served by this daemon, ever")
        };
        assert!(refusal.type_url.ends_with(&never), "{refusal:?}");
    }
    let Delivery::Refused { detail } = delivery_of_called(&refused_with(
        "ctxloom.sessions.v1.SessionClosed".to_string(),
    )) else {
        panic!("a domain refusal is final")
    };
    assert!(detail.contains("SessionClosed"), "{detail}");
    let failed = |code: Code| Called::Failed {
        code: code as i32,
        detail: "x".to_string(),
    };
    assert!(matches!(
        delivery_of_called(&failed(Code::Internal)),
        Delivery::Unavailable { .. }
    ));
    assert!(matches!(
        delivery_of_called(&failed(Code::InvalidArgument)),
        Delivery::Refused { .. }
    ));
    let Delivery::Refused { detail } = delivery_of_called(&Called::Diagnosed {
        code: "daemon-api-x".to_string(),
        args: Vec::new(),
    }) else {
        panic!("a diagnosed failure is final")
    };
    assert!(detail.contains("daemon-api-x"), "{detail}");
    assert!(matches!(
        delivery_of_called(&Called::Unreachable {
            detail: "gone".to_string()
        }),
        Delivery::Unavailable { .. }
    ));
}

/// A coordinator refusal is refused under the status its message declares, not one code for all.
#[test]
fn test_a_coordinator_refusal_carries_its_declared_status() {
    let refusal = angzarr_embedded::Any {
        type_url: <sessions_proto::v1::NoSession as Name>::type_url(),
        value: Bytes::new(),
    };
    let Called::Refused { code, .. } = super::refused(refusal) else {
        panic!("not refused")
    };
    assert_eq!(
        code,
        <sessions_proto::v1::NoSession as sessions_proto::Refusal>::REFUSAL_STATUS
    );
}

/// A refusal no wire crate declares keeps the unmet-precondition status.
#[test]
fn test_a_coordinator_refusal_without_a_declaration_is_unmet_precondition() {
    let refusal = angzarr_embedded::Any {
        type_url: "/not.a.Refusal".to_string(),
        value: Bytes::new(),
    };
    let Called::Refused { code, .. } = super::refused(refusal) else {
        panic!("not refused")
    };
    assert_eq!(code, run_ports::Infrastructure::Unmet.status());
}
