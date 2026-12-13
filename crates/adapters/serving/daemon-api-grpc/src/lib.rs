//! The daemon's `Ctxloom` service (`proto/ctxloom/v1/daemon.proto`)
//! over gRPC, served beside angzarr's coordinator on the daemon's one
//! listener (slice 2 step 5): translation only.
//!
//! - GATE FIRST, EVERYTHING (owner, after step 5): every request to the
//!   service, served RPC or not, is admitted by the user bearer first,
//!   through the same [`UserGate`] as the coordinator ([`Gated`], around
//!   the whole generated server); anything else is the one bare
//!   UNAUTHENTICATED the gate answers, which says nothing of why (S11), nor
//!   whether the RPC is served: a caller that is not the user learns
//!   nothing of the API, not even its shape.
//! - NEGOTIATE SECOND, EVERYTHING (owner, 2026-12-05): behind the gate,
//!   [`Negotiated`] judges the `ctxloom-api` request header of every RPC,
//!   callerless ones and the coordinator's included, as HTTP proactive
//!   content negotiation does (RFC 9110 section 12): an offer the daemon
//!   accepts is echoed in the answer's `ctxloom-api` header, one it does not
//!   is a failed precondition naming the ranges it accepts, and a call that
//!   offers nothing is refused as such. `grpc.health.v1` is never judged.
//! - Its use case runs on the runtime's BLOCKING pool (`spawn_blocking`,
//!   M10), never on the two async workers that serve the listener: a slow
//!   use case holds a blocking thread, never the sockets.
//! - A refusal is answered under the gRPC code its `(refusal_status)`
//!   declares, the typed refusal message packed in `google.rpc.Status.
//!   details` (S11); a failure is INTERNAL.
//! - `GetTranscript` and `AssembleContext` are served (slice 3), and
//!   `CreateRun`, `GetRun` and `WatchRun` (U4): a watch's events pumped from
//!   a blocking thread into its stream; `GetTrust` and `ListTrusts` (step 8
//!   U1).
//! - `DeleteSession`, `SweepSessions` and `ReplaceSealKey` are served only in
//!   a `purge` build (M5, the feature of the same name); every other
//!   RPC is the generated default, UNIMPLEMENTED, to the user bearer alone
//!   (a plain build's `DeleteSession`, `SweepSessions` and `ReplaceSealKey`
//!   among them).

use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll};

use angzarr_coordinator::{Arrival, Credential, Gate, Unauthenticated};
use angzarr_coordinator_grpc::{bearer, status_of};
use daemon_api::{ApiError, Calls, Infrastructure};
use daemon_proto::service::ctxloom_server::{Ctxloom, CtxloomServer};
use daemon_proto::service::v2::ctxloom_service_server::CtxloomServiceServer;
use daemon_proto::v1;
use prost::Message;
use runs_application::{RunGate, UserGate};
use tonic::body::Body;
use tonic::codegen::tokio_stream::wrappers::ReceiverStream;
use tonic::codegen::{http, BoxFuture, BoxStream, Bytes, Service};
use tonic::metadata::{MetadataMap, MetadataValue};
use tonic::server::NamedService;
use tonic::{Code, Request, Response, Status};

mod runner;
pub use runner::{
    Attachment, ControlEvents, CoordinatedWrites, Registry, RunnerServer, RunnerWrites, Unsent,
};

/// How many of a watched run's events wait for its caller to read them.
const WATCH_BUFFER: usize = 16;

/// How many watch streams (`WatchRun`, `WatchLibrary`, `WatchSession`,
/// `WatchApprovals`, `WatchTop`) one principal may hold open at once. Each costs a task and a
/// buffer for as long as it is held, so a caller that opens them without
/// ending any is refused, not served until the daemon is out of memory. Sixty
/// four is far above what a person's terminals and the agents they host hold
/// (a `top`, a watch per hosted session and per run) and far below what
/// exhausts a daemon. The one principal this service admits is the user
/// ([`UserGate`]): the cap is the user's, and a service that admits more
/// principals counts each separately.
pub const MAX_WATCHES_PER_PRINCIPAL: usize = 64;

/// The most bytes a request to the `Ctxloom` service may hold; past it a
/// request is refused before it is decoded (and after the gate has
/// authenticated it). The largest requests are a library write's document,
/// an import and a launch's environment and prompt; tonic's own default is
/// this value, stated so that a change of tonic's default does not change the
/// daemon's.
pub const MAX_REQUEST_BYTES: usize = 4 * 1024 * 1024;

/// What a watch refused past the cap says. It names the limit, never a
/// caller.
const WATCH_LIMIT_MESSAGE: &str = "too many watches are open; end one and ask again";

/// The application's wait, on this runtime's timer.
struct TokioTimer;

impl daemon_api::Timer for TokioTimer {
    fn sleep(
        &self,
        wait: std::time::Duration,
    ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(tokio::time::sleep(wait))
    }
}

/// The service's own name, as a router routes it.
pub use daemon_proto::service::ctxloom_server::SERVICE_NAME;

/// The second package's service's own name.
pub use daemon_proto::service::v2::ctxloom_service_server::SERVICE_NAME as SERVICE_NAME_V2;

/// The service, ready to be added to a server: `calls` behind `gate`,
/// every request admitted before it reaches a handler or the generated
/// UNIMPLEMENTED.
pub fn service(
    calls: Arc<dyn Calls>,
    gate: UserGate,
) -> Gated<Warned<Negotiated<CtxloomServer<Served>>>> {
    service_limited(calls, gate, MAX_WATCHES_PER_PRINCIPAL)
}

/// [`service`] with at most `watches` watch streams open at once (a test's
/// small cap; the daemon's is [`MAX_WATCHES_PER_PRINCIPAL`]).
pub fn service_limited(
    calls: Arc<dyn Calls>,
    gate: UserGate,
    watches: usize,
) -> Gated<Warned<Negotiated<CtxloomServer<Served>>>> {
    gated(
        Warned {
            inner: negotiated(
                CtxloomServer::new(Served {
                    calls: Arc::clone(&calls),
                    watches: Arc::new(tokio::sync::Semaphore::new(watches)),
                    holders: daemon_api::Holders::default(),
                })
                .max_decoding_message_size(MAX_REQUEST_BYTES),
                Arc::clone(&calls),
            ),
            calls,
        },
        gate,
    )
}

/// The daemon API's two packages' services, each behind its gate and its
/// judge: `Ctxloom` of `ctxloom.v1` and `CtxloomService` of `ctxloom.v2`.
pub type Services = (
    Gated<Warned<Negotiated<CtxloomServer<Served>>>>,
    Gated<Warned<Negotiated<CtxloomServiceServer<ServedV2>>>>,
);

/// The daemon API's two packages as the daemon serves them, side by side
/// (`ctxloom.v1`'s `Ctxloom` and `ctxloom.v2`'s `CtxloomService`): the same
/// `calls`, the same place cap for watches, each behind the bearer gate and
/// the judge of its calls' offers.
pub fn services(calls: Arc<dyn Calls>, gate: UserGate, holders: daemon_api::Holders) -> Services {
    services_accepting(calls, gate, daemon_api::accepts(), holders)
}

/// [`services`] judging offers against `accepts`, as
/// [`negotiated_accepting`].
pub fn services_accepting(
    calls: Arc<dyn Calls>,
    gate: UserGate,
    accepts: Vec<v1::PackageRange>,
    holders: daemon_api::Holders,
) -> Services {
    let served = Served {
        calls: Arc::clone(&calls),
        watches: Arc::new(tokio::sync::Semaphore::new(MAX_WATCHES_PER_PRINCIPAL)),
        holders,
    };
    let first = gated(
        Warned {
            inner: negotiated_accepting(
                CtxloomServer::new(served.clone()).max_decoding_message_size(MAX_REQUEST_BYTES),
                Arc::clone(&calls),
                accepts.clone(),
            ),
            calls: Arc::clone(&calls),
        },
        gate.clone(),
    );
    let second = gated(
        Warned {
            inner: negotiated_accepting(
                CtxloomServiceServer::new(lifting(served))
                    .max_decoding_message_size(MAX_REQUEST_BYTES),
                Arc::clone(&calls),
                accepts,
            ),
            calls,
        },
        gate,
    );
    (first, second)
}

/// `inner` behind the user bearer ([`Gated`]): the coordinator's front too.
pub fn gated<S>(inner: S, gate: UserGate) -> Gated<S> {
    Gated {
        inner,
        gate: Arc::new(gate),
    }
}

/// `inner`, every request judged by the `ctxloom-api` offer it carries
/// ([`Negotiated`]).
pub fn negotiated<S>(inner: S, calls: Arc<dyn Calls>) -> Negotiated<S> {
    negotiated_accepting(inner, calls, daemon_api::accepts())
}

/// [`negotiated`] judging against `accepts`, not this build's own: the
/// daemon's family table is [`daemon_api::accepts`]; another is a test's, to
/// hold a server to the packages it names.
pub fn negotiated_accepting<S>(
    inner: S,
    calls: Arc<dyn Calls>,
    accepts: Vec<v1::PackageRange>,
) -> Negotiated<S> {
    Negotiated {
        inner,
        calls,
        accepts: Arc::new(accepts),
    }
}

/// A gRPC service `inner` that judges every request by the packages it
/// offers in its `ctxloom-api` header, before the request reaches `inner`
/// (headers alone: a body is never read). An offer the daemon accepts is
/// told to [`Calls::agreed`], and the agreement is echoed in the answer's
/// own `ctxloom-api` header, in `accepts` order; one it does not is the
/// typed refusal of [`daemon_api_contract::negotiate`], a failed precondition
/// naming what is accepted, with no echo. Behind [`Gated`], so a caller that
/// is not the user is told none of it.
#[derive(Clone)]
pub struct Negotiated<S> {
    inner: S,
    calls: Arc<dyn Calls>,
    /// What this daemon accepts: its build's ([`daemon_api::accepts`]), or
    /// the set a test gives it.
    accepts: Arc<Vec<v1::PackageRange>>,
}

impl<S: NamedService> NamedService for Negotiated<S> {
    const NAME: &'static str = S::NAME;
}

impl<S> Service<http::Request<Body>> for Negotiated<S>
where
    S: Service<http::Request<Body>, Response = http::Response<Body>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<Self::Response, Self::Error>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let calls = Arc::clone(&self.calls);
        let accepts = Arc::clone(&self.accepts);
        // As [`Gated`]: the clone made ready is the one called.
        let fresh = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, fresh);
        Box::pin(async move {
            let offered = offered_in(request.headers());
            let path = request.uri().path().to_string();
            match daemon_api::negotiate_call(&accepts, offered.as_deref(), &path) {
                Err(refused) => {
                    // Spelled in the package of the path it was called on.
                    let status = status_of_error(ApiError::Refused(refused));
                    let status = match path_package_is_second(&path) {
                        true => daemon_proto::status_to_v2(status),
                        false => status,
                    };
                    Ok(status.into_http())
                }
                Ok(agreed) => {
                    calls.agreed(&agreed);
                    let mut response = inner.call(request).await?;
                    echo(response.headers_mut(), &agreed.packages);
                    Ok(response)
                }
            }
        })
    }
}

/// Whether `path` names the service of the daemon API's second package.
fn path_package_is_second(path: &str) -> bool {
    path.starts_with("/ctxloom.v2.")
}

/// The `ctxloom-api` offer `headers` carry: repeated values joined with ","
/// (RFC 9110 section 5.3); none when it names none, or a value is not text.
fn offered_in(headers: &http::HeaderMap) -> Option<String> {
    let values = headers
        .get_all(daemon_proto::API_METADATA)
        .iter()
        .map(|value| value.to_str().ok())
        .collect::<Option<Vec<_>>>()?;
    (!values.is_empty()).then(|| values.join(","))
}

/// `agreed` echoed in `headers` as the answer's [`daemon_proto::API_METADATA`].
fn echo(headers: &mut http::HeaderMap, agreed: &daemon_proto::Packages) {
    headers.insert(
        daemon_proto::API_METADATA,
        http::HeaderValue::from_str(&agreed.text()).expect("package names are header text"),
    );
}

/// A gRPC service `inner` whose every answer carries the daemon's release
/// ([`name_release`]) and its standing
/// warnings (owner ruling OD-55) as response metadata
/// ([`daemon_proto::WARNING_METADATA`], one prost-encoded `Notice` per
/// value), a refusal's or failure's status too: a command learns them from
/// the answer it already has, never by a call of its own. Behind [`Gated`],
/// so a caller that is not the user is told none. The warnings are read
/// once the answer is made, so a drain's answer carries its hand-over.
#[derive(Clone)]
pub struct Warned<S> {
    inner: S,
    calls: Arc<dyn Calls>,
}

impl<S: NamedService> NamedService for Warned<S> {
    const NAME: &'static str = S::NAME;
}

impl<S> Service<http::Request<Body>> for Warned<S>
where
    S: Service<http::Request<Body>, Response = http::Response<Body>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<Self::Response, Self::Error>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let calls = Arc::clone(&self.calls);
        // As [`Gated`]: the clone made ready is the one called.
        let fresh = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, fresh);
        Box::pin(async move {
            let mut response = inner.call(request).await?;
            // The warnings read the round and the read models' locks: on the
            // blocking pool, never on this async worker.
            let (warnings, version) = held_projection::blocking_side::spawn_blocking(move || {
                (calls.warnings(), calls.version())
            })
            .await
            .unwrap_or_else(|joined| match joined.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                Err(_) => (Vec::new(), String::new()),
            });
            warn(response.headers_mut(), &warnings);
            name_release(response.headers_mut(), &version);
            Ok(response)
        })
    }
}

/// A gRPC service `inner` that tells `tell` each request's path (its
/// method, `/ctxloom.v1.Ctxloom/GetDaemon`) as it arrives: the daemon's
/// own record of the calls made of it, for a test under test-support to
/// count them (OD-55: no command asks `GetDaemon` for the warnings).
#[derive(Clone)]
pub struct Told<S> {
    inner: S,
    tell: Arc<dyn Fn(&str) + Send + Sync>,
}

/// `inner`, each request's path told to `tell` ([`Told`]).
pub fn telling<S>(inner: S, tell: Arc<dyn Fn(&str) + Send + Sync>) -> Told<S> {
    Told { inner, tell }
}

impl<S: NamedService> NamedService for Told<S> {
    const NAME: &'static str = S::NAME;
}

impl<S> Service<http::Request<Body>> for Told<S>
where
    S: Service<http::Request<Body>, Response = http::Response<Body>, Error = Infallible>,
{
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        (self.tell)(request.uri().path());
        self.inner.call(request)
    }
}

/// `warnings` added to `headers`, one [`daemon_proto::WARNING_METADATA`]
/// value each, in order.
pub fn warn(headers: &mut http::HeaderMap, warnings: &[v1::Notice]) {
    let mut metadata = MetadataMap::new();
    for warning in warnings {
        metadata.append_bin(
            daemon_proto::WARNING_METADATA,
            MetadataValue::from_bytes(&warning.encode_to_vec()),
        );
    }
    headers.extend(metadata.into_headers());
}

/// `version` (the build stamp) added to `headers` as
/// [`daemon_proto::VERSION_METADATA`]. A stamp that is empty, or not a legal
/// header value, names none.
pub fn name_release(headers: &mut http::HeaderMap, version: &str) {
    if let Ok(version) = http::HeaderValue::from_str(version) {
        if !version.is_empty() {
            headers.insert(daemon_proto::VERSION_METADATA, version);
        }
    }
}

/// The `Ctxloom` service's handlers.
#[derive(Clone)]
pub struct Served {
    calls: Arc<dyn Calls>,
    /// The places of the open watch streams: one is taken before a watch is
    /// asked of the use case and given back when its task ends.
    watches: Arc<tokio::sync::Semaphore>,
    /// Where each watch's pump task registers, so the daemon's exit ends them
    /// and waits for them before it closes the store.
    holders: daemon_api::Holders,
}

/// A gRPC service `inner` behind the user bearer: a request is handed on
/// only once `gate` admits the bearer it presents; any other (none, another
/// bearer, a malformed `authorization`) is answered the gate's one bare
/// UNAUTHENTICATED, whatever its path names.
#[derive(Clone)]
pub struct Gated<S> {
    inner: S,
    gate: Arc<UserGate>,
}

impl<S: NamedService> NamedService for Gated<S> {
    const NAME: &'static str = S::NAME;
}

impl<S> Service<http::Request<Body>> for Gated<S>
where
    S: Service<http::Request<Body>, Response = http::Response<Body>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<Self::Response, Self::Error>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let gate = Arc::clone(&self.gate);
        // The clone that was made ready is the one called (tower's rule);
        // the one left behind is readied again before the next call.
        let fresh = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, fresh);
        Box::pin(async move {
            let metadata = MetadataMap::from_headers(request.headers().clone());
            if admitted(&gate, &metadata).await {
                inner.call(request).await
            } else {
                Ok(status_of(&Unauthenticated.coded()).into_http())
            }
        })
    }
}

/// Whether `metadata` presents the bearer `gate` admits.
async fn admitted(gate: &UserGate, metadata: &MetadataMap) -> bool {
    let Ok(Some(presented)) = bearer(metadata) else {
        return false;
    };
    let credential = Credential::bearer(presented.secret().as_bytes());
    gate.identify(Arrival::Loopback, Some(&credential))
        .await
        .is_ok()
}

/// Who a run's listener speaks for: the run's own session, by resource name.
/// Set on every request the run's listener admits, so a handler that takes a
/// requester or an owner from the request takes the credential's instead
/// (design 8.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunScope {
    session: String,
    /// The library trees the run's footprint names, read or write, each with
    /// the paths its grants cover: what a read of a tree's state is limited
    /// to.
    trees: Vec<(String, Vec<String>)>,
}

impl RunScope {
    /// The scope of the run whose session is `session` (`projects/{p}/
    /// sessions/{s}`).
    pub fn of(session: &str) -> RunScope {
        RunScope {
            session: session.to_string(),
            trees: Vec::new(),
        }
    }

    /// This scope, limited to the trees `footprint` names.
    pub fn over(mut self, footprint: Option<&runs::Footprint>) -> RunScope {
        let mut trees: Vec<(String, Vec<String>)> = Vec::new();
        for grant in footprint.iter().flat_map(|footprint| &footprint.trees) {
            match trees.iter_mut().find(|(tree, _)| *tree == grant.tree) {
                Some((_, paths)) => paths.extend(grant.paths.clone()),
                None => trees.push((grant.tree.clone(), grant.paths.clone())),
            }
        }
        self.trees = trees;
        self
    }

    /// The scope the listener put on `request`; none on the user's.
    fn of_request<T>(request: &Request<T>) -> Option<RunScope> {
        request.extensions().get::<RunScope>().cloned()
    }
}

/// The `Ctxloom` service of every runner: `calls` behind the runners' own
/// bearers, and only the RPCs of `daemon-api`'s run table. Each request is
/// scoped to the session of the runner its bearer names.
pub fn run_service(
    calls: Arc<dyn Calls>,
    gate: RunGate,
) -> RunGated<Warned<Negotiated<CtxloomServer<Served>>>> {
    RunGated {
        inner: Warned {
            inner: negotiated(
                CtxloomServer::new(Served {
                    calls: Arc::clone(&calls),
                    watches: Arc::new(tokio::sync::Semaphore::new(MAX_WATCHES_PER_PRINCIPAL)),
                    holders: daemon_api::Holders::default(),
                })
                .max_decoding_message_size(MAX_REQUEST_BYTES),
                Arc::clone(&calls),
            ),
            calls,
        },
        gate: Arc::new(gate),
    }
}

/// A gRPC service `inner` behind the runners' bearers ([`RunGate`]): a
/// request is handed on only when the gate admits its bearer AND its RPC is
/// on the run table; the first failure is the bare UNAUTHENTICATED of
/// [`Gated`], the second permission-denied status
/// `daemon-api-outside-run-scope`.
#[derive(Clone)]
pub struct RunGated<S> {
    inner: S,
    gate: Arc<RunGate>,
}

impl<S: NamedService> NamedService for RunGated<S> {
    const NAME: &'static str = S::NAME;
}

impl<S> Service<http::Request<Body>> for RunGated<S>
where
    S: Service<http::Request<Body>, Response = http::Response<Body>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<Self::Response, Self::Error>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut request: http::Request<Body>) -> Self::Future {
        let gate = Arc::clone(&self.gate);
        let fresh = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, fresh);
        Box::pin(async move {
            let metadata = MetadataMap::from_headers(request.headers().clone());
            let Some(runner) = admitted_run(&gate, &metadata).await else {
                return Ok(status_of(&Unauthenticated.coded()).into_http());
            };
            let rpc = request.uri().path().to_string();
            if !daemon_api::run_scoped(&rpc) {
                return Ok(outside_run_scope(&rpc).into_http());
            }
            request
                .extensions_mut()
                .insert(RunScope::of(&runner.session_resource()).over(runner.footprint()));
            inner.call(request).await
        })
    }
}

/// The runner whose attach key `metadata` presents.
async fn admitted_run(gate: &RunGate, metadata: &MetadataMap) -> Option<runs_application::Runner> {
    let Ok(Some(presented)) = bearer(metadata) else {
        return None;
    };
    let credential = Credential::bearer(presented.secret().as_bytes());
    let principal = gate
        .identify(Arrival::Loopback, Some(&credential))
        .await
        .ok()?;
    Some(principal.identity().clone())
}

/// permission-denied status for the RPC `rpc` a run's bearer may not call.
fn outside_run_scope(rpc: &str) -> Status {
    let denied = daemon_api::OutsideRunScope {
        rpc: rpc.rsplit('/').next().unwrap_or(rpc).to_string(),
    };
    let notice = denied.notice();
    let code = notice.code;
    let info = ErrorInfo {
        reason: code.clone(),
        domain: DIAGNOSED_DOMAIN.to_string(),
        metadata: notice
            .args
            .into_iter()
            .map(|arg| (arg.name, arg.value))
            .collect(),
    };
    let details = RpcStatus {
        code: Infrastructure::Denied.status(),
        message: code.clone(),
        details: vec![prost_types::Any {
            type_url: "type.googleapis.com/google.rpc.ErrorInfo".to_string(),
            value: info.encode_to_vec(),
        }],
    };
    Status::with_details(
        Code::from_i32(Infrastructure::Denied.status()),
        code,
        Bytes::from(details.encode_to_vec()),
    )
}

/// `google.rpc.Status`, as googleapis defines it: what a status's details
/// carry.
#[derive(Clone, PartialEq, Message)]
struct RpcStatus {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(string, tag = "2")]
    message: String,
    #[prost(message, repeated, tag = "3")]
    details: Vec<prost_types::Any>,
}

/// `google.rpc.ErrorInfo`, as googleapis defines it.
#[derive(Clone, PartialEq, Message)]
struct ErrorInfo {
    #[prost(string, tag = "1")]
    reason: String,
    #[prost(string, tag = "2")]
    domain: String,
    #[prost(btree_map = "string, string", tag = "3")]
    metadata: std::collections::BTreeMap<String, String>,
}

/// The `ErrorInfo` domain of a failure the daemon says in a diagnostic of
/// its own: its reason is the diagnostic's code.
pub const DIAGNOSED_DOMAIN: &str = daemon_api::DIAGNOSED;

/// `error` as the status the caller is answered.
fn status_of_error(error: ApiError) -> Status {
    match error {
        ApiError::Refused(refused) => {
            let code = Code::from_i32(refused.code);
            let message = refused
                .refusal
                .type_url
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_string();
            let details = RpcStatus {
                code: refused.code,
                message: message.clone(),
                details: vec![refused.refusal],
            };
            Status::with_details(code, message, Bytes::from(details.encode_to_vec()))
        }
        ApiError::Failed { detail } => infrastructure(Infrastructure::Failed, detail),
        // A failure in a diagnostic of its own (step 10a U2): its code as a
        // `google.rpc.ErrorInfo`'s reason, its args its metadata.
        ApiError::Diagnosed { code, args } => {
            let info = ErrorInfo {
                reason: code.clone(),
                domain: DIAGNOSED_DOMAIN.to_string(),
                metadata: args.into_iter().map(|arg| (arg.name, arg.value)).collect(),
            };
            let status = Code::from_i32(Infrastructure::Unmet.status());
            let details = RpcStatus {
                code: status as i32,
                message: code.clone(),
                details: vec![prost_types::Any {
                    type_url: "type.googleapis.com/google.rpc.ErrorInfo".to_string(),
                    value: info.encode_to_vec(),
                }],
            };
            Status::with_details(status, code, Bytes::from(details.encode_to_vec()))
        }
        ApiError::Unimplemented { method } => infrastructure(
            Infrastructure::Unimplemented,
            format!("{method} is not served yet"),
        ),
    }
}

/// An infrastructure error, said `message`, as the status the tree's one
/// root ([`Infrastructure`]) names for it: a status this service never
/// spells itself.
fn infrastructure(error: Infrastructure, message: impl Into<String>) -> Status {
    Status::new(Code::from_i32(error.status()), message)
}

/// The projections a session read answers from: what it says of how current
/// it is names these (the notice `daemon-api-as-of`, only while one is behind).
const SESSION_READS: &[&str] = &["session-index"];
/// `GetSession` reads the pending messages and the board beside the index.
const SESSION_DETAIL_READS: &[&str] = &["session-index", "pending-messages", "daemon-board"];
const APPROVAL_READS: &[&str] = &["pending-approvals"];
const TRUST_READS: &[&str] = &["trust-index"];

impl Served {
    /// A place for one more watch stream, or the refusal that the cap is
    /// reached. Taken before the watch is asked of the use case, held by the
    /// task that serves it.
    fn watch_place(&self) -> Result<tokio::sync::OwnedSemaphorePermit, Status> {
        Arc::clone(&self.watches)
            .try_acquire_owned()
            .map_err(|_| infrastructure(Infrastructure::Exhausted, WATCH_LIMIT_MESSAGE))
    }

    /// [`Served::answer`], the answer's `NOTICE_METADATA` carrying how
    /// current it is when a projection it reads (`reads`, by name) is behind
    /// ([`Calls::as_of`]), and nothing otherwise. The notice is worked out on
    /// the blocking pool beside the use case, never on an async worker: it
    /// reads the projections' locks, and a lock waited on from a worker
    /// parks it.
    async fn answer_as_of<T, R, F, Fut>(
        &self,
        request: Request<T>,
        reads: &'static [&'static str],
        call: F,
    ) -> Result<Response<R>, Status>
    where
        T: Send + 'static,
        R: Send + 'static,
        F: FnOnce(Arc<dyn Calls>, T) -> Fut + Send + 'static,
        Fut: Future<Output = Result<R, ApiError>> + Send,
    {
        let (answered, notices) = self
            .run(request, call, move |calls| calls.as_of(reads))
            .await?;
        let mut response = answered.map(Response::new).map_err(status_of_error)?;
        noticed(response.metadata_mut(), &notices);
        Ok(response)
    }

    /// Answer `request` (admitted already, by [`Gated`], and its offer
    /// agreed, by [`Negotiated`]) with `call`'s use case, run on the blocking
    /// pool (M10).
    async fn answer<T, R, F, Fut>(
        &self,
        request: Request<T>,
        call: F,
    ) -> Result<Response<R>, Status>
    where
        T: Send + 'static,
        R: Send + 'static,
        F: FnOnce(Arc<dyn Calls>, T) -> Fut + Send + 'static,
        Fut: Future<Output = Result<R, ApiError>> + Send,
    {
        let (answered, _) = self.run(request, call, |_| Vec::new()).await?;
        answered.map(Response::new).map_err(status_of_error)
    }

    /// `call`'s use case on the blocking pool, and `notices` (what the answer
    /// says of itself) worked out there too, once the use case answered
    /// without a refusal: everything that may wait on a lock stays off the
    /// async workers.
    async fn run<T, R, F, Fut>(
        &self,
        request: Request<T>,
        call: F,
        notices: impl FnOnce(&dyn Calls) -> Vec<v1::Notice> + Send + 'static,
    ) -> Result<(Result<R, ApiError>, Vec<v1::Notice>), Status>
    where
        T: Send + 'static,
        R: Send + 'static,
        F: FnOnce(Arc<dyn Calls>, T) -> Fut + Send + 'static,
        Fut: Future<Output = Result<R, ApiError>> + Send,
    {
        let calls = Arc::clone(&self.calls);
        let message = request.into_inner();
        let runtime = tokio::runtime::Handle::current();
        held_projection::blocking_side::spawn_blocking(move || {
            let answered = runtime.block_on(call(Arc::clone(&calls), message));
            let said = if answered.is_ok() {
                notices(calls.as_ref())
            } else {
                Vec::new()
            };
            (answered, said)
        })
        .await
        .map_err(|joined| infrastructure(Infrastructure::Failed, joined.to_string()))
    }
}

#[tonic::async_trait]
impl Ctxloom for Served {
    async fn get_daemon(
        &self,
        request: Request<v1::GetDaemonRequest>,
    ) -> Result<Response<v1::Daemon>, Status> {
        self.answer(request, |calls, _| async move { calls.get_daemon().await })
            .await
    }

    async fn stop_daemon(
        &self,
        request: Request<v1::StopDaemonRequest>,
    ) -> Result<Response<v1::Daemon>, Status> {
        self.answer(request, |calls, message| async move {
            calls.stop_daemon(message).await
        })
        .await
    }

    async fn resolve_project(
        &self,
        request: Request<v1::ResolveProjectRequest>,
    ) -> Result<Response<v1::Project>, Status> {
        self.answer(request, |calls, message| async move {
            calls.resolve_project(message).await
        })
        .await
    }

    async fn get_project(
        &self,
        request: Request<v1::GetProjectRequest>,
    ) -> Result<Response<v1::Project>, Status> {
        self.answer_as_of(request, SESSION_READS, |calls, message| async move {
            calls.get_project(message).await
        })
        .await
    }

    async fn get_session(
        &self,
        request: Request<v1::GetSessionRequest>,
    ) -> Result<Response<v1::Session>, Status> {
        self.answer_as_of(request, SESSION_DETAIL_READS, |calls, message| async move {
            calls.get_session(message).await
        })
        .await
    }

    async fn list_sessions(
        &self,
        request: Request<v1::ListSessionsRequest>,
    ) -> Result<Response<v1::ListSessionsResponse>, Status> {
        self.answer_as_of(request, SESSION_READS, |calls, message| async move {
            calls.list_sessions(message).await
        })
        .await
    }

    async fn search_sessions(
        &self,
        request: Request<v1::SearchSessionsRequest>,
    ) -> Result<Response<v1::ListSessionsResponse>, Status> {
        self.answer_as_of(request, SESSION_READS, |calls, message| async move {
            calls.search_sessions(message).await
        })
        .await
    }

    async fn get_transcript(
        &self,
        request: Request<v1::GetTranscriptRequest>,
    ) -> Result<Response<v1::Transcript>, Status> {
        self.answer_as_of(request, SESSION_READS, |calls, message| async move {
            calls.get_transcript(message).await
        })
        .await
    }

    async fn assemble_context(
        &self,
        request: Request<v1::AssembleContextRequest>,
    ) -> Result<Response<v1::AssembledContext>, Status> {
        self.answer(request, |calls, message| async move {
            calls.assemble_context(message).await
        })
        .await
    }

    async fn create_approval(
        &self,
        request: Request<v1::CreateApprovalRequest>,
    ) -> Result<Response<v1::Approval>, Status> {
        self.answer(request, |calls, message| async move {
            calls.create_approval(message).await
        })
        .await
    }

    async fn get_approval(
        &self,
        request: Request<v1::GetApprovalRequest>,
    ) -> Result<Response<v1::Approval>, Status> {
        self.answer_as_of(request, APPROVAL_READS, |calls, message| async move {
            calls.get_approval(message).await
        })
        .await
    }

    async fn send_message(
        &self,
        request: Request<v1::SendMessageRequest>,
    ) -> Result<Response<v1::SendMessageResponse>, Status> {
        let scope = RunScope::of_request(&request);
        self.answer(request, move |calls, mut message| async move {
            if let Some(scope) = scope {
                message.requester = scope.session;
            }
            calls.send_message(message).await
        })
        .await
    }

    async fn close_session(
        &self,
        request: Request<v1::CloseSessionRequest>,
    ) -> Result<Response<v1::CloseSessionResponse>, Status> {
        let scope = RunScope::of_request(&request);
        self.answer(request, move |calls, mut message| async move {
            if let Some(scope) = scope {
                message.requester = scope.session;
            }
            calls.close_session(message).await
        })
        .await
    }

    async fn stop_session(
        &self,
        request: Request<v1::StopSessionRequest>,
    ) -> Result<Response<v1::StopSessionResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.stop_session(message).await
        })
        .await
    }

    async fn renew_lease(
        &self,
        request: Request<v1::RenewLeaseRequest>,
    ) -> Result<Response<v1::RenewLeaseResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.renew_lease(message).await
        })
        .await
    }

    async fn answer_approval(
        &self,
        request: Request<v1::AnswerApprovalRequest>,
    ) -> Result<Response<v1::AnswerApprovalResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.answer_approval(message).await
        })
        .await
    }

    async fn list_approvals(
        &self,
        request: Request<v1::ListApprovalsRequest>,
    ) -> Result<Response<v1::ListApprovalsResponse>, Status> {
        self.answer_as_of(request, APPROVAL_READS, |calls, message| async move {
            calls.list_approvals(message).await
        })
        .await
    }

    /// Awaited here, never on a blocking thread: the wait lasts as long as
    /// the user takes, and a caller that hangs up (its deadline passed, its
    /// call cancelled) drops it, so no wait outlives its caller.
    async fn wait_approval(
        &self,
        request: Request<v1::WaitApprovalRequest>,
    ) -> Result<Response<v1::Approval>, Status> {
        let calls = Arc::clone(&self.calls);
        calls
            .wait_approval(request.into_inner())
            .await
            .map(Response::new)
            .map_err(status_of_error)
    }

    async fn get_trust(
        &self,
        request: Request<v1::GetTrustRequest>,
    ) -> Result<Response<v1::Trust>, Status> {
        self.answer_as_of(request, TRUST_READS, |calls, message| async move {
            calls.get_trust(message).await
        })
        .await
    }

    async fn list_trusts(
        &self,
        request: Request<v1::ListTrustsRequest>,
    ) -> Result<Response<v1::ListTrustsResponse>, Status> {
        self.answer_as_of(request, TRUST_READS, |calls, message| async move {
            calls.list_trusts(message).await
        })
        .await
    }

    async fn list_home_writes(
        &self,
        request: Request<v1::ListHomeWritesRequest>,
    ) -> Result<Response<v1::ListHomeWritesResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.list_home_writes(message).await
        })
        .await
    }

    async fn update_home_write(
        &self,
        request: Request<v1::UpdateHomeWriteRequest>,
    ) -> Result<Response<v1::UpdateHomeWriteResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.update_home_write(message).await
        })
        .await
    }

    async fn create_run(
        &self,
        request: Request<v1::CreateRunRequest>,
    ) -> Result<Response<v1::Run>, Status> {
        self.answer(request, |calls, message| async move {
            calls.create_run(message).await
        })
        .await
    }

    async fn create_hand_off(
        &self,
        request: Request<v1::CreateHandOffRequest>,
    ) -> Result<Response<v1::HandOff>, Status> {
        let scope = RunScope::of_request(&request);
        self.answer(request, move |calls, mut message| async move {
            if let Some(scope) = scope {
                message.owner = scope.session;
            }
            calls.create_hand_off(message).await
        })
        .await
    }

    async fn redeliver_context(
        &self,
        request: Request<v1::RedeliverContextRequest>,
    ) -> Result<Response<v1::RedeliveredContext>, Status> {
        self.answer(request, |calls, message| async move {
            calls.redeliver_context(message).await
        })
        .await
    }

    async fn deliver_hook_context(
        &self,
        request: Request<v1::DeliverHookContextRequest>,
    ) -> Result<Response<v1::HookContext>, Status> {
        self.answer(request, |calls, message| async move {
            calls.deliver_hook_context(message).await
        })
        .await
    }

    async fn acknowledge_hook_delivery(
        &self,
        request: Request<v1::AcknowledgeHookDeliveryRequest>,
    ) -> Result<Response<v1::HookDeliveryAcknowledged>, Status> {
        self.answer(request, |calls, message| async move {
            calls.acknowledge_hook_delivery(message).await
        })
        .await
    }

    async fn get_run(
        &self,
        request: Request<v1::GetRunRequest>,
    ) -> Result<Response<v1::Run>, Status> {
        self.answer(request, |calls, message| async move {
            calls.get_run(message).await
        })
        .await
    }

    /// A tree's state, read by the user of any tree and by a run of the trees
    /// its footprint names; a run asking another's is refused as holding no
    /// grant there, with the code and class a runner acts on.
    async fn get_tree_state(
        &self,
        request: Request<v1::GetTreeStateRequest>,
    ) -> Result<Response<v1::TreeState>, Status> {
        let scope = RunScope::of_request(&request);
        let paths = match &scope {
            Some(scope) => {
                let tree = &request.get_ref().tree;
                match scope.trees.iter().find(|(named, _)| named == tree) {
                    Some((_, paths)) => Some(paths.clone()),
                    None => {
                        return Err(crate::runner::denied_status(
                            &runs_application::Denied::NoGrant { tree: tree.clone() },
                        ))
                    }
                }
            }
            None => None,
        };
        let mut answered = self
            .answer(request, |calls, message| async move {
                calls.get_tree_state(message).await
            })
            .await?;
        // A run is told the files its grants cover and no others.
        if let Some(paths) = paths {
            answered
                .get_mut()
                .entries
                .retain(|entry| runs_application::covers(&paths, &entry.path));
        }
        Ok(answered)
    }

    /// The run's events, awaited on a task of its own as its stream tells
    /// them (no thread parked), until its end or until the caller is gone; a
    /// caller that goes changes nothing of the run (owner s4-Q7).
    async fn watch_run(
        &self,
        request: Request<v1::WatchRunRequest>,
    ) -> Result<Response<BoxStream<v1::RunEvent>>, Status> {
        let place = self.watch_place()?;
        let mut events = self
            .answer(request, |calls, message| async move {
                calls.watch_run(message).await
            })
            .await?
            .into_inner();
        let (tell, heard) = tokio::sync::mpsc::channel(WATCH_BUFFER);
        pump(&self.holders, place, async move {
            loop {
                let next = tokio::select! {
                    next = events.next_event() => next,
                    () = tell.closed() => return,
                };
                let event = match next {
                    Ok(Some(event)) => event,
                    Ok(None) => return,
                    Err(error) => {
                        let _ = tell.send(Err(status_of_error(error))).await;
                        return;
                    }
                };
                if tell.send(Ok(event)).await.is_err() {
                    return;
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(heard))))
    }

    /// The named trees' changes (step 10c G7), awaited on a task of its own
    /// as the checkout model records them (no wake callback, no thread
    /// parked), until the caller is gone.
    async fn watch_library(
        &self,
        request: Request<v1::WatchLibraryRequest>,
    ) -> Result<Response<BoxStream<v1::LibraryChange>>, Status> {
        let place = self.watch_place()?;
        let mut tail = self
            .answer(request, |calls, message| async move {
                calls.watch_library(message).await
            })
            .await?
            .into_inner();
        let (tell, heard) = tokio::sync::mpsc::channel(WATCH_BUFFER);
        pump(&self.holders, place, async move {
            loop {
                let changes = tokio::select! {
                    changes = tail.next_changes() => changes,
                    () = tell.closed() => return,
                };
                let changes = match changes {
                    Ok(changes) => changes,
                    Err(error) => {
                        let _ = tell.send(Err(status_of_error(error))).await;
                        return;
                    }
                };
                for change in changes {
                    if tell.send(Ok(change)).await.is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(heard))))
    }

    /// The session's signals (the terminal wake), awaited on a task of its
    /// own (no thread parked): the first at once, then each change, and the
    /// same signal again each keepalive, so a client that is gone is noticed
    /// when the next send cannot be made.
    async fn watch_session(
        &self,
        request: Request<v1::WatchSessionRequest>,
    ) -> Result<Response<BoxStream<v1::SessionSignal>>, Status> {
        let place = self.watch_place()?;
        let mut tail = self
            .answer(request, |calls, message| async move {
                calls.watch_session(message).await
            })
            .await?
            .into_inner();
        let (tell, heard) = tokio::sync::mpsc::channel(WATCH_BUFFER);
        pump(&self.holders, place, async move {
            loop {
                let keepalive = tail.keepalive();
                let signal = tokio::select! {
                    changed = tokio::time::timeout(keepalive, tail.next_change()) => {
                        match changed {
                            Ok(signal) => signal,
                            Err(_) => tail.current().await,
                        }
                    }
                    () = tell.closed() => return,
                };
                if tell.send(Ok(signal)).await.is_err() {
                    return;
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(heard))))
    }

    /// The project's asks (`ctxloom run`'s bell): the list as it stands,
    /// then each change as the daemon folds it, awaited on a task of its own
    /// (no thread parked, no timer), registered with the holders, until the
    /// caller is gone or the daemon's exit ends it. Dropping the
    /// response stream ends it.
    async fn watch_approvals(
        &self,
        request: Request<v1::WatchApprovalsRequest>,
    ) -> Result<Response<BoxStream<v1::ListApprovalsResponse>>, Status> {
        let place = self.watch_place()?;
        let mut tail = self
            .answer(request, |calls, message| async move {
                calls.watch_approvals(message).await
            })
            .await?
            .into_inner();
        let (tell, heard) = tokio::sync::mpsc::channel(WATCH_BUFFER);
        pump(&self.holders, place, async move {
            loop {
                let asks = tokio::select! {
                    asks = tail.next_change() => asks,
                    () = tell.closed() => return,
                };
                if tell.send(Ok(asks)).await.is_err() {
                    return;
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(heard))))
    }

    /// `ctxloom deck`'s watch (DRAFT): the snapshot, then each change as the
    /// daemon's models push it, awaited on a task of its own (no thread
    /// parked) until the caller is gone or the watch ends (its one session
    /// destroyed). Dropping the response stream ends it.
    async fn watch_top(
        &self,
        request: Request<v1::WatchTopRequest>,
    ) -> Result<Response<BoxStream<v1::TopEvent>>, Status> {
        let place = self.watch_place()?;
        let mut events = self
            .answer(request, |calls, message| async move {
                calls.watch_top(message).await
            })
            .await?
            .into_inner();
        let (tell, heard) = tokio::sync::mpsc::channel(WATCH_BUFFER);
        pump(&self.holders, place, async move {
            loop {
                let next = tokio::select! {
                    next = events.next_event(&TokioTimer) => next,
                    () = tell.closed() => return,
                };
                let Some(event) = next else { return };
                if tell.send(Ok(event)).await.is_err() {
                    return;
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(heard))))
    }

    #[cfg(feature = "purge")]
    async fn delete_session(
        &self,
        request: Request<v1::DeleteSessionRequest>,
    ) -> Result<Response<v1::DeleteSessionResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.delete_session(message).await
        })
        .await
    }

    async fn get_site_status(
        &self,
        request: Request<v1::GetSiteStatusRequest>,
    ) -> Result<Response<v1::GetSiteStatusResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.get_site_status(message).await
        })
        .await
    }

    async fn take_over_station(
        &self,
        request: Request<v1::TakeOverStationRequest>,
    ) -> Result<Response<v1::TakeOverStationResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.take_over_station(message).await
        })
        .await
    }

    async fn export_seal_key(
        &self,
        request: Request<v1::ExportSealKeyRequest>,
    ) -> Result<Response<v1::ExportSealKeyResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.export_seal_key(message).await
        })
        .await
    }

    async fn import_seal_key(
        &self,
        request: Request<v1::ImportSealKeyRequest>,
    ) -> Result<Response<v1::ImportSealKeyResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.import_seal_key(message).await
        })
        .await
    }

    #[cfg(feature = "purge")]
    async fn replace_seal_key(
        &self,
        request: Request<v1::ReplaceSealKeyRequest>,
    ) -> Result<Response<v1::ReplaceSealKeyResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.replace_seal_key(message).await
        })
        .await
    }

    #[cfg(feature = "purge")]
    async fn sweep_sessions(
        &self,
        request: Request<v1::SweepSessionsRequest>,
    ) -> Result<Response<v1::SweepSessionsResponse>, Status> {
        self.answer(request, |calls, message| async move {
            calls.sweep_sessions(message).await
        })
        .await
    }

    // The library's reads (step 10a U2, D12), from the one table: each
    // answered with its message, the notices the read said riding as
    // `NOTICE_METADATA` (owner ruling 2026-11-17).
    daemon_proto::library_reads!(library_read_handlers);

    // The library's writes (step 10b U3, D12), from their one table: each
    // answered with its message, its notices inside it.
    daemon_proto::library_writes!(library_write_handlers);

    // The `container` verbs' unary calls (owner, 2026-12-03).
    daemon_proto::container_calls!(library_write_handlers);

    /// A build's output and result, awaited on a task of its own as the
    /// work tells them (no thread parked), until it ends or the caller is
    /// gone; a failure ends the stream with its status. A caller that goes
    /// changes nothing of the build.
    async fn build_container_image(
        &self,
        request: Request<v1::BuildContainerImageRequest>,
    ) -> Result<Response<BoxStream<v1::ImageBuildEvent>>, Status> {
        let place = self.watch_place()?;
        let events = self
            .answer(request, |calls, message| async move {
                calls.build_container_image(message).await
            })
            .await?
            .into_inner();
        Ok(Response::new(pumped(events, (&self.holders, place))))
    }

    /// A prune's images, as a build's events are.
    async fn prune_container_images(
        &self,
        request: Request<v1::PruneContainerImagesRequest>,
    ) -> Result<Response<BoxStream<v1::ImagePruneEvent>>, Status> {
        let place = self.watch_place()?;
        let events = self
            .answer(request, |calls, message| async move {
                calls.prune_container_images(message).await
            })
            .await?
            .into_inner();
        Ok(Response::new(pumped(events, (&self.holders, place))))
    }
}

/// `events` pumped to the caller on a task of its own, under a watch's
/// place, with a failure as the stream's last status.
fn pumped<T: Send + 'static>(
    mut events: daemon_api::ContainerStream<T>,
    (holders, place): (&daemon_api::Holders, tokio::sync::OwnedSemaphorePermit),
) -> BoxStream<T> {
    let (tell, heard) = tokio::sync::mpsc::channel(WATCH_BUFFER);
    pump(holders, place, async move {
        loop {
            let next = tokio::select! {
                next = events.next_event() => next,
                () = tell.closed() => return,
            };
            let Some(event) = next else { return };
            let event = event.map_err(status_of_error);
            let failed = event.is_err();
            if tell.send(event).await.is_err() || failed {
                return;
            }
        }
    });
    Box::pin(ReceiverStream::new(heard))
}

/// [`Served`]'s library writes, from `daemon_proto::library_writes!`, in
/// the shape `tonic::async_trait` gives the generated trait's methods.
macro_rules! library_write_handlers {
    ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
        $(
            fn $method<'life0, 'async_trait>(
                &'life0 self,
                request: Request<v1::$request>,
            ) -> std::pin::Pin<
                Box<
                    dyn Future<Output = Result<Response<v1::$response>, Status>>
                        + Send
                        + 'async_trait,
                >,
            >
            where
                'life0: 'async_trait,
                Self: 'async_trait,
            {
                Box::pin(async move {
                    self.answer(request, |calls, message| async move {
                        calls.$method(message).await
                    })
                    .await
                })
            }
        )*
    };
}
use library_write_handlers;

/// [`Served`]'s library reads, from `daemon_proto::library_reads!`, in the
/// shape `tonic::async_trait` gives the generated trait's methods.
macro_rules! library_read_handlers {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            fn $method<'life0, 'async_trait>(
                &'life0 self,
                request: Request<v1::$request>,
            ) -> std::pin::Pin<
                Box<
                    dyn Future<Output = Result<Response<v1::$response>, Status>>
                        + Send
                        + 'async_trait,
                >,
            >
            where
                'life0: 'async_trait,
                Self: 'async_trait,
            {
                Box::pin(async move {
                    let read = self
                        .answer(request, |calls, message| async move {
                            calls.$method(message).await
                        })
                        .await?
                        .into_inner();
                    let mut response = Response::new(read.answer);
                    noticed(response.metadata_mut(), &read.notices);
                    Ok(response)
                })
            }
        )*
    };
}
use library_read_handlers;

/// `notices` added to `metadata`, one [`daemon_proto::NOTICE_METADATA`]
/// value each, in order: a library read's own (step 10a U2).
pub fn noticed(metadata: &mut MetadataMap, notices: &[v1::Notice]) {
    for notice in notices {
        metadata.append_bin(
            daemon_proto::NOTICE_METADATA,
            MetadataValue::from_bytes(&notice.encode_to_vec()),
        );
    }
}

/// `ctxloom.v2`'s `CtxloomService`, served by [`Served`]: each method lifts its
/// request to the first package's message, calls the first package's handler
/// (so every use case, the scope of a run and the watch cap are the same
/// code), and lifts the answer back (`daemon_proto::Lifting`).
pub type ServedV2 = daemon_proto::Lifting<Served>;

/// `served` as the second package's service: a request that did not read is
/// malformed, an answer that did not lift the daemon's own failure.
fn lifting(served: Served) -> ServedV2 {
    daemon_proto::Lifting::new(
        served,
        |lifted| infrastructure(Infrastructure::Malformed, lifted.to_string()),
        |lifted| infrastructure(Infrastructure::Failed, lifted.to_string()),
    )
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

/// `body`, a watch's pump (what feeds its stream from a tail the store's
/// read models are held through), on a task of its own, registered with
/// `holders`: it ends when `body` does or when the daemon's exit ends the
/// holders, and what `body` held is let go before its place and its
/// registration are, so the exit that waits for the registration closes the
/// store with nothing of the watch's left.
fn pump(
    holders: &daemon_api::Holders,
    place: tokio::sync::OwnedSemaphorePermit,
    body: impl Future<Output = ()> + Send + 'static,
) {
    let held = holders.hold();
    let holders = holders.clone();
    tokio::spawn(async move {
        let mut body = Box::pin(body);
        tokio::select! {
            () = &mut body => {}
            () = holders.ended() => {}
        }
        drop(body);
        drop(place);
        drop(held);
    });
}
