//! The service on a loopback port, over use cases a test scripts: the
//! user bearer admits, anything else is a bare UNAUTHENTICATED, a refusal
//! travels in the status's details, an RPC not served is UNIMPLEMENTED,
//! and a use case runs off the async workers (M10).

use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use daemon_api::{Answer, ApiError, ApiRefusal, Calls, Infrastructure};
use daemon_proto::service::ctxloom_client::CtxloomClient;
use daemon_proto::v1;
use prost::Message;
use runs_application::UserGate;
use tonic::transport::{Channel, Server};
use tonic::{Code, Request};

const BEARER: &str = "11111111111111111111111111111111111111111111111111111111111111aa"; // gitleaks:allow

/// Use cases a test scripts: `get_daemon` waits for `release` (if set)
/// before it answers; `stop_daemon` refuses `DaemonHosting`.
#[derive(Default)]
struct Scripted {
    release: Mutex<Option<mpsc::Receiver<()>>>,
    /// Every `get_daemon` parks on this latch, after saying it entered.
    parked: Option<Parked>,
    /// Every `as_of` parks on this latch, after saying it entered: a read of
    /// a model whose lock is held, which `Held::behind` waits on without limit.
    as_of_parked: Option<Parked>,
    /// The first `n` `warnings` park on this latch, after saying they
    /// entered: the standing warnings read a lock that is held.
    warnings_parked: Option<(Parked, std::sync::atomic::AtomicUsize)>,
    /// The daemon's standing warnings (OD-55).
    warnings: Vec<v1::Notice>,
    /// The daemon's own version, which it names.
    version: Option<String>,
    /// Each offer the edge agreed to, in order.
    agreed: Mutex<Vec<daemon_api::Agreed>>,
    /// How many assemblies ran.
    assembled: Mutex<u32>,
    /// Each tree a `GetTreeState` reached the use case for.
    trees: Mutex<Vec<String>>,
    /// How many session reads ran.
    session_reads: Mutex<u32>,
    /// The "as of" notice a read of a projection behind carries, if one is
    /// behind; each read's projections the edge named, in order.
    as_of: Option<v1::Notice>,
    read_of: Mutex<Vec<Vec<String>>>,
    /// The requester each `SendMessage` and `CloseSession` reached the use
    /// case with, and the owner each `CreateHandOff` did.
    requesters: Mutex<Vec<String>>,
    /// How many `StopDaemon` calls reached the use case.
    stops: Mutex<u32>,
}

/// A latch every parked use case waits on, and the channel each says it
/// entered on, so a test knows a thread is held without sleeping.
struct Parked {
    entered: Mutex<mpsc::Sender<()>>,
    open: Arc<(Mutex<bool>, std::sync::Condvar)>,
}

impl Parked {
    fn wait(&self) {
        self.entered.lock().unwrap().send(()).unwrap();
        let (latch, opened) = &*self.open;
        let held = opened
            .wait_timeout_while(latch.lock().unwrap(), Duration::from_secs(30), |open| {
                !*open
            })
            .unwrap();
        assert!(*held.0, "the latch was opened");
    }
}

impl Calls for Scripted {
    fn as_of(&self, projectors: &[&str]) -> Vec<v1::Notice> {
        // The daemon's `as_of` takes read-model locks: it runs on the
        // blocking side, or this panics.
        held_projection::blocking_side::refuse_on_worker("scripted-as-of");
        if let Some(parked) = &self.as_of_parked {
            parked.wait();
        }
        self.read_of
            .lock()
            .unwrap()
            .push(projectors.iter().map(ToString::to_string).collect());
        self.as_of.iter().cloned().collect()
    }

    fn warnings(&self) -> Vec<v1::Notice> {
        held_projection::blocking_side::refuse_on_worker("scripted-warnings");
        if let Some((parked, left)) = &self.warnings_parked {
            use std::sync::atomic::Ordering::SeqCst;
            if left
                .fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1))
                .is_ok()
            {
                parked.wait();
            }
        }
        self.warnings.clone()
    }

    fn version(&self) -> String {
        self.version.clone().unwrap_or_default()
    }

    fn agreed(&self, agreed: &daemon_api::Agreed) {
        self.agreed.lock().unwrap().push(agreed.clone());
    }

    fn get_daemon(&self) -> Answer<'_, v1::Daemon> {
        let waiting = self.release.lock().unwrap().take();
        Box::pin(async move {
            if let Some(parked) = &self.parked {
                parked.wait();
            }
            if let Some(release) = waiting {
                // Blocks this thread: a worker's, were it run on one.
                release
                    .recv_timeout(Duration::from_secs(10))
                    .expect("released");
            }
            Ok(v1::Daemon {
                pid: 7,
                ..v1::Daemon::default()
            })
        })
    }

    fn stop_daemon(&self, _: v1::StopDaemonRequest) -> Answer<'_, v1::Daemon> {
        *self.stops.lock().unwrap() += 1;
        Box::pin(async {
            Err(ApiRefusal::of(&v1::DaemonHosting {
                runs: 1,
                harps: vec!["brisk-copper-moth".to_string()],
            })
            .into())
        })
    }

    fn resolve_project(&self, _: v1::ResolveProjectRequest) -> Answer<'_, v1::Project> {
        Box::pin(async {
            Err(ApiError::Failed {
                detail: "the store".to_string(),
            })
        })
    }

    fn get_project(&self, request: v1::GetProjectRequest) -> Answer<'_, v1::Project> {
        Box::pin(async move {
            Ok(v1::Project {
                name: request.name,
                ..v1::Project::default()
            })
        })
    }

    fn get_session(&self, request: v1::GetSessionRequest) -> Answer<'_, v1::Session> {
        *self.session_reads.lock().unwrap() += 1;
        Box::pin(async move {
            Ok(v1::Session {
                name: request.name,
                ..v1::Session::default()
            })
        })
    }

    fn list_sessions(
        &self,
        request: v1::ListSessionsRequest,
    ) -> Answer<'_, v1::ListSessionsResponse> {
        Box::pin(async move {
            Ok(v1::ListSessionsResponse {
                sessions: vec![v1::Session {
                    name: format!("{}/sessions/listed", request.parent),
                    ..v1::Session::default()
                }],
                ..v1::ListSessionsResponse::default()
            })
        })
    }

    fn create_run(&self, request: v1::CreateRunRequest) -> Answer<'_, v1::Run> {
        Box::pin(async move { Scripted::create(request) })
    }

    fn get_run(&self, request: v1::GetRunRequest) -> Answer<'_, v1::Run> {
        Box::pin(async move {
            Ok(v1::Run {
                name: request.name,
                ..v1::Run::default()
            })
        })
    }

    fn build_container_image(
        &self,
        _: v1::BuildContainerImageRequest,
    ) -> Answer<'_, daemon_api::ContainerStream<v1::ImageBuildEvent>> {
        Box::pin(async {
            Ok(daemon_api::ContainerStream::told(vec![
                Ok(v1::ImageBuildEvent {
                    event: Some(v1::image_build_event::Event::OutputLine(
                        "STEP 1".to_string(),
                    )),
                }),
                Err(ApiError::Failed {
                    detail: "the build failed".to_string(),
                }),
                // Nothing is told after a failure.
                Ok(v1::ImageBuildEvent {
                    event: Some(v1::image_build_event::Event::OutputLine(
                        "never".to_string(),
                    )),
                }),
            ]))
        })
    }

    fn watch_run(&self, _: v1::WatchRunRequest) -> Answer<'_, daemon_api::RunStream> {
        Box::pin(async { Ok(daemon_api::RunStream::told(run_events())) })
    }

    fn watch_session(&self, _: v1::WatchSessionRequest) -> Answer<'_, daemon_api::SessionTail> {
        Box::pin(async {
            Ok(daemon_api::SessionTail::idle(
                std::time::Duration::from_millis(50),
            ))
        })
    }

    fn watch_approvals(
        &self,
        _: v1::WatchApprovalsRequest,
    ) -> Answer<'_, daemon_api::ApprovalTail> {
        Box::pin(async { Ok(daemon_api::ApprovalTail::told(asks_told())) })
    }

    fn get_transcript(&self, request: v1::GetTranscriptRequest) -> Answer<'_, v1::Transcript> {
        Box::pin(async move {
            Ok(v1::Transcript {
                name: request.name,
                ..v1::Transcript::default()
            })
        })
    }

    fn assemble_context(
        &self,
        request: v1::AssembleContextRequest,
    ) -> Answer<'_, v1::AssembledContext> {
        *self.assembled.lock().unwrap() += 1;
        Box::pin(async move {
            Ok(v1::AssembledContext {
                context: request.fragments.join(","),
                ..v1::AssembledContext::default()
            })
        })
    }

    fn list_agents(
        &self,
        request: v1::ListAgentsRequest,
    ) -> Answer<'_, daemon_api::Read<v1::ListAgentsResponse>> {
        Box::pin(async move {
            Ok(daemon_api::Read {
                answer: v1::ListAgentsResponse {
                    agents: vec![v1::Agent {
                        name: format!("{}/agents/dev", request.parent),
                        ..<v1::Agent as Default>::default()
                    }],
                    next_page_token: String::new(),
                },
                notices: vec![
                    v1::Notice {
                        code: "library-api-notice-tree-in-motion".to_string(),
                        ..v1::Notice::default()
                    },
                    v1::Notice {
                        code: "second".to_string(),
                        ..v1::Notice::default()
                    },
                ],
            })
        })
    }

    fn create_hand_off(&self, request: v1::CreateHandOffRequest) -> Answer<'_, v1::HandOff> {
        self.requesters.lock().unwrap().push(request.owner.clone());
        Box::pin(async move {
            Ok(v1::HandOff {
                name: format!("{}/handOffs/{}", request.parent, request.hand_off_id),
                engine: String::new(),
                project: request.project,
                ..v1::HandOff::default()
            })
        })
    }

    fn search_sessions(
        &self,
        request: v1::SearchSessionsRequest,
    ) -> Answer<'_, v1::ListSessionsResponse> {
        Box::pin(async move {
            Ok(v1::ListSessionsResponse {
                sessions: vec![v1::Session {
                    name: format!("{}/sessions/{}", request.parent, request.words.join("-")),
                    ..v1::Session::default()
                }],
                ..v1::ListSessionsResponse::default()
            })
        })
    }

    fn delete_session(
        &self,
        request: v1::DeleteSessionRequest,
    ) -> Answer<'_, v1::DeleteSessionResponse> {
        Box::pin(async move {
            match request.validate_only {
                true => Ok(v1::DeleteSessionResponse {
                    name: request.name,
                    ..v1::DeleteSessionResponse::default()
                }),
                false => Err(daemon_api::ApiRefusal::of(&v1::RemovalRefusal {
                    name: request.name,
                    reason: v1::removal_refusal::Reason::Kept as i32,
                    plan: Some(v1::DeleteSessionResponse {
                        authored: vec!["notes.md".to_string()],
                        ..v1::DeleteSessionResponse::default()
                    }),
                    ..v1::RemovalRefusal::default()
                })
                .into()),
            }
        })
    }

    fn get_trust(&self, request: v1::GetTrustRequest) -> Answer<'_, v1::Trust> {
        Box::pin(async move {
            Ok(v1::Trust {
                name: request.name,
                ..v1::Trust::default()
            })
        })
    }

    fn list_trusts(&self, _: v1::ListTrustsRequest) -> Answer<'_, v1::ListTrustsResponse> {
        Box::pin(async {
            Ok(v1::ListTrustsResponse {
                trusts: vec![v1::Trust {
                    name: "projects/calm-otter/trust".to_string(),
                    ..v1::Trust::default()
                }],
                ..v1::ListTrustsResponse::default()
            })
        })
    }

    fn create_approval(&self, request: v1::CreateApprovalRequest) -> Answer<'_, v1::Approval> {
        Box::pin(async move {
            Ok(v1::Approval {
                name: format!("created/{}", request.engine_request_id),
                ..v1::Approval::default()
            })
        })
    }

    fn get_approval(&self, request: v1::GetApprovalRequest) -> Answer<'_, v1::Approval> {
        Box::pin(async move {
            Ok(v1::Approval {
                name: format!("got/{}", request.name),
                ..v1::Approval::default()
            })
        })
    }

    fn send_message(&self, request: v1::SendMessageRequest) -> Answer<'_, v1::SendMessageResponse> {
        self.requesters
            .lock()
            .unwrap()
            .push(request.requester.clone());
        Box::pin(async move {
            Ok(v1::SendMessageResponse {
                message_id: format!("sent/{}", request.name),
                ..v1::SendMessageResponse::default()
            })
        })
    }

    fn get_tree_state(&self, request: v1::GetTreeStateRequest) -> Answer<'_, v1::TreeState> {
        self.trees.lock().unwrap().push(request.tree.clone());
        Box::pin(async move {
            let entry = |path: &str| v1::TreeEntry {
                path: path.to_string(),
                content_id: format!("id-of-{path}"),
            };
            Ok(v1::TreeState {
                tree: request.tree,
                head: String::new(),
                entries: vec![
                    entry("docs/a.md"),
                    entry("secrets/k.env"),
                    entry("src/x.rs"),
                ],
            })
        })
    }

    fn close_session(
        &self,
        request: v1::CloseSessionRequest,
    ) -> Answer<'_, v1::CloseSessionResponse> {
        self.requesters
            .lock()
            .unwrap()
            .push(request.requester.clone());
        Box::pin(async move {
            Ok(v1::CloseSessionResponse {
                session: Some(v1::Session {
                    name: format!("closed/{}", request.name),
                    ..v1::Session::default()
                }),
                applied: Some(true),
            })
        })
    }

    fn stop_session(&self, request: v1::StopSessionRequest) -> Answer<'_, v1::StopSessionResponse> {
        Box::pin(async move {
            Ok(v1::StopSessionResponse {
                session: Some(v1::Session {
                    name: format!("stopped/{}", request.name),
                    ..v1::Session::default()
                }),
                applied: Some(true),
            })
        })
    }

    fn answer_approval(
        &self,
        request: v1::AnswerApprovalRequest,
    ) -> Answer<'_, v1::AnswerApprovalResponse> {
        Box::pin(async move {
            Ok(v1::AnswerApprovalResponse {
                approval: Some(v1::Approval {
                    name: format!("answered/{}/{}", request.name, request.option),
                    ..v1::Approval::default()
                }),
                applied: Some(true),
            })
        })
    }

    fn list_approvals(
        &self,
        request: v1::ListApprovalsRequest,
    ) -> Answer<'_, v1::ListApprovalsResponse> {
        Box::pin(async move {
            Ok(v1::ListApprovalsResponse {
                approvals: vec![v1::Approval {
                    name: format!("listed/{}", request.root),
                    ..v1::Approval::default()
                }],
                ..v1::ListApprovalsResponse::default()
            })
        })
    }

    fn wait_approval(&self, request: v1::WaitApprovalRequest) -> Answer<'_, v1::Approval> {
        Box::pin(async move {
            Ok(v1::Approval {
                name: format!("waited/{}", request.name),
                ..v1::Approval::default()
            })
        })
    }

    fn sweep_sessions(&self, _: v1::SweepSessionsRequest) -> Answer<'_, v1::SweepSessionsResponse> {
        Box::pin(async {
            Ok(v1::SweepSessionsResponse {
                purge_cutoff: "2026-08-14".to_string(),
                ..v1::SweepSessionsResponse::default()
            })
        })
    }
}

/// At most this many of a watch's events are read: more is a watch that
/// never ends.
const WATCH_BOUND: usize = 16;

/// A watch's events, read to its end, which must come within
/// [`WATCH_BOUND`] of them. Bounded, as daemon-application's tests read
/// theirs, so a stream that never ends fails its test at once instead of
/// growing a `Vec` until the machine has no memory left (a mutant did that
/// twice on 2026-11-15, to about 70 GB).
async fn watched(stream: &mut tonic::Streaming<v1::RunEvent>) -> Vec<v1::RunEvent> {
    let mut events = Vec::new();
    while let Some(event) = stream.message().await.unwrap() {
        events.push(event);
        assert!(
            events.len() < WATCH_BOUND,
            "the watch never ended: {events:?}"
        );
    }
    events
}

/// A run's events as the scripted `WatchRun` streams them: two, then its
/// end, each as the stream is read.
fn run_events() -> Vec<v1::RunEvent> {
    let event = |event| v1::RunEvent {
        event: Some(event),
        ..Default::default()
    };
    vec![
        event(v1::run_event::Event::Notice(v1::Notice {
            code: "n".to_string(),
            ..v1::Notice::default()
        })),
        event(v1::run_event::Event::Reply("HELLO".to_string())),
        event(v1::run_event::Event::End(v1::RunEnd::default())),
    ]
}

/// The run RPCs' use cases (U4): a run created as asked, read, and watched;
/// a TERMINAL run not served yet.
impl Scripted {
    fn create(request: v1::CreateRunRequest) -> Result<v1::Run, ApiError> {
        match v1::run::Mode::try_from(request.mode) {
            Ok(v1::run::Mode::OneShot) => Ok(v1::Run {
                name: format!("{}/runs/r1", request.parent),
                ..v1::Run::default()
            }),
            _ => Err(ApiError::Unimplemented {
                method: "CreateRun(TERMINAL)".to_string(),
            }),
        }
    }
}

/// Serve `calls` on a loopback port of a runtime with ONE worker; a
/// channel to it.
async fn serve(calls: Arc<Scripted>) -> Channel {
    let token = run_token();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = crate::service(calls, UserGate::new(&token));
    tokio::spawn(
        Server::builder()
            .add_service(service)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap()
}

fn run_token() -> run_ports::Token {
    run_ports::Token::from_text(BEARER).unwrap()
}

/// Every package this build sends, the daemon API's the first (the tests of
/// this service call `ctxloom.v1`'s, whose path the offer must name).
fn first_offer() -> String {
    daemon_api::offer()
        .text()
        .replace("ctxloom.v2", "ctxloom.v1")
}

/// `message` presenting `bearer` and offering every package this build sends.
fn with_bearer<T>(message: T, bearer: &str) -> Request<T> {
    with_offer(message, bearer, &first_offer())
}

/// `message` presenting `bearer` and offering `offer`.
fn with_offer<T>(message: T, bearer: &str, offer: &str) -> Request<T> {
    let mut request = Request::new(message);
    request
        .metadata_mut()
        .insert("authorization", format!("Bearer {bearer}").parse().unwrap());
    request
        .metadata_mut()
        .insert(daemon_proto::API_METADATA, offer.parse().unwrap());
    request
}

/// What an answer's `ctxloom-api` header echoes.
fn echoed(metadata: &tonic::metadata::MetadataMap) -> Option<String> {
    metadata
        .get(daemon_proto::API_METADATA)
        .map(|value| value.to_str().unwrap().to_string())
}

/// The user bearer admits a call, which is answered with its use case's answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_user_bearer_is_answered() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let name = "projects/calm-otter/sessions/amber-swift-owl".to_string();
    let session = client
        .get_session(with_bearer(
            v1::GetSessionRequest {
                name: name.clone(),
                detail: false,
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(session.name, name);
}

/// No bearer, another bearer or another scheme is a bare UNAUTHENTICATED, the same for each, naming
/// no reason of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn anything_but_the_user_bearer_is_a_bare_unauthenticated() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let other = "22222222222222222222222222222222222222222222222222222222222222bb"; // gitleaks:allow
    let mut answers = Vec::new();
    for request in [
        Request::new(v1::GetDaemonRequest::default()),
        with_bearer(v1::GetDaemonRequest::default(), other),
    ] {
        let status = client.get_daemon(request).await.unwrap_err();
        assert_eq!(status.code(), Code::Unauthenticated);
        answers.push(status.message().to_string());
    }
    assert_eq!(answers[0], answers[1], "nothing says why");
}

/// A refusal is answered under its declared status with the typed refusal message in
/// google.rpc.Status.details (S11).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_refusal_carries_its_typed_message_in_the_details() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let status = client
        .stop_daemon(with_bearer(v1::StopDaemonRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::FailedPrecondition);
    let details = super::RpcStatus::decode(status.details()).unwrap();
    assert_eq!(details.code, Code::FailedPrecondition as i32);
    let hosting = v1::DaemonHosting::decode(details.details[0].value.as_slice()).unwrap();
    assert_eq!(hosting.harps, ["brisk-copper-moth"]);
    assert!(details.details[0]
        .type_url
        .ends_with("ctxloom.v1.DaemonHosting"));
}

/// A use case failure is answered INTERNAL, through the infrastructure root.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_failure_is_internal() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let status = client
        .resolve_project(with_bearer(v1::ResolveProjectRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Internal);
    assert_eq!(
        Infrastructure::read(status.code() as i32, &[]),
        Some(Infrastructure::Failed),
        "answered through the infrastructure root"
    );
}

/// Every RPC not served is UNIMPLEMENTED to the user bearer alone; a plain build's DeleteSession
/// and SweepSessions too, which plain-destroy-check.sh probes (M5).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_rpc_not_served_is_unimplemented_to_the_user_bearer() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let status = client
        .export_skill(with_bearer(v1::ExportSkillRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unimplemented);
    assert_eq!(
        Infrastructure::read(status.code() as i32, &[]),
        Some(Infrastructure::Unimplemented),
        "answered through the infrastructure root"
    );
}

/// GetTranscript and AssembleContext are served, each answering its use case's answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_transcript_and_the_assembly_are_served() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let transcript = client
        .get_transcript(with_bearer(
            v1::GetTranscriptRequest {
                name: "projects/calm-otter/sessions/amber-swift-owl/transcript".to_string(),
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(
        transcript.name,
        "projects/calm-otter/sessions/amber-swift-owl/transcript"
    );
    let assembled = client
        .assemble_context(with_bearer(
            v1::AssembleContextRequest {
                fragments: vec!["a".to_string(), "b".to_string()],
                ..v1::AssembleContextRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(assembled.context, "a,b");
}

/// A call is judged by the packages its `ctxloom-api` header offers, never by its client's stamp or
/// body: an offer of a newer package than the daemon accepts is refused failed-precondition with
/// the typed `ClientRevisionNewer` naming the ranges and its use case never runs; an offer of the
/// daemon's revision is answered and agreed, whatever stamp it carries.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_offer_of_another_revision_is_refused_before_its_use_case() {
    let calls = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(serve(Arc::clone(&calls)).await);
    let assemble = |offer: &str| {
        with_offer(
            v1::AssembleContextRequest {
                fragments: vec!["a".to_string()],
                ..v1::AssembleContextRequest::default()
            },
            BEARER,
            offer,
        )
    };
    let newer = "ctxloom.v1,ctxloom.sessions.v2";
    let status = client.assemble_context(assemble(newer)).await.unwrap_err();
    assert_eq!(status.code(), Code::FailedPrecondition);
    let details = super::RpcStatus::decode(status.details()).unwrap();
    let refused = v1::ClientRevisionNewer::decode(details.details[0].value.as_slice()).unwrap();
    assert_eq!(refused.package, "ctxloom.sessions.v2");
    assert_eq!(refused.accepts, daemon_api::accepts());
    assert_eq!(*calls.assembled.lock().unwrap(), 0, "no use case ran");
    assert!(calls.agreed.lock().unwrap().is_empty());
    for stamp in ["v1.2.3-abc", "v1.2.4-def", "v0.0.1-old"] {
        let mut request = assemble(&first_offer());
        request.get_mut().caller = Some(v1::Caller {
            client: Some(v1::Client {
                kind: v1::client::Kind::Mcp as i32,
                version: stamp.to_string(),
                ..v1::Client::default()
            }),
            ..v1::Caller::default()
        });
        let answered = client.assemble_context(request).await.unwrap().into_inner();
        assert_eq!(answered.context, "a");
    }
    assert_eq!(*calls.assembled.lock().unwrap(), 3);
}

/// An offer that does not read, or one that names no `ctxloom` family package, is refused with what
/// the daemon accepts, whatever the call.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_offer_that_does_not_read_or_omits_the_api_is_refused() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let status = client
        .get_session(with_offer(
            v1::GetSessionRequest::default(),
            BEARER,
            "ctxloom.v1,ctxloom.v2",
        ))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::FailedPrecondition);
    let details = super::RpcStatus::decode(status.details()).unwrap();
    let refused = v1::ClientRevisionUnoffered::decode(details.details[0].value.as_slice()).unwrap();
    assert_eq!(refused.offered, "ctxloom.v1,ctxloom.v2");
    let status = client
        .get_session(with_offer(
            v1::GetSessionRequest::default(),
            BEARER,
            "ctxloom.sessions.v1",
        ))
        .await
        .unwrap_err();
    let details = super::RpcStatus::decode(status.details()).unwrap();
    let refused =
        v1::ClientRevisionUnliftable::decode(details.details[0].value.as_slice()).unwrap();
    assert_eq!(refused.package, "ctxloom.v1");
}

/// The answer echoes the packages agreed, in the daemon's family order and only those offered; a
/// value repeated across header lines is one offer (RFC 9110 section 5.3), and each agreement is
/// told.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_answer_echoes_the_packages_agreed_in_the_daemons_order() {
    let calls = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(serve(Arc::clone(&calls)).await);
    let answered = client
        .get_session(with_offer(
            v1::GetSessionRequest::default(),
            BEARER,
            "ctxloom.trust.v1, ctxloom.v1",
        ))
        .await
        .unwrap();
    assert_eq!(
        echoed(answered.metadata()).as_deref(),
        Some("ctxloom.v1,ctxloom.trust.v1")
    );
    let mut split = with_bearer(v1::GetSessionRequest::default(), BEARER);
    split
        .metadata_mut()
        .insert(daemon_proto::API_METADATA, "ctxloom.v1".parse().unwrap());
    split.metadata_mut().append(
        daemon_proto::API_METADATA,
        "ctxloom.runs.v1".parse().unwrap(),
    );
    let answered = client.get_session(split).await.unwrap();
    assert_eq!(
        echoed(answered.metadata()).as_deref(),
        Some("ctxloom.v1,ctxloom.runs.v1")
    );
    assert_eq!(
        calls.agreed.lock().unwrap().len(),
        2,
        "each agreement is told"
    );
}

/// A library read answers its message and the notices the read said ride its response metadata in
/// order, apart from the standing warnings (owner ruling 2026-11-17).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_library_read_s_notices_ride_its_metadata() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let response = client
        .list_agents(with_bearer(
            v1::ListAgentsRequest {
                parent: "projects/calm-otter".to_string(),
                ..v1::ListAgentsRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap();
    let codes: Vec<String> = response
        .metadata()
        .get_all_bin(daemon_proto::NOTICE_METADATA)
        .iter()
        .map(|value| v1::Notice::decode(value.to_bytes().unwrap()).unwrap().code)
        .collect();
    assert_eq!(codes, ["library-api-notice-tree-in-motion", "second"]);
    assert_eq!(
        response
            .metadata()
            .get_all_bin(daemon_proto::WARNING_METADATA)
            .iter()
            .count(),
        0
    );
    assert_eq!(
        response.into_inner().agents[0].name,
        "projects/calm-otter/agents/dev"
    );
}

/// A call without the user bearer is the same bare UNAUTHENTICATED whether its RPC is served or
/// not, so a caller that is not the user learns nothing, not even which RPCs the API serves (owner:
/// gate first, everything).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_rpc_not_served_is_a_bare_unauthenticated_without_the_user_bearer() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let other = "22222222222222222222222222222222222222222222222222222222222222bb"; // gitleaks:allow
    let served = client
        .get_daemon(Request::new(v1::GetDaemonRequest::default()))
        .await
        .unwrap_err();
    assert_eq!(served.code(), Code::Unauthenticated);
    let unserved = [
        client
            .delete_session(Request::new(v1::DeleteSessionRequest::default()))
            .await
            .unwrap_err(),
        client
            .sweep_sessions(with_bearer(v1::SweepSessionsRequest::default(), other))
            .await
            .unwrap_err(),
        client
            .get_transcript(Request::new(v1::GetTranscriptRequest::default()))
            .await
            .unwrap_err(),
    ];
    for status in unserved {
        assert_eq!(status.code(), Code::Unauthenticated);
        assert_eq!(status.message(), served.message(), "nothing says which");
    }
}

/// A use case that blocks its thread holds a blocking-pool thread, not the runtime's one worker, so
/// another call is answered meanwhile (M10).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_blocked_use_case_holds_no_async_worker() {
    let (release, released) = mpsc::channel();
    let calls = Arc::new(Scripted {
        release: Mutex::new(Some(released)),
        ..Scripted::default()
    });
    let channel = serve(calls).await;
    let mut blocked = CtxloomClient::new(channel.clone());
    let waiting = tokio::spawn(async move {
        blocked
            .get_daemon(with_bearer(v1::GetDaemonRequest::default(), BEARER))
            .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut other = CtxloomClient::new(channel);
    let answered = tokio::time::timeout(
        Duration::from_secs(5),
        other.get_session(with_bearer(v1::GetSessionRequest::default(), BEARER)),
    )
    .await
    .expect("answered while the other use case blocks");
    assert!(answered.is_ok());
    release.send(()).unwrap();
    assert_eq!(waiting.await.unwrap().unwrap().into_inner().pid, 7);
}

/// `pool` blocking threads, each held by a parked `GetDaemon` (known held:
/// each said it entered), then one more call, `GetSession`. Returns how that
/// call fared within `patience`, and whether it answered once the latch
/// opened.
fn one_call_beyond_a_full_pool(pool: usize, patience: Duration) -> (bool, bool) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(pool)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async move {
        let (entered, entries) = mpsc::channel();
        let open = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let calls = Arc::new(Scripted {
            parked: Some(Parked {
                entered: Mutex::new(entered),
                open: Arc::clone(&open),
            }),
            ..Scripted::default()
        });
        let channel = serve(calls).await;
        let parked: Vec<_> = (0..pool)
            .map(|_| {
                let mut client = CtxloomClient::new(channel.clone());
                tokio::spawn(async move {
                    client
                        .get_daemon(with_bearer(v1::GetDaemonRequest::default(), BEARER))
                        .await
                })
            })
            .collect();
        for _ in 0..pool {
            tokio::task::block_in_place(|| entries.recv_timeout(Duration::from_secs(10)))
                .expect("every pool thread is held by a parked call");
        }
        let mut client = CtxloomClient::new(channel);
        let beyond = tokio::spawn(async move {
            client
                .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
                .await
        });
        tokio::pin!(beyond);
        let in_time = tokio::time::timeout(patience, &mut beyond).await.is_ok();
        let (latch, opened) = &*open;
        *latch.lock().unwrap() = true;
        opened.notify_all();
        let after = in_time || beyond.await.unwrap().is_ok();
        for call in parked {
            call.await.unwrap().unwrap();
        }
        (in_time, after)
    })
}

/// With every blocking-pool thread held by a stuck call, the next call queues behind them and is
/// answered only once one finishes: the pool's size is the whole bound on stuck calls (viewless-
/// porridge).
#[test]
fn a_call_beyond_a_full_pool_waits_for_a_thread_and_is_then_answered() {
    let (in_time, after) = one_call_beyond_a_full_pool(4, Duration::from_millis(500));
    assert!(!in_time, "it queued: no thread was free to answer it");
    assert!(after, "it was answered once a thread was free");
}

/// A call must not wait on stuck ones forever: it is answered or refused in time while the blocking
/// pool is held. Ignored until the serving-model decision is made, because `Served::answer` queues
/// every RPC on the pool with no cap and no deadline, the 2026-12-07 wedge's signature (viewless-
/// porridge).
#[test]
#[ignore = "viewless-porridge: Served::answer queues behind a full blocking pool with no cap or deadline; the fix is a serving-model decision"]
fn a_call_beyond_a_full_pool_is_answered_or_refused_in_time() {
    let (in_time, _) = one_call_beyond_a_full_pool(4, Duration::from_secs(2));
    assert!(in_time, "answered or refused while the pool is held");
}

/// `workers` async workers and a roomy blocking pool; `workers` session
/// reads, each held inside the call `hold` scripted to park (known: each said
/// it entered). Then `GetDaemon`. Returns whether it answered within
/// `patience`, and checks it answers once the latch opens.
///
/// Nothing here awaits on the runtime under test: the test thread waits on
/// std channels, so a runtime whose workers are all held cannot hold the
/// test's own timeout.
fn get_daemon_while_every_worker_reads(
    workers: usize,
    patience: Duration,
    hold: impl FnOnce(Parked) -> Scripted,
) -> bool {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(64)
        .enable_all()
        .build()
        .unwrap();
    let (entered, entries) = mpsc::channel();
    let open = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let calls = Arc::new(hold(Parked {
        entered: Mutex::new(entered),
        open: Arc::clone(&open),
    }));
    let channel = runtime.block_on(serve(calls));
    let reads: Vec<_> = (0..workers)
        .map(|_| {
            let mut client = CtxloomClient::new(channel.clone());
            runtime.spawn(async move {
                client
                    .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
                    .await
            })
        })
        .collect();
    for _ in 0..workers {
        entries
            .recv_timeout(Duration::from_secs(10))
            .expect("every async worker is held inside as_of");
    }
    let (answered, answers) = mpsc::channel();
    let mut client = CtxloomClient::new(channel);
    runtime.spawn(async move {
        let daemon = client
            .get_daemon(with_bearer(v1::GetDaemonRequest::default(), BEARER))
            .await;
        let _ = answered.send(daemon.is_ok());
    });
    let in_time = answers.recv_timeout(patience).is_ok();
    let (latch, opened) = &*open;
    *latch.lock().unwrap() = true;
    opened.notify_all();
    assert!(
        in_time || answers.recv_timeout(Duration::from_secs(10)) == Ok(true),
        "it was answered once the latch opened"
    );
    for read in reads {
        assert!(runtime.block_on(read).unwrap().is_ok());
    }
    in_time
}

/// One stuck read-model lock must not wedge the listener: `Calls::as_of` runs on the blocking pool,
/// so as many readers as the runtime has workers, each on a held model, leave every worker free to
/// poll GetDaemon (viewless-porridge).
#[test]
fn a_get_daemon_is_answered_while_every_async_worker_is_held_in_as_of() {
    let in_time =
        get_daemon_while_every_worker_reads(2, Duration::from_secs(2), |parked| Scripted {
            as_of_parked: Some(parked),
            ..Scripted::default()
        });
    assert!(in_time, "answered while the workers are held");
}

/// The standing warnings every answer carries are read on the blocking pool, so as many answers as
/// the runtime has workers parked reading them leave the listener free to answer GetDaemon
/// (viewless-porridge).
#[test]
fn a_get_daemon_is_answered_while_every_answer_is_held_reading_the_warnings() {
    let in_time =
        get_daemon_while_every_worker_reads(2, Duration::from_secs(2), |parked| Scripted {
            warnings_parked: Some((parked, std::sync::atomic::AtomicUsize::new(2))),
            ..Scripted::default()
        });
    assert!(in_time, "answered while the workers are held");
}

/// A `purge` build serves DeleteSession and SweepSessions; a refused removal is its typed refusal
/// with its plan inside, in the details (M5).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_destroy_build_serves_delete_and_sweep() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let plan = client
        .delete_session(with_bearer(
            v1::DeleteSessionRequest {
                name: "projects/p/sessions/s".to_string(),
                validate_only: true,
                ..v1::DeleteSessionRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(plan.name, "projects/p/sessions/s");
    let status = client
        .delete_session(with_bearer(v1::DeleteSessionRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::FailedPrecondition);
    let details = super::RpcStatus::decode(status.details()).unwrap();
    let refused: v1::RemovalRefusal = details.details[0].to_msg().unwrap();
    assert_eq!(refused.plan.unwrap().authored, ["notes.md"]);
    let swept = client
        .sweep_sessions(with_bearer(v1::SweepSessionsRequest::default(), BEARER))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(swept.purge_cutoff, "2026-08-14");
}

/// GetProject, ListSessions and SearchSessions are answered with what their use cases answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_reads_answer_their_use_cases() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let project = client
        .get_project(with_bearer(
            v1::GetProjectRequest {
                name: "projects/calm-otter".to_string(),
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(project.name, "projects/calm-otter");
    let names = |listed: v1::ListSessionsResponse| {
        listed
            .sessions
            .into_iter()
            .map(|session| session.name)
            .collect::<Vec<_>>()
    };
    let listed = client
        .list_sessions(with_bearer(
            v1::ListSessionsRequest {
                parent: "projects/calm-otter".to_string(),
                ..v1::ListSessionsRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(names(listed), ["projects/calm-otter/sessions/listed"]);
    let found = client
        .search_sessions(with_bearer(
            v1::SearchSessionsRequest {
                parent: "projects/calm-otter".to_string(),
                words: vec!["lock".to_string(), "file".to_string()],
                ..v1::SearchSessionsRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(names(found), ["projects/calm-otter/sessions/lock-file"]);
}

/// A service ready only when it says so.
#[derive(Clone)]
struct Readiness(bool);

impl tonic::codegen::Service<tonic::codegen::http::Request<tonic::body::Body>> for Readiness {
    type Response = tonic::codegen::http::Response<tonic::body::Body>;
    type Error = std::convert::Infallible;
    type Future = std::future::Ready<Result<Self::Response, Self::Error>>;

    fn poll_ready(
        &mut self,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        match self.0 {
            true => std::task::Poll::Ready(Ok(())),
            false => std::task::Poll::Pending,
        }
    }

    fn call(&mut self, _: tonic::codegen::http::Request<tonic::body::Body>) -> Self::Future {
        std::future::ready(Ok(tonic::codegen::http::Response::new(
            tonic::body::Body::empty(),
        )))
    }
}

/// The gate is ready when the service it guards is, and not before.
#[test]
fn the_gate_is_ready_when_its_service_is() {
    use tonic::codegen::Service;
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let gated = |ready| super::Gated {
        inner: Readiness(ready),
        gate: Arc::new(UserGate::new(&run_token())),
    };
    assert!(gated(false).poll_ready(&mut cx).is_pending());
    assert!(matches!(
        gated(true).poll_ready(&mut cx),
        std::task::Poll::Ready(Ok(()))
    ));
}

/// The warnings' and the told calls' wrappers are each ready when the service they wrap is, never
/// before, because a wrapper answers for the service it is given.
#[test]
fn the_warned_and_told_wrappers_are_ready_when_their_service_is() {
    use tonic::codegen::Service;
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let warned = |ready| super::Warned {
        inner: Readiness(ready),
        calls: Arc::<Scripted>::default(),
    };
    let told = |ready| crate::telling(Readiness(ready), Arc::new(|_: &str| {}));
    assert!(warned(false).poll_ready(&mut cx).is_pending());
    assert!(matches!(
        warned(true).poll_ready(&mut cx),
        std::task::Poll::Ready(Ok(()))
    ));
    assert!(told(false).poll_ready(&mut cx).is_pending());
    assert!(matches!(
        told(true).poll_ready(&mut cx),
        std::task::Poll::Ready(Ok(()))
    ));
}

/// CreateRun and GetRun are their use cases' answers, a TERMINAL run is UNIMPLEMENTED until it is
/// served, and WatchRun streams every event its use case gives, in order and positioned, then ends
/// (U4).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_runs_are_served_and_a_watch_streams_every_event() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let run = client
        .create_run(with_bearer(
            v1::CreateRunRequest {
                parent: "projects/calm-otter".to_string(),
                mode: v1::run::Mode::OneShot as i32,
                ..v1::CreateRunRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(run.name, "projects/calm-otter/runs/r1");
    let terminal = client
        .create_run(with_bearer(
            v1::CreateRunRequest {
                mode: v1::run::Mode::Terminal as i32,
                ..v1::CreateRunRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap_err();
    assert_eq!(terminal.code(), Code::Unimplemented);
    let got = client
        .get_run(with_bearer(
            v1::GetRunRequest {
                name: run.name.clone(),
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(got.name, run.name);
    let mut stream = client
        .watch_run(with_bearer(
            v1::WatchRunRequest {
                name: run.name,
                ..Default::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    let positioned: Vec<_> = run_events()
        .into_iter()
        .zip(0..)
        .map(|(event, position)| v1::RunEvent { position, ..event })
        .collect();
    assert_eq!(watched(&mut stream).await, positioned);
}

/// A watch is gated as every call is: without the user bearer it is a bare UNAUTHENTICATED, never a
/// stream.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_watch_without_the_user_bearer_is_unauthenticated() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let status = client
        .watch_run(Request::new(v1::WatchRunRequest::default()))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unauthenticated);
}

/// `serve`, with at most `watches` watch streams open at once.
async fn serve_limited(calls: Arc<Scripted>, watches: usize) -> Channel {
    let token = run_token();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = crate::service_limited(calls, UserGate::new(&token), watches);
    tokio::spawn(
        Server::builder()
            .add_service(service)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap()
}

fn session_watch() -> Request<v1::WatchSessionRequest> {
    with_bearer(
        v1::WatchSessionRequest {
            name: "projects/calm-otter/sessions/amber-swift-owl".to_string(),
        },
        BEARER,
    )
}

/// A caller holds a bounded number of watch streams open: past the cap the next is
/// RESOURCE_EXHAUSTED, whichever watch it is, and a stream that ends gives its place back.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn watches_past_the_cap_are_refused_and_an_ended_one_gives_its_place_back() {
    let mut client = CtxloomClient::new(serve_limited(Arc::default(), 2).await);
    let first = client.watch_session(session_watch()).await.unwrap();
    let _second = client.watch_session(session_watch()).await.unwrap();
    let refused = client.watch_session(session_watch()).await.unwrap_err();
    assert_eq!(refused.code(), Code::ResourceExhausted);
    let other_watch = client
        .watch_run(with_bearer(v1::WatchRunRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(other_watch.code(), Code::ResourceExhausted);
    drop(first);
    let mut admitted = None;
    for _ in 0..100 {
        match client.watch_session(session_watch()).await {
            Ok(stream) => {
                admitted = Some(stream);
                break;
            }
            Err(status) => {
                assert_eq!(status.code(), Code::ResourceExhausted);
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
    }
    assert!(admitted.is_some(), "the ended watch's place is given back");
}

/// A session watch still open at the daemon's exit is a holder of the store its read models sit on:
/// ending the holders cuts its pump and returns once it has let go of its tail, so the store closes
/// with nothing of the watch's left.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_watch_open_at_shutdown_is_ended_and_let_go_of_by_the_holders_ending() {
    let token = run_token();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let holders = daemon_api::Holders::default();
    let (service, _) = crate::services_accepting(
        Arc::<Scripted>::default(),
        UserGate::new(&token),
        daemon_api::accepts(),
        holders.clone(),
    );
    tokio::spawn(
        Server::builder()
            .add_service(service)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    let channel = Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    let mut client = CtxloomClient::new(channel);
    let mut stream = client
        .watch_session(session_watch())
        .await
        .unwrap()
        .into_inner();
    assert_eq!(holders.open(), 1, "the open watch's pump is registered");
    holders.end().await;
    assert_eq!(holders.open(), 0, "its pump has let go");
    // Its stream ends once its opening signal is read.
    while stream.message().await.unwrap().is_some() {}
}

/// The approvals watch is a store holder like every other watch: open at the daemon's exit it is
/// registered, and the holders' ending ends it and lets go of its tail before the store closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_approvals_watch_open_at_shutdown_is_ended_and_let_go_of_by_the_holders_ending() {
    let token = run_token();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let holders = daemon_api::Holders::default();
    let (service, _) = crate::services_accepting(
        Arc::<Scripted>::default(),
        UserGate::new(&token),
        daemon_api::accepts(),
        holders.clone(),
    );
    tokio::spawn(
        Server::builder()
            .add_service(service)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    let channel = Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    let mut client = CtxloomClient::new(channel);
    let request = v1::WatchApprovalsRequest {
        parent: "projects/calm-otter".to_string(),
        waiting: true,
        ..v1::WatchApprovalsRequest::default()
    };
    let mut stream = client
        .watch_approvals(with_bearer(request, BEARER))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(
        holders.open(),
        1,
        "the open approvals watch's pump is registered"
    );
    holders.end().await;
    assert_eq!(holders.open(), 0, "its pump has let go");
    while stream.message().await.unwrap().is_some() {}
}

/// Calls that are not watches are never counted against the watch cap.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_call_that_is_no_watch_is_answered_while_the_watches_are_full() {
    let mut client = CtxloomClient::new(serve_limited(Arc::default(), 1).await);
    let _held = client.watch_session(session_watch()).await.unwrap();
    client
        .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
        .await
        .unwrap();
}

/// WatchSession streams its tail's signals (the opening one, then each keepalive) behind the user
/// bearer as every call is: the stream stays open and its end is the client's.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_session_watch_streams_its_signals_behind_the_bearer() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let request = || v1::WatchSessionRequest {
        name: "projects/calm-otter/sessions/amber-swift-owl".to_string(),
    };
    let mut stream = client
        .watch_session(with_bearer(request(), BEARER))
        .await
        .unwrap()
        .into_inner();
    for _ in 0..3 {
        let signal = stream.message().await.unwrap().expect("a signal");
        assert_eq!(signal, v1::SessionSignal::default());
    }
    let status = client
        .watch_session(Request::new(request()))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unauthenticated);
}

/// CreateHandOff is served, answering its use case's answer for the project the request named
/// (S10). No other hand-off RPC exists to serve.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_hand_offs_are_served() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let created = client
        .create_hand_off(with_bearer(
            v1::CreateHandOffRequest {
                parent: "projects/calm-otter".to_string(),
                hand_off_id: "c1".to_string(),
                project: "projects/calm-otter".to_string(),
                ..v1::CreateHandOffRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(created.name, "projects/calm-otter/handOffs/c1");
    assert_eq!(created.project, "projects/calm-otter");
}

/// Scripted use cases whose daemon stands warning of `codes`, each a
/// notice with one arg.
fn warning(codes: &[&str]) -> Arc<Scripted> {
    Arc::new(Scripted {
        warnings: codes
            .iter()
            .map(|code| v1::Notice {
                code: code.to_string(),
                args: vec![v1::NeedArg {
                    name: "why".to_string(),
                    value: format!("{code} why"),
                }],
                text: String::new(),
            })
            .collect(),
        ..Scripted::default()
    })
}

/// The warnings `metadata` carries, decoded, in order.
fn warnings_in(metadata: &tonic::metadata::MetadataMap) -> Vec<v1::Notice> {
    metadata
        .get_all_bin(daemon_proto::WARNING_METADATA)
        .iter()
        .map(|value| v1::Notice::decode(value.to_bytes().unwrap()).unwrap())
        .collect()
}

/// Every answer carries the daemon's standing warnings as response metadata, in order, each its
/// code and args: an answer, a refusal, a failure and a watch alike, so no command calls again to
/// learn them (OD-55).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn every_answer_carries_the_standing_warnings() {
    let codes = ["daemon-api-start-up-incomplete", "daemon-api-handing-over"];
    let mut client = CtxloomClient::new(serve(warning(&codes)).await);
    let said = |notices: Vec<v1::Notice>| -> Vec<(String, String)> {
        notices
            .into_iter()
            .map(|n| (n.code, n.args[0].value.clone()))
            .collect()
    };
    let expected: Vec<(String, String)> = codes
        .iter()
        .map(|code| (code.to_string(), format!("{code} why")))
        .collect();
    let answered = client
        .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
        .await
        .unwrap();
    assert_eq!(said(warnings_in(answered.metadata())), expected);
    let refused = client
        .stop_daemon(with_bearer(v1::StopDaemonRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), Code::FailedPrecondition);
    assert_eq!(said(warnings_in(refused.metadata())), expected);
    let failed = client
        .resolve_project(with_bearer(v1::ResolveProjectRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(said(warnings_in(failed.metadata())), expected);
    let watched = client
        .watch_run(with_bearer(v1::WatchRunRequest::default(), BEARER))
        .await
        .unwrap();
    assert_eq!(said(warnings_in(watched.metadata())), expected);
}

/// Every answer names the release (`ctxloom-version`) and echoes the packages agreed (`ctxloom-
/// api`): an answer, a refusal, a failure and a watch alike, so a client learns what it is talking
/// to from any call it makes.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn every_answer_carries_the_release_and_the_agreed_packages() {
    let calls = Arc::new(Scripted {
        version: Some("v1.2.3-abc".to_string()),
        ..Scripted::default()
    });
    let mut client = CtxloomClient::new(serve(calls).await);
    let named = |metadata: &tonic::metadata::MetadataMap| -> (Option<String>, Option<String>) {
        let version = metadata
            .get("ctxloom-version")
            .map(|value| value.to_str().unwrap().to_string());
        (version, echoed(metadata))
    };
    let expected = (Some("v1.2.3-abc".to_string()), Some(first_offer()));
    let answered = client
        .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
        .await
        .unwrap();
    assert_eq!(named(answered.metadata()), expected);
    let refused = client
        .stop_daemon(with_bearer(v1::StopDaemonRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(named(refused.metadata()), expected);
    let failed = client
        .resolve_project(with_bearer(v1::ResolveProjectRequest::default(), BEARER))
        .await
        .unwrap_err();
    assert_eq!(named(failed.metadata()), expected);
    let watched = client
        .watch_run(with_bearer(v1::WatchRunRequest::default(), BEARER))
        .await
        .unwrap();
    assert_eq!(named(watched.metadata()), expected);
}

/// A caller that is not the user is told neither the release nor the agreed packages, because the
/// gate answers first.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_caller_that_is_not_the_user_is_told_no_version() {
    let calls = Arc::new(Scripted {
        version: Some("v1.2.3-abc".to_string()),
        ..Scripted::default()
    });
    let mut client = CtxloomClient::new(serve(calls).await);
    let status = client
        .get_session(Request::new(v1::GetSessionRequest::default()))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unauthenticated);
    assert!(status.metadata().get("ctxloom-version").is_none());
    assert!(status.metadata().get("ctxloom-api").is_none());
}

/// A daemon with no standing warning attaches none, and a caller that is not the user is told none
/// of them, because the gate answers first.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn no_warning_or_no_user_bearer_carries_none() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let answered = client
        .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
        .await
        .unwrap();
    assert!(answered
        .metadata()
        .get_bin(daemon_proto::WARNING_METADATA)
        .is_none());
    let mut client = CtxloomClient::new(serve(warning(&["daemon-api-start-up-incomplete"])).await);
    let status = client
        .get_session(Request::new(v1::GetSessionRequest::default()))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unauthenticated);
    assert!(warnings_in(status.metadata()).is_empty());
}

/// Under test-support the daemon tells its log the path of each call made of it, as it arrives, and
/// still answers as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_told_service_tells_each_requests_path() {
    let token = run_token();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let tell = Arc::clone(&told);
    let service = crate::telling(
        crate::service(Arc::<Scripted>::default(), UserGate::new(&token)),
        Arc::new(move |path: &str| tell.lock().unwrap().push(path.to_string())),
    );
    tokio::spawn(
        Server::builder()
            .add_service(service)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    let channel = Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    let mut client = CtxloomClient::new(channel);
    let daemon = client
        .get_daemon(with_bearer(v1::GetDaemonRequest::default(), BEARER))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(daemon.pid, 7);
    client
        .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
        .await
        .unwrap();
    assert_eq!(
        *told.lock().unwrap(),
        [
            "/ctxloom.v1.Ctxloom/GetDaemon",
            "/ctxloom.v1.Ctxloom/GetSession"
        ]
    );
}

/// An error that is no refusal is answered under the status `Infrastructure` names for it with its
/// message unchanged (owner ruling 2026-11-14: one root for infrastructure errors).
#[test]
fn an_error_that_is_no_refusal_is_answered_through_the_infrastructure_root() {
    let failed = super::status_of_error(ApiError::Failed {
        detail: "the store broke".to_string(),
    });
    assert_eq!(failed.code() as i32, Infrastructure::Failed.status());
    assert_eq!(failed.message(), "the store broke");
    let unserved = super::status_of_error(ApiError::Unimplemented {
        method: "CreateRun".to_string(),
    });
    assert_eq!(
        unserved.code() as i32,
        Infrastructure::Unimplemented.status()
    );
    assert_eq!(unserved.message(), "CreateRun is not served yet");
}

/// The console's four actions (SendMessage, CloseSession, StopSession, AnswerApproval) are served,
/// each answering its use case's answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_console_actions_are_served() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let sent = client
        .send_message(with_bearer(
            v1::SendMessageRequest {
                name: "projects/p/sessions/s".to_string(),
                ..v1::SendMessageRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(sent.message_id, "sent/projects/p/sessions/s");
    let closed = client
        .close_session(with_bearer(
            v1::CloseSessionRequest {
                name: "projects/p/sessions/s".to_string(),
                ..v1::CloseSessionRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(closed.session.unwrap().name, "closed/projects/p/sessions/s");
    let stopped = client
        .stop_session(with_bearer(
            v1::StopSessionRequest {
                name: "projects/p/sessions/s".to_string(),
                ..v1::StopSessionRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(
        stopped.session.unwrap().name,
        "stopped/projects/p/sessions/s"
    );
    let answered = client
        .answer_approval(with_bearer(
            v1::AnswerApprovalRequest {
                name: "projects/p/approvals/ask-a".to_string(),
                option: "deny".to_string(),
                ..v1::AnswerApprovalRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(
        answered.approval.unwrap().name,
        "answered/projects/p/approvals/ask-a/deny"
    );
}

/// The trust and approvals RPCs (GetTrust, ListTrusts, CreateApproval, GetApproval, ListApprovals,
/// WaitApproval) are served, each answering its use case's answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_trust_and_approvals_rpcs_are_served() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let trust = client
        .get_trust(with_bearer(
            v1::GetTrustRequest {
                name: "projects/calm-otter/trust".to_string(),
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(trust.name, "projects/calm-otter/trust");
    let trusts = client
        .list_trusts(with_bearer(v1::ListTrustsRequest::default(), BEARER))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(trusts.trusts.len(), 1, "{trusts:?}");
    let created = client
        .create_approval(with_bearer(
            v1::CreateApprovalRequest {
                engine_request_id: "toolu_1".to_string(),
                ..v1::CreateApprovalRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(created.name, "created/toolu_1");
    let got = client
        .get_approval(with_bearer(
            v1::GetApprovalRequest {
                name: "ask-tidy-wren".to_string(),
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(got.name, "got/ask-tidy-wren");
    let listed = client
        .list_approvals(with_bearer(
            v1::ListApprovalsRequest {
                root: "amber-quiet-heron".to_string(),
                ..v1::ListApprovalsRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(listed.approvals[0].name, "listed/amber-quiet-heron");
    let waited = client
        .wait_approval(with_bearer(
            v1::WaitApprovalRequest {
                name: "ask-tidy-wren".to_string(),
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(waited.name, "waited/ask-tidy-wren");
}

/// A failure the daemon says in a diagnostic of its own travels as its code and args in a
/// `google.rpc.ErrorInfo`, so the client says it in that diagnostic's words; it is failed-
/// precondition, not INTERNAL and not UNAVAILABLE, which the client reads as an unreachable daemon
/// (owner ruling 2026-11-17).
#[test]
fn a_diagnosed_failure_carries_its_code_and_args() {
    let status = super::status_of_error(ApiError::Diagnosed {
        code: "library-application-bundle-unreadable".to_string(),
        args: vec![v1::NeedArg {
            name: "ask".to_string(),
            value: "demo".to_string(),
        }],
    });
    // Owner ruling 2026-11-17: a diagnosed failure is a precondition of the
    // host unmet, failed-precondition; not INTERNAL, and not UNAVAILABLE,
    // which the client reads as an unreachable daemon.
    assert_eq!(status.code() as i32, Infrastructure::Unmet.status());
    assert_eq!(status.code(), tonic::Code::FailedPrecondition);
    let details = super::RpcStatus::decode(status.details()).unwrap().details;
    assert_eq!(details.len(), 1);
    assert!(details[0].type_url.ends_with("/google.rpc.ErrorInfo"));
    let info = super::ErrorInfo::decode(details[0].value.as_slice()).unwrap();
    assert_eq!(info.reason, "library-application-bundle-unreadable");
    assert_eq!(info.domain, super::DIAGNOSED_DOMAIN);
    assert_eq!(info.metadata["ask"], "demo");
}

/// A read answered from a projection that is behind carries how current it is in `NOTICE_METADATA`,
/// naming the projections it read; a daemon whose projections are caught up attaches nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_read_of_a_projection_behind_carries_its_as_of_notice() {
    let notice = v1::Notice {
        code: "daemon-api-as-of".to_string(),
        ..v1::Notice::default()
    };
    let behind = Arc::new(Scripted {
        as_of: Some(notice.clone()),
        ..Scripted::default()
    });
    let mut client = CtxloomClient::new(serve(Arc::clone(&behind)).await);
    let answered = client
        .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
        .await
        .unwrap();
    let notices: Vec<v1::Notice> = answered
        .metadata()
        .get_all_bin(daemon_proto::NOTICE_METADATA)
        .iter()
        .map(|value| v1::Notice::decode(value.to_bytes().unwrap()).unwrap())
        .collect();
    assert_eq!(notices, [notice]);
    client
        .list_trusts(with_bearer(v1::ListTrustsRequest::default(), BEARER))
        .await
        .unwrap();
    assert_eq!(
        *behind.read_of.lock().unwrap(),
        [
            vec!["session-index", "pending-messages", "daemon-board"],
            vec!["trust-index"]
        ]
    );
    let caught_up = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(serve(caught_up).await);
    let answered = client
        .get_session(with_bearer(v1::GetSessionRequest::default(), BEARER))
        .await
        .unwrap();
    assert!(answered
        .metadata()
        .get_all_bin(daemon_proto::NOTICE_METADATA)
        .iter()
        .next()
        .is_none());
}

// ---- a container run's listener (design 8.1, 8.2) -----------------------

const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";
const ME: &str = "projects/calm-otter/sessions/amber-swift-owl";

struct NoPlans;

impl runs_application::ChildPlans for NoPlans {
    fn plan(
        &self,
        _: &runs_application::RunFacts,
        _: &sessions::LaunchChild,
    ) -> Option<runs_application::ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &runs_application::RunFacts) -> Option<runs_application::OwnerPlace> {
        None
    }
}

fn run_bearer() -> String {
    run_ports::Bearer::compose(RUN, &run_token())
        .expose()
        .to_string()
}

struct NoTokens;

impl run_ports::TokenSource for NoTokens {
    fn mint(&self) -> run_ports::Token {
        run_ports::Token::from_bytes([0; 32])
    }
}

/// The runners' gate over the run `RUN`, whose session is `ME`.
fn run_gate() -> runs_application::RunGate {
    run_gate_over(None)
}

/// [`run_gate`], the run enqueued with `footprint`.
fn run_gate_over(footprint: Option<runs::Footprint>) -> runs_application::RunGate {
    let identity = runs_application::Identity {
        run: angzarr_embedded::v1::Uuid::from_bytes([1; 16]),
        session: angzarr_embedded::v1::Uuid::from_bytes([2; 16]),
        incarnation: 1,
        harp: "amber-swift-owl".to_string(),
        depth: 0,
    };
    let facts = runs_application::RunFacts {
        identity,
        project_id: "calm-otter".to_string(),
    };
    let record = runs_application::RunRecord {
        facts,
        delegation_limit: 3,
        fact_urls: Vec::new(),
        bootstrap: run_ports::Token::from_bytes([9; 32]).digest(),
        attach: Some(run_token().digest()),
        footprint,
    };
    let records = Arc::new(runs_application::MemoryRunRecords::default());
    records.launched(RUN, record);
    runs_application::RunGate::new(records, Arc::new(NoPlans), Arc::new(NoTokens))
}

/// `calls` on the runners' listener.
async fn serve_run(calls: Arc<Scripted>) -> Channel {
    serve_run_over(calls, run_gate()).await
}

/// `calls` on the runners' listener over `gate`.
async fn serve_run_over(calls: Arc<Scripted>, gate: runs_application::RunGate) -> Channel {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = crate::run_service(calls, gate);
    tokio::spawn(
        Server::builder()
            .add_service(service)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap()
}

/// A run's own bearer is answered on an RPC its listener lists.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runs_own_bearer_is_answered_on_a_listed_rpc() {
    let mut client = CtxloomClient::new(serve_run(Arc::default()).await);
    let daemon = client
        .get_daemon(with_bearer(v1::GetDaemonRequest::default(), &run_bearer()))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(daemon.pid, 7);
}

/// The user bearer opens the user's listener, not a run's: on a run's listener it, like no bearer,
/// is the same bare UNAUTHENTICATED as any other credential.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_user_bearer_and_no_bearer_are_unauthenticated_on_a_runs_listener() {
    let mut client = CtxloomClient::new(serve_run(Arc::default()).await);
    for request in [
        with_bearer(v1::GetDaemonRequest::default(), BEARER),
        Request::new(v1::GetDaemonRequest::default()),
    ] {
        let status = client.get_daemon(request).await.unwrap_err();
        assert_eq!(status.code(), Code::Unauthenticated);
    }
}

/// An RPC off a run's table is refused as permission denied, naming it, and its use case never
/// runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runs_bearer_is_denied_an_rpc_off_the_table() {
    let calls = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(serve_run(Arc::clone(&calls)).await);
    let status = client
        .stop_daemon(with_bearer(v1::StopDaemonRequest::default(), &run_bearer()))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::PermissionDenied);
    assert_eq!(status.message(), "daemon-api-outside-run-scope");
    assert_eq!(*calls.stops.lock().unwrap(), 0, "its use case never ran");
}

/// The seal-key RPCs (export, import, replace) are denied to a run's bearer as outside its scope.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_seal_key_rpcs_are_denied_to_a_runs_bearer() {
    let mut client = CtxloomClient::new(serve_run(Arc::default()).await);
    let bearer = run_bearer();
    let statuses = [
        client
            .export_seal_key(with_bearer(v1::ExportSealKeyRequest::default(), &bearer))
            .await
            .unwrap_err(),
        client
            .import_seal_key(with_bearer(v1::ImportSealKeyRequest::default(), &bearer))
            .await
            .unwrap_err(),
        client
            .replace_seal_key(with_bearer(v1::ReplaceSealKeyRequest::default(), &bearer))
            .await
            .unwrap_err(),
    ];
    for status in statuses {
        assert_eq!(status.code(), Code::PermissionDenied);
        assert_eq!(status.message(), "daemon-api-outside-run-scope");
    }
}

/// The station RPCs (status and takeover) are denied to a run's bearer as outside its scope: a
/// takeover is the user's alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn test_the_station_rpcs_are_denied_to_a_runs_bearer() {
    let mut client = CtxloomClient::new(serve_run(Arc::default()).await);
    let bearer = run_bearer();
    let statuses = [
        client
            .get_site_status(with_bearer(v1::GetSiteStatusRequest::default(), &bearer))
            .await
            .unwrap_err(),
        client
            .take_over_station(with_bearer(v1::TakeOverStationRequest::default(), &bearer))
            .await
            .unwrap_err(),
    ];
    for status in statuses {
        assert_eq!(status.code(), Code::PermissionDenied);
        assert_eq!(status.message(), "daemon-api-outside-run-scope");
    }
}

/// Whatever requester or owner the request names, the use case receives the run's own session
/// (design 8.2).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runs_requester_and_owner_are_the_credentials_not_the_requests() {
    let calls = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(serve_run(Arc::clone(&calls)).await);
    let bearer = run_bearer();
    let forged = "projects/calm-otter/sessions/someone-else".to_string();
    client
        .send_message(with_bearer(
            v1::SendMessageRequest {
                requester: forged.clone(),
                ..v1::SendMessageRequest::default()
            },
            &bearer,
        ))
        .await
        .unwrap();
    client
        .close_session(with_bearer(
            v1::CloseSessionRequest {
                requester: String::new(),
                ..v1::CloseSessionRequest::default()
            },
            &bearer,
        ))
        .await
        .unwrap();
    client
        .create_hand_off(with_bearer(
            v1::CreateHandOffRequest {
                owner: forged,
                ..v1::CreateHandOffRequest::default()
            },
            &bearer,
        ))
        .await
        .unwrap();
    assert_eq!(*calls.requesters.lock().unwrap(), [ME, ME, ME]);
}

/// The user's own listener forces nothing: its requester reaches the use case as it was sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_users_listener_leaves_the_requester_as_sent() {
    let calls = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(serve(Arc::clone(&calls)).await);
    client
        .send_message(with_bearer(
            v1::SendMessageRequest {
                requester: "named".to_string(),
                ..v1::SendMessageRequest::default()
            },
            BEARER,
        ))
        .await
        .unwrap();
    assert_eq!(*calls.requesters.lock().unwrap(), ["named"]);
}

/// A container build streams what it said in order, and a failure ends the stream as its last
/// status, with nothing after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_container_build_streams_its_output_and_a_failure_ends_it() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let mut stream = client
        .build_container_image(with_bearer(
            v1::BuildContainerImageRequest::default(),
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    let first = stream.message().await.unwrap().expect("an event");
    assert_eq!(
        first.event,
        Some(v1::image_build_event::Event::OutputLine(
            "STEP 1".to_string()
        ))
    );
    let ended = stream.message().await.unwrap_err();
    assert_eq!(ended.code(), Code::Internal, "{ended:?}");
}

// ---------------------------------------------------------------------------
// The package's version is what client and server negotiate (owner, 2026-12-05):
// the daemon API is served as `ctxloom.v1` (`Ctxloom`) and `ctxloom.v2`
// (`CtxloomService`) side by side, over the real gRPC server, each call judged
// by the `ctxloom-api` header it offers and the daemon's accepted set.

/// This build's accepted set (`daemon_api::accepts`), the daemon API's range
/// narrowed to `floor..=current` (`2..=2`: a server of the second package
/// alone).
fn accepting_api(floor: u32, current: u32) -> Vec<v1::PackageRange> {
    daemon_api::accepts()
        .into_iter()
        .map(|mut range| {
            if range.family == daemon_proto::API_FAMILY {
                range.floor = floor;
                range.current = current;
            }
            range
        })
        .collect()
}

/// Both packages of the API on a loopback port, judging offers against
/// `accepts`; a channel to it.
async fn serve_accepting(calls: Arc<Scripted>, accepts: Vec<v1::PackageRange>) -> Channel {
    let token = run_token();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (first, second) = crate::services_accepting(
        calls,
        UserGate::new(&token),
        accepts,
        daemon_api::Holders::default(),
    );
    tokio::spawn(
        Server::builder()
            .add_service(first)
            .add_service(second)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap()
}

/// A client of the first package only, calling a server of the second package only, is refused
/// failed-precondition with the typed refusal naming the package below the floor and what the
/// server accepts, and no use case runs; the first package's path and the second's are judged
/// alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_client_of_ctxloom_v1_is_refused_by_a_server_of_ctxloom_v2_alone() {
    let calls = Arc::new(Scripted::default());
    let accepts = accepting_api(2, 2);
    let channel = serve_accepting(Arc::clone(&calls), accepts.clone()).await;
    let name = "projects/calm-otter/sessions/amber-swift-owl".to_string();
    let refusal_of = |status: &tonic::Status| {
        assert_eq!(status.code(), Code::FailedPrecondition);
        let details = super::RpcStatus::decode(status.details()).unwrap();
        v1::ClientRevisionUnliftable::decode(details.details[0].value.as_slice()).unwrap()
    };

    let mut first = CtxloomClient::new(channel.clone());
    let status = first
        .get_session(with_offer(
            v1::GetSessionRequest {
                name: name.clone(),
                ..Default::default()
            },
            BEARER,
            "ctxloom.v1",
        ))
        .await
        .unwrap_err();
    let refused = refusal_of(&status);
    assert_eq!(refused.package, "ctxloom.v1");
    assert_eq!(refused.floor, 2);
    assert_eq!(refused.accepts, accepts, "it names what it accepts");
    assert!(
        echoed(status.metadata()).is_none(),
        "a refusal agrees nothing"
    );

    // The same offer on the second package's path is refused alike.
    let mut second =
        daemon_proto::service::v2::ctxloom_service_client::CtxloomServiceClient::new(channel);
    let status = second
        .get_session(with_offer(
            daemon_proto::v2::GetSessionRequest {
                name,
                ..Default::default()
            },
            BEARER,
            "ctxloom.v1",
        ))
        .await
        .unwrap_err();
    assert_eq!(refusal_of(&status).floor, 2);
    assert_eq!(*calls.session_reads.lock().unwrap(), 0, "no use case ran");
    assert!(calls.agreed.lock().unwrap().is_empty());
}

/// A client of the first package calling a server that accepts both is served the first package:
/// its shape (the resource itself) on its path, with the echoed `ctxloom-api` naming `ctxloom.v1`
/// and the daemon saying it lifted that offer.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_client_of_ctxloom_v1_is_served_ctxloom_v1_by_a_server_of_both() {
    let calls = Arc::new(Scripted::default());
    let channel = serve_accepting(Arc::clone(&calls), accepting_api(1, 2)).await;
    let mut client = CtxloomClient::new(channel);
    let name = "projects/calm-otter/sessions/amber-swift-owl".to_string();
    let answered = client
        .get_session(with_offer(
            v1::GetSessionRequest {
                name: name.clone(),
                ..Default::default()
            },
            BEARER,
            "ctxloom.v1",
        ))
        .await
        .unwrap();
    assert_eq!(echoed(answered.metadata()).as_deref(), Some("ctxloom.v1"));
    let session: v1::Session = answered.into_inner();
    assert_eq!(session.name, name, "the first package answers the resource");
    assert_eq!(*calls.session_reads.lock().unwrap(), 1);
    // The daemon lifts what it agreed below its current, and says so.
    let agreed = calls.agreed.lock().unwrap();
    assert_eq!(agreed.len(), 1);
    assert_eq!(agreed[0].lifted, ["ctxloom.v1"]);
}

/// A client of the second package calling the same server is served the second package: its shape
/// (a response message holding the resource) on its path, enum values named with their enum's
/// prefix, the echo naming `ctxloom.v2`, and nothing lifted.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_client_of_ctxloom_v2_is_served_ctxloom_v2_by_a_server_of_both() {
    let calls = Arc::new(Scripted::default());
    let channel = serve_accepting(Arc::clone(&calls), accepting_api(1, 2)).await;
    let mut client =
        daemon_proto::service::v2::ctxloom_service_client::CtxloomServiceClient::new(channel);
    let name = "projects/calm-otter/sessions/amber-swift-owl".to_string();
    let answered = client
        .get_session(with_offer(
            daemon_proto::v2::GetSessionRequest {
                name: name.clone(),
                ..Default::default()
            },
            BEARER,
            "ctxloom.v2",
        ))
        .await
        .unwrap();
    assert_eq!(echoed(answered.metadata()).as_deref(), Some("ctxloom.v2"));
    let response: daemon_proto::v2::GetSessionResponse = answered.into_inner();
    let session = response
        .session
        .expect("the second package answers a response message");
    assert_eq!(session.name, name);
    assert_eq!(
        daemon_proto::v2::session::State::try_from(session.state)
            .unwrap()
            .as_str_name(),
        "STATE_UNSPECIFIED"
    );
    assert_eq!(
        *calls.session_reads.lock().unwrap(),
        1,
        "the same use case ran"
    );
    let agreed = calls.agreed.lock().unwrap();
    assert_eq!(agreed.len(), 1);
    assert!(
        agreed[0].lifted.is_empty(),
        "the daemon's current is not lifted"
    );
}

/// The package in a call's path is what the call speaks, so a call on one package's service whose
/// offer agreed the other alone is refused failed-precondition with the typed
/// `CallPackageUnoffered`, spelled in the path's package, and no use case runs; the lifecycle call
/// offering `ctxloom.v1` on the v1 path is served (OD-3).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_call_on_a_package_the_offer_did_not_name_is_refused_before_its_use_case() {
    let calls = Arc::new(Scripted::default());
    let accepts = accepting_api(1, 2);
    let channel = serve_accepting(Arc::clone(&calls), accepts.clone()).await;
    let name = "projects/calm-otter/sessions/amber-swift-owl".to_string();
    let type_url_of = |status: &tonic::Status| {
        assert_eq!(status.code(), Code::FailedPrecondition);
        assert!(
            echoed(status.metadata()).is_none(),
            "a refusal agrees nothing"
        );
        super::RpcStatus::decode(status.details()).unwrap().details[0].clone()
    };

    // Offers ctxloom.v1, calls the v2 path: refused, in ctxloom.v2's words.
    let mut second = daemon_proto::service::v2::ctxloom_service_client::CtxloomServiceClient::new(
        channel.clone(),
    );
    let status = second
        .get_session(with_offer(
            daemon_proto::v2::GetSessionRequest {
                name: name.clone(),
                ..Default::default()
            },
            BEARER,
            "ctxloom.v1",
        ))
        .await
        .unwrap_err();
    let any = type_url_of(&status);
    assert_eq!(any.type_url, "/ctxloom.v2.CallPackageUnoffered");
    let refused = daemon_proto::v2::CallPackageUnoffered::decode(any.value.as_slice()).unwrap();
    assert_eq!(refused.package, "ctxloom.v2");
    assert_eq!(refused.agreed, ["ctxloom.v1"]);
    assert_eq!(refused.accepts.len(), accepts.len());

    // Offers ctxloom.v2, calls the v1 path: refused, in ctxloom.v1's words.
    let mut first = CtxloomClient::new(channel.clone());
    let status = first
        .get_session(with_offer(
            v1::GetSessionRequest {
                name,
                ..Default::default()
            },
            BEARER,
            "ctxloom.v2",
        ))
        .await
        .unwrap_err();
    let any = type_url_of(&status);
    assert_eq!(any.type_url, "/ctxloom.v1.CallPackageUnoffered");
    let refused = v1::CallPackageUnoffered::decode(any.value.as_slice()).unwrap();
    assert_eq!(refused.package, "ctxloom.v1");
    assert_eq!(refused.agreed, ["ctxloom.v2"]);
    assert_eq!(*calls.session_reads.lock().unwrap(), 0, "no use case ran");
    assert!(calls.agreed.lock().unwrap().is_empty());

    // The lifecycle call (OD-3): offers ctxloom.v1 alone on the v1 path, which
    // is its own package, and is served.
    let answered = first
        .get_daemon(with_offer(
            v1::GetDaemonRequest::default(),
            BEARER,
            "ctxloom.v1",
        ))
        .await
        .unwrap();
    assert_eq!(echoed(answered.metadata()).as_deref(), Some("ctxloom.v1"));
}

/// A refusal of the judge is spelled in the package of the path it was called on: a caller of
/// `ctxloom.v2`'s service reads `ctxloom.v2.ClientRevision*`, a caller of `ctxloom.v1`'s the first
/// package's.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_refusal_of_the_judge_is_spelled_in_the_package_of_the_path() {
    let channel = serve_accepting(Arc::default(), accepting_api(1, 2)).await;
    let newer = "ctxloom.v3";
    let mut second = daemon_proto::service::v2::ctxloom_service_client::CtxloomServiceClient::new(
        channel.clone(),
    );
    let status = second
        .get_session(with_offer(
            daemon_proto::v2::GetSessionRequest::default(),
            BEARER,
            newer,
        ))
        .await
        .unwrap_err();
    let any = super::RpcStatus::decode(status.details()).unwrap().details[0].clone();
    assert_eq!(any.type_url, "/ctxloom.v2.ClientRevisionNewer");
    let refused = daemon_proto::v2::ClientRevisionNewer::decode(any.value.as_slice()).unwrap();
    assert_eq!(refused.package, "ctxloom.v3");
    assert_eq!(refused.current, 2);

    let mut first = CtxloomClient::new(channel);
    let status = first
        .get_session(with_offer(v1::GetSessionRequest::default(), BEARER, newer))
        .await
        .unwrap_err();
    let any = super::RpcStatus::decode(status.details()).unwrap().details[0].clone();
    assert_eq!(any.type_url, "/ctxloom.v1.ClientRevisionNewer");
}

/// The lists the scripted `WatchApprovals` tells: none waiting, then one.
fn asks_told() -> Vec<v1::ListApprovalsResponse> {
    vec![
        v1::ListApprovalsResponse::default(),
        v1::ListApprovalsResponse {
            approvals: vec![v1::Approval {
                name: "projects/calm-otter/approvals/ask-tidy-wren".to_string(),
                state: "waiting".to_string(),
                ..v1::Approval::default()
            }],
            ..v1::ListApprovalsResponse::default()
        },
    ]
}

/// WatchApprovals streams its tail's lists as the tail tells them, behind the user bearer; the
/// stream then stays open until the client ends it (the terminal's bell).
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_approvals_watch_streams_each_list_its_tail_tells_behind_the_bearer() {
    let mut client = CtxloomClient::new(serve(Arc::default()).await);
    let request = || v1::WatchApprovalsRequest {
        parent: "projects/calm-otter".to_string(),
        waiting: true,
        ..v1::WatchApprovalsRequest::default()
    };
    let mut stream = client
        .watch_approvals(with_bearer(request(), BEARER))
        .await
        .unwrap()
        .into_inner();
    for told in asks_told() {
        assert_eq!(stream.message().await.unwrap(), Some(told));
    }
    let status = client
        .watch_approvals(Request::new(request()))
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unauthenticated);
}

/// A service that is ready only once told to be.
#[derive(Clone)]
struct Busy(Arc<std::sync::atomic::AtomicBool>);

impl tonic::codegen::Service<tonic::codegen::http::Request<tonic::body::Body>> for Busy {
    type Response = tonic::codegen::http::Response<tonic::body::Body>;
    type Error = std::convert::Infallible;
    type Future = std::future::Ready<Result<Self::Response, Self::Error>>;

    fn poll_ready(
        &mut self,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        match self.0.load(std::sync::atomic::Ordering::SeqCst) {
            true => std::task::Poll::Ready(Ok(())),
            false => std::task::Poll::Pending,
        }
    }

    fn call(&mut self, _: tonic::codegen::http::Request<tonic::body::Body>) -> Self::Future {
        unreachable!("only readiness is asked")
    }
}

/// The runners' service takes its readiness from the service behind it, so a caller that waits for
/// readiness waits for what actually serves.
#[test]
fn the_runners_service_is_ready_when_and_only_when_the_service_behind_it_is() {
    use tonic::codegen::Service as _;
    let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut gated = crate::RunGated {
        inner: Busy(Arc::clone(&open)),
        gate: Arc::new(run_gate()),
    };
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(gated.poll_ready(&mut context).is_pending());
    open.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(gated.poll_ready(&mut context).is_ready());
}

fn tree_grant(tree: &str, access: runs::GrantAccess) -> runs::TreeGrant {
    runs::TreeGrant {
        tree: tree.to_string(),
        paths: vec!["content/".to_string()],
        access,
        ops: Vec::new(),
        etag_required: false,
        max_changes: 0,
        origin: "default".to_string(),
    }
}

/// A run reads the state of the trees its footprint names, read or write, and of no other: a tree it holds no grant on is refused as no grant with its code and class, and its use case never runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_run_reads_a_tree_state_only_of_the_trees_its_footprint_names() {
    let footprint = runs::Footprint {
        trees: vec![
            tree_grant(
                "projects/calm-otter/checkouts/own/library",
                runs::GrantAccess::Write,
            ),
            tree_grant("users/me/library", runs::GrantAccess::Read),
        ],
    };
    let calls = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(
        serve_run_over(Arc::clone(&calls), run_gate_over(Some(footprint))).await,
    );
    let bearer = run_bearer();
    for tree in [
        "projects/calm-otter/checkouts/own/library",
        "users/me/library",
    ] {
        let state = client
            .get_tree_state(with_bearer(
                v1::GetTreeStateRequest {
                    tree: tree.to_string(),
                },
                &bearer,
            ))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(state.tree, tree);
    }
    let refused = client
        .get_tree_state(with_bearer(
            v1::GetTreeStateRequest {
                tree: "projects/other/checkouts/x/library".to_string(),
            },
            &bearer,
        ))
        .await
        .unwrap_err();
    let info = angzarr_coordinator_grpc::error_info(&refused).expect("an ErrorInfo");
    assert_eq!(info.reason, "runs-application-footprint-no-grant");
    assert_eq!(info.metadata.get("class").map(String::as_str), Some("ask"));
    assert_eq!(
        calls.trees.lock().unwrap().len(),
        2,
        "the refused read never reached the use case"
    );
}

/// The user's listener reads any tree: it names a footprint of none.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_user_reads_any_tree_state() {
    let calls = Arc::new(Scripted::default());
    let mut client = CtxloomClient::new(serve(Arc::clone(&calls)).await);
    client
        .get_tree_state(with_bearer(
            v1::GetTreeStateRequest {
                tree: "anything/at/all".to_string(),
            },
            BEARER,
        ))
        .await
        .unwrap();
    assert_eq!(*calls.trees.lock().unwrap(), ["anything/at/all"]);
}

/// A run is told the files its grants' paths cover and no others: a read grant on `docs/` shows it `docs/a.md` and not the names or ids of `secrets/` or `src/`; the user is shown the tree whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_run_reads_only_the_paths_its_grants_cover() {
    let mut limited = tree_grant("users/me/library", runs::GrantAccess::Read);
    limited.paths = vec!["docs/".to_string()];
    let footprint = runs::Footprint {
        trees: vec![limited],
    };
    let calls = Arc::new(Scripted::default());
    let mut run = CtxloomClient::new(
        serve_run_over(Arc::clone(&calls), run_gate_over(Some(footprint))).await,
    );
    let seen = run
        .get_tree_state(with_bearer(
            v1::GetTreeStateRequest {
                tree: "users/me/library".to_string(),
            },
            &run_bearer(),
        ))
        .await
        .unwrap()
        .into_inner();
    let paths: Vec<&str> = seen.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, ["docs/a.md"]);
    let mut user = CtxloomClient::new(serve(Arc::clone(&calls)).await);
    let whole = user
        .get_tree_state(with_bearer(
            v1::GetTreeStateRequest {
                tree: "users/me/library".to_string(),
            },
            BEARER,
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(whole.entries.len(), 3);
}
