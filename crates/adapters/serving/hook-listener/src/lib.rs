//! The user daemon's hook listener (owner rulings 2026-11-09, items 7, 9,
//! 16, 17 and 31-33): the daemon serves the standard angzarr
//! `CommandHandlerCoordinatorService.Handle` on TCP, so the hook processes of
//! every engine it hosts or prepares can deliver capture facts. No run
//! serves one of its own any more (slice 4 U7, owner ruling s4-Q3).
//!
//! The listener is `local-serve`'s: loopback only, TLS only with the daemon's
//! self-signed identity pinned by the client as its sole root, one bearer in
//! front of every service, the standard health service, and the stop that
//! returns only once every copy of the services is released. What is
//! ctxloom's is what rides on it: the wire is angzarr's generic coordinator
//! (`angzarr-coordinator-grpc`'s service), behind ctxloom's admission gate
//! (the caller's: the user daemon's is [`runs_application::UserGate`], the
//! user bearer) and the command half behind it
//! ([`runs_application::EdgeCommands`]: the kernel). `Handle` is the only
//! operation served: the other operations of the service answer
//! UNIMPLEMENTED, and the query service is not mounted at all (a hook never
//! reads). A request over [`MAX_REQUEST_BYTES`] is refused undecoded.
//!
//! A listener that only loopback reaches declares [`Arrival::Loopback`] of
//! every request it serves ([`Arrived`]): angzarr's own listener made that
//! declaration, and the gate in front of each service reads it.
//!
//! A listener spawns its tasks on the runtime that awaits
//! [`HookListener::serve_tcp_beside`] and needs it to be a multi-thread
//! runtime (or its own): the run's engine is waited for in a blocking call,
//! and a current-thread runtime blocked in it would serve nothing.

mod arrived;
mod bearers;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use angzarr_coordinator::{Coordinator, Gate};
use angzarr_coordinator_grpc::Edge as Served;
use angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::CommandHandlerCoordinatorServiceServer;
use bearer_token::TokenDigest;
use runs_application::{Edge, EdgeCommands};

pub use angzarr_coordinator::Arrival;
pub use arrived::Arrived;
pub use bearers::DaemonBearers;
use local_serve::{BearerVerifier, DigestVerifier, Limits, LocalServer};
pub use local_serve::{HealthReporter, ServeError, ServingStatus, TlsIdentity};

/// The generated coordinator service over the daemon's edge, as the
/// listener hands it to its `front`.
pub type Coordinated<E, G> = CommandHandlerCoordinatorServiceServer<Served<EdgeCommands<E>, (), G>>;

/// The most bytes a request to the hook listener may hold. Past it a request
/// is refused before it is decoded.
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// How long a call may take before it is cut (CANCELLED). The longest call a
/// client makes is a destroy, bounded at half an hour and five seconds by the
/// client; a call held longer than that is held by a handler that will not
/// answer, and keeps its connection, its task and its place in the kernel.
/// A streaming call is timed until its headers, not over its stream. It is
/// longer than `local-serve`'s default, which a daemon's calls outrun.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(40 * 60);

/// A hook listener that is serving: its socket is bound, and a hook that
/// connects finds it. Dropping it stops it at once; [`HookListener::stop`]
/// stops it gracefully.
pub struct HookListener {
    server: LocalServer,
}

impl HookListener {
    /// Serve hooks on TCP at `addr` (port 0: the system gives a free one,
    /// [`HookListener::local_addr`] says which), through `edge`, behind
    /// `gate`: the user daemon's listener serves its one principal, the
    /// user ([`runs_application::UserGate`]), this way. `bearer` is the
    /// digest of the one bearer the transport admits. An address that is not
    /// loopback is refused.
    pub async fn serve_tcp_gated<E, G>(
        edge: Arc<E>,
        gate: G,
        addr: SocketAddr,
        (identity, bearer): (TlsIdentity, TokenDigest),
    ) -> Result<HookListener, ServeError>
    where
        E: Edge + 'static,
        G: Gate + 'static,
    {
        HookListener::serve_tcp_beside(
            edge,
            gate,
            addr,
            (identity, DigestVerifier::new(bearer)),
            |served| served,
            [],
        )
        .await
    }

    /// [`HookListener::serve_tcp_gated`], the coordinator served through
    /// `front` (what stands in front of the generated service: the daemon's
    /// judges every request's offer there, as it does its own service's),
    /// and serving `beside` too on the same listener (the user daemon's
    /// `Ctxloom` services, its runners' service): one socket, one
    /// certificate, the transport admitting what `bearers` judges valid
    /// ([`DaemonBearers`]) and each service gating its own requests.
    pub async fn serve_tcp_beside<E, G, F, W>(
        edge: Arc<E>,
        gate: G,
        addr: SocketAddr,
        (identity, bearers): (TlsIdentity, impl BearerVerifier),
        front: F,
        beside: impl IntoIterator<Item = Beside>,
    ) -> Result<HookListener, ServeError>
    where
        E: Edge + 'static,
        G: Gate + 'static,
        F: FnOnce(Coordinated<E, G>) -> W,
        W: tonic::codegen::Service<
                tonic::codegen::http::Request<tonic::body::Body>,
                Response = tonic::codegen::http::Response<tonic::body::Body>,
                Error = std::convert::Infallible,
            > + tonic::server::NamedService
            + Clone
            + Send
            + Sync
            + 'static,
        W::Future: Send + 'static,
    {
        let service = front(coordinator_service(edge, gate));
        let limits = Limits {
            request_timeout: REQUEST_TIMEOUT,
            ..Limits::default()
        };
        let mut server = LocalServer::builder(addr, identity, bearers)
            .limits(limits)
            .add_service(Arrived::new(service));
        for service in beside {
            server = service.added_to(server);
        }
        Ok(HookListener {
            server: server.serve().await?,
        })
    }

    /// The address a TCP listener is bound to.
    pub fn local_addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    /// The handle on the listener's `grpc.health.v1` service, for the daemon
    /// to say whether it is really working (SERVING is set once bound).
    pub fn health(&self) -> HealthReporter {
        self.server.health()
    }

    /// Stop serving: the calls open get [`local_serve::STOP_GRACE`] to
    /// finish, then every connection still open is ended (a call still in
    /// its handler is cut). Returns only once every copy of the service, and
    /// so of the edge it serves through, is released (rulings 131, 140): a
    /// run closes its store on this return.
    pub async fn stop(self) -> Result<(), ServeError> {
        self.server.stop().await
    }
}

/// The coordinator's `Handle` service over `edge`, every request admitted by
/// `gate`: a tower service of its own, which the listener serves behind its
/// transport's bearer. A runner never reaches it: a runner writes through the
/// runner protocol's own `Record` and `Send`.
pub fn coordinator_service<E, G>(edge: Arc<E>, gate: G) -> Coordinated<E, G>
where
    E: Edge + 'static,
    G: Gate + 'static,
{
    let coordinator = Coordinator::new(EdgeCommands::new(edge), (), gate);
    // The coordinator's tasks run on the daemon's own tokio runtime, which this is called within.
    let spawn = Arc::new(angzarr_embedded_host::TokioSpawn::current());
    let time = Arc::new(angzarr_embedded_host::TokioTime::new());
    CommandHandlerCoordinatorServiceServer::new(Served::new(Arc::new(coordinator), spawn, time))
        .max_decoding_message_size(MAX_REQUEST_BYTES)
}

/// A service the listener serves beside the coordinator.
pub struct Beside(Box<dyn FnOnce(local_serve::ServerBuilder) -> local_serve::ServerBuilder>);

impl Beside {
    /// `service`, served on the listener's one socket.
    pub fn new<S>(service: S) -> Beside
    where
        S: tonic::codegen::Service<
                tonic::codegen::http::Request<tonic::body::Body>,
                Response = tonic::codegen::http::Response<tonic::body::Body>,
                Error = std::convert::Infallible,
            > + tonic::server::NamedService
            + Clone
            + Send
            + Sync
            + 'static,
        S::Future: Send + 'static,
    {
        Beside(Box::new(move |server| {
            server.add_service(Arrived::new(service))
        }))
    }

    fn added_to(self, server: local_serve::ServerBuilder) -> local_serve::ServerBuilder {
        (self.0)(server)
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
