//! The sink against a fake `CommandHandlerCoordinatorService` on a loopback
//! TCP port (port 0, the URL read back from the bound listener). Each test forces the outcome it
//! concerns (a server that never answers, one stopped by the test while the
//! call is in flight); none waits for an interleaving.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use angzarr_embedded::v1::{CommandBook, DeliveryOutcome, ReferenceBook};
use angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::{
    CommandHandlerCoordinatorService, CommandHandlerCoordinatorServiceServer,
};
use angzarr_proto_transport_distributed::v1::{
    Accepted, AcceptedSync, CommandResult, CommandSyncResult, HandleSyncRequest, RecordSyncRequest,
};
use local_record::TlsIdentity;
use run_ports::{Bearer, Delivery, FactSink, Token};
use std::time::SystemTime;
use tonic::transport::{Identity, ServerTlsConfig};
use tonic::{Request, Response, Status};
use tonic_health::pb::health_server::HealthServer;
use tonic_health::server::{HealthReporter, HealthService};
use tonic_health::ServingStatus;

use super::*;

const SECRET_RUN: &str = "0a1b2c3d-0000-4000-8000-000000000001";

fn bearer() -> Bearer {
    Bearer::compose(SECRET_RUN, &Token::from_bytes([0xab; 32]))
}

/// 2020-01-01T00:00:00Z: a certificate minted then is long expired.
const LONG_AGO: u64 = 1_577_836_800;

/// An identity for `ips` and `dns`, minted at `now`.
fn mint(now: SystemTime, ips: &[&str], dns: &[&str]) -> TlsIdentity {
    let mut ips = ips.iter().map(|ip| ip.parse().unwrap());
    let mut names = local_tls::CertNames::dialing(ips.next().unwrap());
    for ip in ips {
        names = names.with_ip(ip);
    }
    for dns in dns {
        names = names.with_dns(*dns);
    }
    local_tls::mint(&names, now, std::time::Duration::from_secs(3600)).unwrap()
}

/// The run's certificate for the loopback, valid now: the server's and the
/// sink's, unless a test says otherwise.
fn cert() -> &'static TlsIdentity {
    static CERT: std::sync::OnceLock<TlsIdentity> = std::sync::OnceLock::new();
    CERT.get_or_init(|| mint(SystemTime::now(), &["127.0.0.1", "::1"], &[]))
}

/// A certificate of a test's own, for a sink that dials a port nobody is meant
/// to listen on: a port released (or a server stopped) can be given at once to
/// another test's server in the same process (cargo test, the mutation run),
/// and every one of those presents the shared [`cert`], so a sink pinning
/// [`cert`] would be answered there. Pinning this one, nobody can answer.
fn own_cert() -> TlsIdentity {
    mint(SystemTime::now(), &["127.0.0.1", "::1"], &[])
}

/// What the sink under test offers every listener.
const OFFER: &str = "ctxloom.v1,ctxloom.sessions.v1";

/// A sink that pins `cert` and dials `url`.
fn sink_to(url: impl Into<String>, cert: &TlsIdentity) -> GrpcSink {
    GrpcSink::new(
        url,
        bearer(),
        cert.public().clone(),
        daemon_proto::Packages::read(OFFER).unwrap(),
    )
}

/// A loopback URL nobody listens on: a port that was bound, then released.
fn closed_url() -> String {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    format!("https://127.0.0.1:{port}")
}

#[derive(Clone)]
enum Answer {
    Result(DeliveryOutcome),
    Fail(Code, &'static str),
    /// Applied only to a call that offers exactly this text in its
    /// `ctxloom-api` header, refused a failed precondition otherwise.
    Offered(&'static str),
    /// Refused as a daemon refuses an offer: a failed precondition with this
    /// typed message in the status's details.
    Revision(prost_types::Any),
    /// Tells the test the call arrived, then never answers.
    Never,
}

struct Fake {
    answer: Answer,
    /// The `authorization` metadata of each call.
    seen: Arc<Mutex<Vec<Option<String>>>>,
    arrived: mpsc::Sender<()>,
}

#[tonic::async_trait]
impl CommandHandlerCoordinatorService for Fake {
    async fn record(&self, request: Request<ReferenceBook>) -> Result<Response<Accepted>, Status> {
        let auth = request
            .metadata()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        self.seen.lock().unwrap().push(auth);
        let _ = self.arrived.send(());
        let offered = request
            .metadata()
            .get(daemon_proto::API_METADATA)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        match &self.answer {
            Answer::Offered(expected) => match offered.as_deref() == Some(*expected) {
                true => Ok(Response::new(Accepted {
                    events: None,
                    delivery: DeliveryOutcome::Applied.into(),
                })),
                false => Err(Status::failed_precondition("offered")),
            },
            Answer::Revision(refusal) => {
                let details = RpcStatus {
                    code: Code::FailedPrecondition as i32,
                    message: "refused".to_string(),
                    details: vec![refusal.clone()],
                };
                Err(Status::with_details(
                    Code::FailedPrecondition,
                    "refused",
                    details.encode_to_vec().into(),
                ))
            }
            Answer::Result(outcome) => Ok(Response::new(Accepted {
                events: None,
                delivery: (*outcome).into(),
            })),
            Answer::Fail(code, message) => Err(Status::new(*code, *message)),
            Answer::Never => std::future::pending().await,
        }
    }

    async fn handle_async(&self, _: Request<CommandBook>) -> Result<Response<()>, Status> {
        Err(Status::unimplemented("handle_async"))
    }

    async fn handle_sync(
        &self,
        _: Request<HandleSyncRequest>,
    ) -> Result<Response<CommandSyncResult>, Status> {
        Err(Status::unimplemented("handle_sync"))
    }

    async fn handle(&self, _: Request<CommandBook>) -> Result<Response<CommandResult>, Status> {
        Err(Status::unimplemented("handle"))
    }

    async fn record_sync(
        &self,
        _: Request<RecordSyncRequest>,
    ) -> Result<Response<AcceptedSync>, Status> {
        Err(Status::unimplemented("record_sync"))
    }
}

/// How a fake is served.
enum Serving<'a> {
    /// TLS, with this identity.
    Tls(&'a TlsIdentity),
    /// Plaintext: what the sink must never talk to.
    Plain,
}

/// A running fake; stopping it (or dropping it) drops its runtime, which
/// closes every connection at once, even one with a call in flight.
struct Running {
    url: String,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    seen: Arc<Mutex<Vec<Option<String>>>>,
    arrived: mpsc::Receiver<()>,
    /// How many TCP connections the listener has accepted: each channel a
    /// client opens is one.
    accepted: Arc<std::sync::atomic::AtomicUsize>,
}

impl Running {
    /// The sink of the run's certificate, to this fake.
    fn sink(&self) -> GrpcSink {
        sink_to(self.url.clone(), cert())
    }

    /// The URL with its host replaced.
    fn url_at(&self, host: &str) -> String {
        self.url.replace("127.0.0.1", host)
    }

    fn stop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the fake server stops");
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve(answer: Answer) -> Running {
    serve_as(answer, Serving::Tls(cert()))
}

fn serve_as(answer: Answer, serving: Serving<'_>) -> Running {
    serve_with(Some(answer), serving, None)
}

/// A fake serving the health check alone, answering `status` (TLS, the
/// run's certificate).
fn serve_health(status: ServingStatus) -> (Running, Arc<Mutex<Vec<Option<String>>>>) {
    serve_health_and(status, None)
}

/// [`serve_health`], also answering `readiness` for the service [`READINESS`]
/// (none: the service is not registered, so a check of it is refused).
fn serve_health_and(
    status: ServingStatus,
    readiness: Option<ServingStatus>,
) -> (Running, Arc<Mutex<Vec<Option<String>>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let health = FakeHealth {
        status,
        readiness,
        seen: Arc::clone(&seen),
    };
    (serve_with(None, Serving::Tls(cert()), Some(health)), seen)
}

/// tonic-health's own `grpc.health.v1.Health` server, its overall status
/// `status`, keeping each call's `authorization` metadata.
struct FakeHealth {
    status: ServingStatus,
    readiness: Option<ServingStatus>,
    seen: Arc<Mutex<Vec<Option<String>>>>,
}

impl FakeHealth {
    /// The server, its overall status set: made on the serving runtime.
    async fn server(
        self,
    ) -> tonic::service::interceptor::InterceptedService<
        HealthServer<HealthService>,
        impl tonic::service::Interceptor + Clone,
    > {
        let reporter = HealthReporter::new();
        reporter.set_service_status("", self.status).await;
        if let Some(readiness) = self.readiness {
            reporter.set_service_status(READINESS, readiness).await;
        }
        let seen = self.seen;
        HealthServer::with_interceptor(
            HealthService::from_health_reporter(reporter),
            move |request: Request<()>| {
                let auth = request
                    .metadata()
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                seen.lock().unwrap().push(auth);
                Ok(request)
            },
        )
    }
}

fn serve_with(answer: Option<Answer>, serving: Serving<'_>, health: Option<FakeHealth>) -> Running {
    serve_on(0, answer, serving, health)
}

/// [`serve_with`], on `port` (0: any free one).
fn serve_on(
    port: u16,
    answer: Option<Answer>,
    serving: Serving<'_>,
    health: Option<FakeHealth>,
) -> Running {
    let tls = match serving {
        Serving::Tls(cert) => Some(Identity::from_pem(cert.cert_pem(), cert.key_pem())),
        Serving::Plain => None,
    };
    let scheme = if tls.is_some() { "https" } else { "http" };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (arrived_tx, arrived) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    let (ready_tx, ready) = mpsc::channel();
    let (url_tx, url_rx) = mpsc::channel();
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&accepted);
    let fake = answer.map(|answer| Fake {
        answer,
        seen: Arc::clone(&seen),
        arrived: arrived_tx,
    });
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = {
            let _guard = runtime.enter();
            let std_listener =
                std::net::TcpListener::bind(("127.0.0.1", port)).expect("binds a port");
            std_listener.set_nonblocking(true).unwrap();
            let port = std_listener.local_addr().unwrap().port();
            url_tx.send(format!("{scheme}://127.0.0.1:{port}")).unwrap();
            tokio::net::TcpListener::from_std(std_listener).unwrap()
        };
        ready_tx.send(()).unwrap();
        let incoming = tokio_stream::StreamExt::map(
            tokio_stream::wrappers::TcpListenerStream::new(listener),
            move |accepted| {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                accepted
            },
        );
        runtime.block_on(async {
            let health = match health {
                Some(health) => Some(health.server().await),
                None => None,
            };
            let mut builder = tonic::transport::Server::builder();
            if let Some(identity) = tls {
                builder = builder
                    .tls_config(ServerTlsConfig::new().identity(identity))
                    .unwrap();
            }
            let server = builder
                .add_optional_service(fake.map(CommandHandlerCoordinatorServiceServer::new))
                .add_optional_service(health)
                .serve_with_incoming(incoming);
            let stopped = async move {
                let _ = tokio::task::spawn_blocking(move || stopped.recv()).await;
            };
            tokio::select! {
                _ = server => {}
                _ = stopped => {}
            }
        });
        runtime.shutdown_background();
    });
    ready.recv().expect("the fake server is listening");
    Running {
        url: url_rx.recv().unwrap(),
        stop: Some(stop),
        thread: Some(thread),
        seen,
        arrived,
        accepted,
    }
}

const BUDGET: Duration = Duration::from_secs(5);

const SERVING: ServingStatus = ServingStatus::Serving;
const NOT_SERVING: ServingStatus = ServingStatus::NotServing;

/// The health service name a test's fake registers for readiness: the
/// caller names it, as the daemon's generated service does.
const READINESS: &str = "test.v1.Ready";

fn health_of(url: &str) -> Health {
    health(url, cert().public(), BUDGET, READINESS)
}

/// The health check is tonic-health's own messages and client, never a hand-written copy of them
/// (owner, after step 3/4).
#[test]
fn the_health_check_is_tonic_healths_not_a_hand_written_one() {
    let lib = include_str!("lib.rs");
    assert!(
        !lib.contains("mod health;"),
        "no hand-written health module"
    );
    assert!(lib.contains("tonic_health"), "the client is tonic-health's");
}

/// Health is the standard health check over the pinned certificate and presents no bearer: liveness
/// is the empty service, readiness the one the caller names; both serving is ready (T16, M11).
#[test]
fn a_listener_serving_both_liveness_and_readiness_is_ready_and_hears_no_bearer() {
    let (server, seen) = serve_health_and(SERVING, Some(SERVING));
    assert_eq!(health_of(&server.url), Health::Ready);
    assert!(
        seen.lock().unwrap().iter().all(Option::is_none),
        "no bearer is presented"
    );
}

/// A listener whose liveness serves but whose named readiness does not is warming.
#[test]
fn a_listener_alive_whose_readiness_is_not_serving_is_warming() {
    let (server, _) = serve_health_and(SERVING, Some(NOT_SERVING));
    assert_eq!(health_of(&server.url), Health::Warming);
}

/// A daemon that registers no readiness service refuses the check of it as an unknown service; with
/// liveness serving, that is ready, as such a daemon is ready once it is bound.
#[test]
fn a_listener_alive_that_registers_no_readiness_is_ready() {
    let (server, _) = serve_health(SERVING);
    assert_eq!(health_of(&server.url), Health::Ready);
}

/// Liveness NOT_SERVING (a stalled loop, a shutdown begun) is a daemon that answers and is not
/// serving, told from one that does not answer at all, whatever its readiness.
#[test]
fn a_listener_answering_liveness_not_serving_is_stalled_whatever_its_readiness() {
    let (server, _) = serve_health_and(NOT_SERVING, Some(SERVING));
    assert_eq!(health_of(&server.url), Health::Stalled);
    let (server, _) = serve_health(NOT_SERVING);
    assert_eq!(health_of(&server.url), Health::Stalled);
}

/// A listener presenting a certificate other than the pinned one is down and receives no call.
#[test]
fn a_listener_whose_certificate_is_not_the_pinned_one_is_down_and_hears_nothing() {
    let (server, seen) = serve_health_and(SERVING, Some(SERVING));
    assert_eq!(
        health(&server.url, own_cert().public(), BUDGET, READINESS),
        Health::Down
    );
    assert!(seen.lock().unwrap().is_empty(), "no call reached it");
}

/// The daemon a discovery names is checked at its advertised endpoint over its advertised
/// certificate: a daemon that is alive and registers no readiness service of its own is ready, and one
/// presenting another certificate is down.
#[test]
fn a_daemons_health_is_read_at_its_discovered_endpoint_over_its_certificate() {
    let (server, _) = serve_health(SERVING);
    let found = |cert: &run_ports::PublicCert| run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 1,
        endpoint: server.url.clone(),
        cert: cert.clone(),
        bearer: run_ports::Token::from_text(&"4f".repeat(32)).unwrap(),
        home: "/home/u".to_string(),
    };
    assert_eq!(
        daemon_health(&found(cert().public()), BUDGET),
        Health::Ready
    );
    assert_eq!(
        daemon_health(&found(own_cert().public()), BUDGET),
        Health::Down
    );
}

/// A health check of a port nobody listens on is down.
#[test]
fn a_port_nobody_listens_on_is_down() {
    assert_eq!(
        health(&closed_url(), own_cert().public(), BUDGET, READINESS),
        Health::Down
    );
}

/// A listener that serves no health service is down.
#[test]
fn a_listener_with_no_health_service_is_down() {
    let server = serve(Answer::Result(DeliveryOutcome::Applied));
    assert_eq!(health_of(&server.url), Health::Down);
}

/// A plaintext endpoint is never health-checked: it is down and the listener hears nothing.
#[test]
fn a_plaintext_endpoint_is_never_checked() {
    let (server, seen) = serve_health(SERVING);
    let plain = server.url.replace("https://", "http://");
    assert_eq!(health_of(&plain), Health::Down);
    assert!(seen.lock().unwrap().is_empty());
}

/// A listener that accepts and never completes a handshake is down once the deadline passes, within
/// a bound.
#[test]
fn a_listener_that_never_answers_is_down_once_the_deadline_passes() {
    // A TLS port that accepts and never completes a handshake.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://127.0.0.1:{}", silent.local_addr().unwrap().port());
    let started = Instant::now();
    assert_eq!(
        health(
            &url,
            own_cert().public(),
            Duration::from_millis(300),
            READINESS
        ),
        Health::Down
    );
    assert!(started.elapsed() < Duration::from_secs(3), "bounded");
}

/// An applied fact is `Applied` and the call carries the sink's bearer.
#[test]
fn an_applied_fact_is_applied_and_carries_the_bearer() {
    let server = serve(Answer::Result(DeliveryOutcome::Applied));
    let sink = server.sink();
    let started = Instant::now();
    assert_eq!(
        sink.deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Applied
    );
    // Informational: the wall time of one delivery, connect included.
    eprintln!("delivery wall time: {:?}", started.elapsed());
    assert_eq!(
        *server.seen.lock().unwrap(),
        vec![Some(format!("Bearer {}", bearer().expose()))]
    );
}

/// A hook's whole traffic to one listener (a health probe, then three fact deliveries) opens
/// exactly one channel: the listener accepts one connection, not one per call.
#[test]
fn a_probe_and_three_deliveries_open_exactly_one_channel() {
    let fake_health = FakeHealth {
        status: SERVING,
        readiness: Some(SERVING),
        seen: Arc::new(Mutex::new(Vec::new())),
    };
    let server = serve_with(
        Some(Answer::Result(DeliveryOutcome::Applied)),
        Serving::Tls(cert()),
        Some(fake_health),
    );
    let sink = server.sink();
    assert_eq!(
        health(&server.url, cert().public(), BUDGET, READINESS),
        Health::Ready
    );
    for _ in 0..3 {
        assert_eq!(
            sink.deliver(ReferenceBook::default(), None, BUDGET),
            Delivery::Applied
        );
    }
    assert_eq!(
        server.accepted.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "one channel for the probe and every delivery"
    );
}

/// A connection that drops mid-hook costs at most one re-dial, made by the shared channel on the
/// next call: the daemon restarted on the same port is reached over a second connection, and the
/// hook's later deliveries share that one.
#[test]
fn a_dropped_connection_is_redialed_once_and_then_shared() {
    let mut first = serve(Answer::Result(DeliveryOutcome::Applied));
    let sink = first.sink();
    assert_eq!(
        sink.deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Applied
    );
    let port: u16 = first.url.rsplit(':').next().unwrap().parse().unwrap();
    first.stop();
    let second = serve_on(
        port,
        Some(Answer::Result(DeliveryOutcome::Applied)),
        Serving::Tls(cert()),
        None,
    );
    // The call that finds the connection gone may be answered unavailable
    // (the fact is held and delivered later); every one after it is applied.
    let _ = sink.deliver(ReferenceBook::default(), None, BUDGET);
    for _ in 0..3 {
        assert_eq!(
            sink.deliver(ReferenceBook::default(), None, BUDGET),
            Delivery::Applied
        );
    }
    assert_eq!(
        second.accepted.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "one re-dial, shared by every later delivery"
    );
}

/// A DUPLICATE outcome is an answer, `Duplicate`, not an error.
#[test]
fn a_duplicate_is_an_answer_not_an_error() {
    let server = serve(Answer::Result(DeliveryOutcome::Duplicate));
    let sink = server.sink();
    assert_eq!(
        sink.deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Duplicate
    );
}

/// A result carrying no delivery outcome is refused.
#[test]
fn a_result_with_no_outcome_is_refused() {
    let server = serve(Answer::Result(DeliveryOutcome::Unspecified));
    let sink = server.sink();
    assert!(matches!(
        sink.deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Refused { .. }
    ));
}

/// An UNAUTHENTICATED call is `Refused` and its detail says why, naming the listener's key and the
/// status.
#[test]
fn an_unauthenticated_call_is_refused_and_says_why() {
    let server = serve(Answer::Fail(
        Code::Unauthenticated,
        "angzarr-coordinator-unauthenticated",
    ));
    let sink = server.sink();
    match sink.deliver(ReferenceBook::default(), None, BUDGET) {
        Delivery::Refused { detail } => {
            assert!(
                detail.contains("angzarr-coordinator-unauthenticated"),
                "{detail}"
            );
            assert!(detail.contains("Unauthenticated"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
}

/// Every delivery offers the sink's packages in `ctxloom-api`, so the daemon judges the
/// coordinator's calls as it does its own service's.
#[test]
fn a_delivery_offers_the_sinks_packages() {
    let server = serve(Answer::Offered(OFFER));
    assert_eq!(
        server
            .sink()
            .deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Applied
    );
}

/// A fact held under an offer is delivered under it, not the sink's own, so a flush by another
/// process presents what the writer did; with none given the sink's own is presented.
#[test]
fn a_delivery_presents_the_offer_it_is_given_instead_of_the_sinks_own() {
    let server = serve(Answer::Offered("ctxloom.v1"));
    let written = daemon_proto::Packages::of(["ctxloom.v1"]);
    assert_eq!(
        server
            .sink()
            .deliver(ReferenceBook::default(), Some(&written), BUDGET),
        Delivery::Applied
    );
    assert!(
        matches!(
            server
                .sink()
                .deliver(ReferenceBook::default(), None, BUDGET),
            Delivery::Refused { .. }
        ),
        "with none given the sink's own is presented"
    );
}

fn revision<M: prost::Message + Name>(refusal: &M) -> Answer {
    Answer::Revision(prost_types::Any::from_msg(refusal).unwrap())
}

fn range() -> v1::PackageRange {
    v1::PackageRange {
        family: "ctxloom".to_string(),
        floor: 1,
        current: 1,
    }
}

/// A daemon older than the client cannot take its fact yet: the delivery is `Unavailable`, naming
/// what the daemon accepts, so the fact is held for a daemon of the client's revision.
#[test]
fn a_daemon_older_than_the_client_leaves_the_fact_held() {
    let server = serve(revision(&v1::ClientRevisionNewer {
        package: "ctxloom.sessions.v2".to_string(),
        current: 1,
        accepts: vec![range()],
    }));
    match server
        .sink()
        .deliver(ReferenceBook::default(), None, BUDGET)
    {
        Delivery::Unavailable { detail } => {
            assert!(detail.contains("ctxloom=1-1"), "{detail}");
            assert!(detail.contains("ctxloom.sessions.v2"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
}

/// A client too old for the daemon, or one offering nothing, can never have its fact taken: it is
/// `Unaccepted`, carrying the daemon's typed refusal whole so its code and args reach the edge that
/// says it.
#[test]
fn a_fact_the_daemon_cannot_ever_take_is_set_aside_with_the_refusals_code_and_args() {
    let unliftable = v1::ClientRevisionUnliftable {
        package: "ctxloom.sessions.v1".to_string(),
        floor: 2,
        accepts: vec![range()],
    };
    let server = serve(revision(&unliftable));
    match server
        .sink()
        .deliver(ReferenceBook::default(), None, BUDGET)
    {
        Delivery::Unaccepted { refusal } => {
            assert!(refusal
                .type_url
                .ends_with(&v1::ClientRevisionUnliftable::full_name()));
            let kept = v1::ClientRevisionUnliftable::decode(refusal.value.as_slice()).unwrap();
            assert_eq!(kept, unliftable);
        }
        other => panic!("{other:?}"),
    }
    let unoffered = v1::ClientRevisionUnoffered {
        offered: String::new(),
        accepts: vec![range()],
    };
    let server = serve(revision(&unoffered));
    let Delivery::Unaccepted { refusal } =
        server
            .sink()
            .deliver(ReferenceBook::default(), None, BUDGET)
    else {
        panic!("an offer of nothing is set aside as typed")
    };
    assert_eq!(
        v1::ClientRevisionUnoffered::decode(refusal.value.as_slice()).unwrap(),
        unoffered
    );
}

/// Each gRPC status maps to its delivery by the table: permanent statuses are refused, transient
/// ones unavailable, and deadline-exceeded timed out.
#[test]
fn each_status_maps_as_the_table_says() {
    let cases = [
        (Code::PermissionDenied, "refused"),
        (Code::NotFound, "refused"),
        (Code::InvalidArgument, "refused"),
        (Code::FailedPrecondition, "refused"),
        (Code::AlreadyExists, "refused"),
        (Code::Unimplemented, "refused"),
        (Code::Unavailable, "unavailable"),
        (Code::Aborted, "unavailable"),
        (Code::ResourceExhausted, "unavailable"),
        (Code::Cancelled, "unavailable"),
        (Code::Unknown, "refused"),
        (Code::Internal, "refused"),
        (Code::DataLoss, "refused"),
        (Code::DeadlineExceeded, "timed out"),
    ];
    for (code, expected) in cases {
        let kind = match delivery_of_code(code, "m", "") {
            Delivery::Refused { .. } => "refused",
            Delivery::Unavailable { .. } => "unavailable",
            Delivery::TimedOut => "timed out",
            other => panic!("{code:?}: {other:?}"),
        };
        assert_eq!(kind, expected, "{code:?}");
    }
}

/// The reason of a status's google.rpc.ErrorInfo detail is read, and a status with none has an
/// empty reason.
#[test]
fn the_reason_of_an_error_info_detail_is_read() {
    let info = ErrorInfo {
        reason: "A_REASON".to_string(),
    };
    let rpc = RpcStatus {
        code: Code::Internal as i32,
        message: "other".to_string(),
        details: vec![prost_types::Any {
            type_url: "type.googleapis.com/google.rpc.ErrorInfo".to_string(),
            value: info.encode_to_vec(),
        }],
    };
    let status = Status::with_details(Code::Internal, "other", rpc.encode_to_vec().into());
    assert_eq!(reason_of(&status), "A_REASON");
    assert_eq!(reason_of(&Status::internal("plain")), "");
}

/// A DEADLINE_EXCEEDED status answered by the server is `TimedOut`.
#[test]
fn a_server_deadline_status_is_timed_out() {
    let server = serve(Answer::Fail(Code::DeadlineExceeded, "slow"));
    let sink = server.sink();
    assert_eq!(
        sink.deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::TimedOut
    );
}

/// A server that never answers times out within the budget: the call arrived, the deadline and not
/// a refusal ended it, and it ended neither early nor far late.
#[test]
fn a_server_that_never_answers_times_out_within_the_budget() {
    let server = serve(Answer::Never);
    let sink = server.sink();
    let budget = Duration::from_millis(300);
    let started = Instant::now();
    assert_eq!(
        sink.deliver(ReferenceBook::default(), None, budget),
        Delivery::TimedOut
    );
    let elapsed = started.elapsed();
    // The call did arrive: the deadline, not a refusal, ended it.
    assert!(server.arrived.try_recv().is_ok());
    assert!(elapsed >= budget, "{elapsed:?}");
    assert!(elapsed < budget + Duration::from_secs(2), "{elapsed:?}");
}

/// A delivery to a port nobody listens on is `Unavailable` as soon as the system says so, not at
/// the budget.
#[test]
fn a_port_nobody_listens_on_is_unavailable_at_once() {
    let url = closed_url();
    let sink = sink_to(url.clone(), &own_cert());
    let started = Instant::now();
    match sink.deliver(ReferenceBook::default(), None, BUDGET) {
        Delivery::Unavailable { detail } => assert!(detail.contains("cannot reach"), "{detail}"),
        other => panic!("{other:?}"),
    }
    let elapsed = started.elapsed();
    // As soon as the system says nobody listens, not at the budget: at once
    // on unix; Windows retries a refused loopback connect for about two
    // seconds before it says so.
    let address = url.strip_prefix("https://").expect("an https url");
    let asked = Instant::now();
    std::net::TcpStream::connect(address).expect_err("nobody listens");
    let refused_after = asked.elapsed();
    assert!(
        elapsed < refused_after + Duration::from_secs(2),
        "{elapsed:?}, the system refused after {refused_after:?}"
    );
}

/// A delivery to a server that has stopped is `Unavailable`.
#[test]
fn a_stopped_server_is_unavailable() {
    let own = own_cert();
    let mut server = serve_as(Answer::Never, Serving::Tls(&own));
    let url = server.url.clone();
    server.stop();
    let sink = sink_to(url, &own);
    assert!(matches!(
        sink.deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Unavailable { .. }
    ));
}

/// A socket path, an empty string, an http URL and a non-https scheme are not listener URLs: each
/// is `Unavailable` and the detail names the endpoint.
#[test]
fn what_is_not_a_listener_url_is_unavailable_and_says_so() {
    for endpoint in ["/run/user/1000/ctxloom/a.sock", "", "http://h", "ftp://h:9"] {
        let sink = sink_to(endpoint, cert());
        match sink.deliver(ReferenceBook::default(), None, BUDGET) {
            Delivery::Unavailable { detail } => {
                assert!(detail.contains("endpoint"), "{endpoint}: {detail}")
            }
            other => panic!("{other:?}"),
        }
    }
}

/// No downgrade: an http endpoint is never dialed and nothing is sent, even to a listener that
/// would answer it; it is unavailable, not a refusal, so the hook says it did not record.
#[test]
fn a_plaintext_endpoint_is_never_dialed_and_nothing_is_sent() {
    let server = serve_as(Answer::Result(DeliveryOutcome::Applied), Serving::Plain);
    assert!(server.url.starts_with("http://"));
    match server
        .sink()
        .deliver(ReferenceBook::default(), None, BUDGET)
    {
        Delivery::Unavailable { detail } => assert!(detail.contains("plaintext"), "{detail}"),
        other => panic!("{other:?}"),
    }
    assert!(server.seen.lock().unwrap().is_empty());
}

/// The sink never falls back: an https endpoint whose listener speaks no TLS is unavailable and the
/// bearer is never sent to it.
#[test]
fn a_listener_that_speaks_no_tls_is_unavailable_and_sees_nothing() {
    let server = serve_as(Answer::Result(DeliveryOutcome::Applied), Serving::Plain);
    let url = server.url.replacen("http://", "https://", 1);
    assert!(matches!(
        sink_to(url, cert()).deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Unavailable { .. }
    ));
    assert!(server.seen.lock().unwrap().is_empty());
}

/// The pinned certificate is the sole root: another one for the same address is refused and nothing
/// is sent, while the pinned one on the same server is applied.
#[test]
fn a_listener_with_another_certificate_is_refused_and_sees_nothing() {
    let served = mint(SystemTime::now(), &["127.0.0.1"], &[]);
    let server = serve_as(
        Answer::Result(DeliveryOutcome::Applied),
        Serving::Tls(&served),
    );
    assert_eq!(
        sink_to(server.url.clone(), &served).deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Applied,
        "the control"
    );
    let seen = server.seen.lock().unwrap().len();
    let other = mint(SystemTime::now(), &["127.0.0.1"], &[]);
    assert!(matches!(
        sink_to(server.url.clone(), &other).deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Unavailable { .. }
    ));
    assert_eq!(server.seen.lock().unwrap().len(), seen, "nothing was sent");
}

/// An expired certificate is refused even when it is the pinned root, and nothing is sent.
#[test]
fn an_expired_certificate_is_refused_and_sees_nothing() {
    let expired = mint(
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(LONG_AGO),
        &["127.0.0.1"],
        &[],
    );
    let server = serve_as(
        Answer::Result(DeliveryOutcome::Applied),
        Serving::Tls(&expired),
    );
    assert!(matches!(
        sink_to(server.url.clone(), &expired).deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Unavailable { .. }
    ));
    assert!(server.seen.lock().unwrap().is_empty());
    let fresh = serve(Answer::Result(DeliveryOutcome::Applied));
    assert_eq!(
        fresh.sink().deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Applied,
        "the control"
    );
}

/// An IP literal in the URL is checked against the certificate's IP names: a certificate for
/// another address does not serve it.
#[test]
fn an_ip_the_certificate_does_not_name_is_refused() {
    let wrong = mint(SystemTime::now(), &["127.0.0.2"], &[]);
    let server = serve_as(
        Answer::Result(DeliveryOutcome::Applied),
        Serving::Tls(&wrong),
    );
    assert!(matches!(
        sink_to(server.url.clone(), &wrong).deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Unavailable { .. }
    ));
    assert!(server.seen.lock().unwrap().is_empty());
}

/// A host name in the URL, such as a runtime's host alias, is checked against the certificate's DNS
/// names.
#[test]
fn a_dns_name_is_checked_against_the_certificate() {
    let named = mint(SystemTime::now(), &["127.0.0.1"], &["localhost"]);
    let server = serve_as(
        Answer::Result(DeliveryOutcome::Applied),
        Serving::Tls(&named),
    );
    assert_eq!(
        sink_to(server.url_at("localhost"), &named).deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Applied
    );
    let unnamed = mint(SystemTime::now(), &["127.0.0.1"], &["other.example"]);
    let server = serve_as(
        Answer::Result(DeliveryOutcome::Applied),
        Serving::Tls(&unnamed),
    );
    assert!(matches!(
        sink_to(server.url_at("localhost"), &unnamed).deliver(
            ReferenceBook::default(),
            None,
            BUDGET
        ),
        Delivery::Unavailable { .. }
    ));
    assert!(server.seen.lock().unwrap().is_empty());
}

/// The bearer is still required over TLS: the listener's refusal comes back as `Refused`, and the
/// sink sent the bearer it holds.
#[test]
fn a_wrong_bearer_over_tls_is_the_listeners_refusal() {
    let server = serve(Answer::Fail(
        Code::Unauthenticated,
        "angzarr-coordinator-unauthenticated",
    ));
    assert!(matches!(
        server
            .sink()
            .deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::Refused { .. }
    ));
    assert_eq!(
        *server.seen.lock().unwrap(),
        vec![Some(format!("Bearer {}", bearer().expose()))]
    );
}

/// A server that closes the connection mid-call is `Unavailable` at once, not `TimedOut` at the
/// budget.
#[test]
fn a_server_that_closes_mid_call_is_unavailable_not_timed_out() {
    let mut server = serve(Answer::Never);
    let sink = server.sink();
    let budget = Duration::from_secs(20);
    let started = Instant::now();
    let delivered = std::thread::scope(|scope| {
        let call = scope.spawn(|| sink.deliver(ReferenceBook::default(), None, budget));
        // Forced: the call is in the handler before the server is closed.
        server
            .arrived
            .recv_timeout(Duration::from_secs(10))
            .expect("the call arrives");
        server.stop();
        call.join().unwrap()
    });
    assert!(
        matches!(delivered, Delivery::Unavailable { .. }),
        "{delivered:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// The bearer never appears in the sink's Debug or in any delivery detail: a server that echoes it
/// in its refusal has it scrubbed.
#[test]
fn the_bearer_never_appears_in_a_debug_or_a_detail() {
    let secret = bearer().expose().to_string();
    let sink = sink_to(closed_url(), &own_cert());
    assert!(!format!("{sink:?}").contains(&secret));
    // Down: a transport failure.
    let down = sink.deliver(ReferenceBook::default(), None, BUDGET);
    assert!(!format!("{down:?}").contains(&secret));
    // A server that echoes the bearer in its refusal: scrubbed.
    let echoed: &'static str = Box::leak(format!("bad bearer {secret}").into_boxed_str());
    let server = serve(Answer::Fail(Code::Unauthenticated, echoed));
    let sink = server.sink();
    let refused = sink.deliver(ReferenceBook::default(), None, BUDGET);
    let Delivery::Refused { detail } = &refused else {
        panic!("{refused:?}");
    };
    assert!(detail.contains("<redacted>"), "{detail}");
    assert!(!format!("{refused:?}").contains(&secret));
    // Scrubbing is by the whole text, and an empty one scrubs nothing.
    assert_eq!(sink.scrub("a b".to_string()), "a b");
}

/// A delivery can be made from inside a running async runtime without panicking.
#[test]
fn delivery_may_be_called_from_inside_a_runtime() {
    let server = serve(Answer::Result(DeliveryOutcome::Applied));
    let sink = server.sink();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let delivery = runtime.block_on(async { sink.deliver(ReferenceBook::default(), None, BUDGET) });
    assert_eq!(delivery, Delivery::Applied);
}

/// A sink's Debug shows its endpoint and pinned certificate with the bearer redacted.
#[test]
fn a_sink_debugs_as_its_endpoint_with_the_bearer_redacted() {
    let sink = sink_to("https://127.0.0.1:9", cert());
    let shown = format!("{sink:?}");
    assert_eq!(
        shown,
        format!(
            r#"GrpcSink {{ endpoint: "https://127.0.0.1:9", bearer: Bearer(redacted), cert: {:?} }}"#,
            cert().public()
        )
    );
    assert!(!shown.contains(bearer().expose()));
}

/// The daemon's typed answer to a fact addressed to a session it has no record of is its own
/// delivery, `NoSuchSession`, by the answer's key as message or reason; another not-found stays a
/// refusal (s4-Q14, H3 follow-up).
#[test]
fn a_fact_of_no_such_session_is_its_own_answer() {
    use run_ports::NO_SUCH_SESSION;
    assert_eq!(
        delivery_of_code(Code::NotFound, NO_SUCH_SESSION, ""),
        Delivery::NoSuchSession
    );
    assert_eq!(
        delivery_of_code(Code::NotFound, "x", NO_SUCH_SESSION),
        Delivery::NoSuchSession
    );
    assert!(matches!(
        delivery_of_code(Code::NotFound, "x", "y"),
        Delivery::Refused { .. }
    ));
}

// One root for infrastructure errors (owner, 2026-11-14): a status a
// listener answers through `run_ports::Infrastructure` (its code, and its
// key as the message) is read back as the delivery each error means.
fn answered(error: run_ports::Infrastructure) -> Status {
    Status::new(
        Code::from_i32(error.status()),
        error.key().unwrap_or("said"),
    )
}

/// Each error a listener answers through `run_ports::Infrastructure` is read back as the delivery
/// that error means (owner ruling 2026-11-14: one root for infrastructure errors).
#[test]
fn each_infrastructure_error_reads_back_as_its_delivery() {
    use run_ports::Infrastructure;
    for error in Infrastructure::ALL {
        let status = answered(error);
        let delivery = delivery_of_code(status.code(), status.message(), "");
        let kind = match &delivery {
            Delivery::NoSuchSession => "no such session",
            Delivery::TimedOut => "timed out",
            Delivery::Unavailable { .. } => "unavailable",
            Delivery::Refused { .. } => "refused",
            other => panic!("{error:?}: {other:?}"),
        };
        let expected = match error {
            Infrastructure::SessionUnknown => "no such session",
            Infrastructure::TimedOut => "timed out",
            Infrastructure::Conflict | Infrastructure::Unavailable | Infrastructure::Exhausted => {
                "unavailable"
            }
            Infrastructure::Failed
            | Infrastructure::Unknown
            | Infrastructure::DataLoss
            | Infrastructure::Malformed
            | Infrastructure::Unimplemented
            | Infrastructure::Unauthenticated
            | Infrastructure::Denied
            | Infrastructure::Unmet => "refused",
        };
        assert_eq!(kind, expected, "{error:?}");
    }
}

/// The keyed infrastructure error, session-unknown, reads back as `NoSuchSession` over a real
/// listener, not just from a status.
#[test]
fn the_keyed_infrastructure_errors_read_back_over_the_wire() {
    use run_ports::Infrastructure;
    let error = Infrastructure::SessionUnknown;
    let status = answered(error);
    let message: &'static str = error.key().expect("a keyed error");
    let server = serve(Answer::Fail(status.code(), message));
    assert_eq!(
        server
            .sink()
            .deliver(ReferenceBook::default(), None, BUDGET),
        Delivery::NoSuchSession,
        "{error:?}"
    );
}
