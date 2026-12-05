//! The user daemon's hook listener (owner rulings 2026-11-09, items 7, 9,
//! 16, 17 and 31-33): the daemon serves the standard angzarr
//! `CommandHandlerCoordinatorService.Handle` on TCP, so the hook processes of
//! every engine it hosts or prepares can deliver capture facts. No run
//! serves one of its own any more (slice 4 U7, owner ruling s4-Q3).
//!
//! Nothing here is ctxloom's own ingress service: the wire is angzarr's
//! generic coordinator (`angzarr-coordinator-grpc`'s server on a
//! `Listener::tcp`, port 0, never an unspecified address, the arrival declared
//! from the bind). What is ctxloom's is the admission gate in front of it
//! (the caller's: the user daemon's is [`runs_application::UserGate`], the
//! user bearer) and the command half behind it ([`runs_application::EdgeCommands`]: the kernel).
//! `Handle` is the only operation served: the other operations of the service
//! answer UNIMPLEMENTED, and the query service is not mounted at all (a hook
//! never reads). A request over [`MAX_REQUEST_BYTES`] is refused undecoded.
//!
//! The listener is TLS only (rulings 35-37): the daemon's self-signed
//! certificate ([`TlsIdentity`]) authenticates the SERVER to the child, which
//! pins it as its sole root, and the bearer keeps non-user callers off the
//! socket. There is no mutual TLS and no plaintext: a client that does not
//! speak TLS gets no answer.
//!
//! The listener's limits are [`Limits`]: a request timeout, a cap on the streams
//! of one connection and a TLS handshake timeout, each a named constant with
//! its reason. The rest are angzarr's generic defaults (`Listener::DEFAULT_*`):
//! an HTTP/2 keepalive ping every 60 s answered within 20 s, and a connection
//! closed after an hour plus a 30 s grace (a hook is one short-lived process,
//! one connection). There is no limit on the number of connections or on the
//! calls in flight per connection: angzarr's `Listener` offers neither.
//!
//! A listener spawns its tasks on the runtime that awaits
//! [`HookListener::serve_tcp_gated`] and needs it to be a multi-thread runtime (or
//! its own): the run's engine is waited for in a blocking call, and a
//! current-thread runtime blocked in it would serve nothing.

mod error;

use std::sync::Arc;
use std::time::Duration;

use angzarr_coordinator::{Coordinator, Gate};
use angzarr_coordinator_grpc::{BoundEndpoint, Edge as Served, Listener, Running, Server};
pub use angzarr_coordinator_grpc::{Health, HealthStatus};
use angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::CommandHandlerCoordinatorServiceServer;
use runs_application::{Edge, EdgeCommands};
use tonic::transport::{Identity, ServerTlsConfig};

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{ListenerError, CATALOGS, EN_US};

/// The generated coordinator service over the daemon's edge, as the
/// listener hands it to its `front`.
pub type Coordinated<E, G> = CommandHandlerCoordinatorServiceServer<Served<EdgeCommands<E>, (), G>>;

/// How long the open calls have to finish when the listener is stopped.
pub const STOP_GRACE: Duration = Duration::from_secs(3);

/// The most bytes a request to the hook listener may hold. Past it a request
/// is refused before it is decoded.
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// How long a call may take before it is cut (CANCELLED). The longest call a
/// client makes is a destroy, bounded at half an hour and five seconds by the
/// client; a call held longer than that is held by a handler that will not
/// answer, and keeps its connection, its task and its place in the kernel.
/// A streaming call is timed until its headers, not over its stream.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(40 * 60);

/// How many streams one connection may have open. A client (a command, a hook,
/// the `top` screen) holds a handful at once; angzarr's default of 200 lets
/// one connection hold far more than the daemon serves any client.
pub const MAX_CONCURRENT_STREAMS: u32 = 32;

/// How long a peer has to finish its TLS handshake. The peers are local
/// processes: a handshake takes milliseconds, and the gate runs only after it,
/// so a peer that stalls here is holding a connection open with no
/// credential. angzarr's default is ten seconds.
pub const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// The limits a listener serves with. [`Limits::default`] is the daemon's.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub request_timeout: Duration,
    pub max_concurrent_streams: std::num::NonZeroU32,
    pub tls_handshake_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            request_timeout: REQUEST_TIMEOUT,
            max_concurrent_streams: std::num::NonZeroU32::new(MAX_CONCURRENT_STREAMS)
                .unwrap_or(std::num::NonZeroU32::MIN),
            tls_handshake_timeout: TLS_HANDSHAKE_TIMEOUT,
        }
    }
}

/// What a listener declares of the requests it admits.
pub use angzarr_coordinator::Arrival as Reach;

/// The reach a bind at `ip` declares: loopback for a loopback address, else an IP's.
pub fn reach_of(ip: std::net::IpAddr) -> Reach {
    angzarr_coordinator_grpc::arrival_for_bind(std::net::SocketAddr::new(ip, 0))
}

/// The server's identity: its certificate and its private key, as PEM.
/// The key is a secret: `Debug` withholds it.
#[derive(Clone)]
pub struct TlsIdentity {
    cert_pem: String,
    key_pem: String,
}

impl TlsIdentity {
    /// An identity from the certificate's PEM and the key's PEM.
    pub fn from_pem(cert_pem: impl Into<String>, key_pem: impl Into<String>) -> TlsIdentity {
        TlsIdentity {
            cert_pem: cert_pem.into(),
            key_pem: key_pem.into(),
        }
    }
}

impl std::fmt::Debug for TlsIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TlsIdentity(key redacted)")
    }
}

/// A hook listener that is serving: its socket is bound, and a hook that
/// connects finds it. Dropping it stops it at once; [`HookListener::stop`]
/// stops it gracefully.
pub struct HookListener {
    running: Running,
    endpoint: String,
    addr: std::net::SocketAddr,
    reach: Reach,
}

impl HookListener {
    /// Serve hooks on TCP at `addr` (port 0: the system gives a free one,
    /// [`HookListener::local_addr`] says which), through `edge`, behind
    /// `gate`: the user daemon's listener serves its one principal, the
    /// user ([`runs_application::UserGate`]), this way. An unspecified
    /// address is refused. The listener declares the arrival of its bind:
    /// loopback for a loopback address, otherwise an IP's.
    pub async fn serve_tcp_gated<E, G>(
        edge: Arc<E>,
        gate: G,
        addr: std::net::SocketAddr,
        identity: TlsIdentity,
    ) -> Result<HookListener, ListenerError>
    where
        E: Edge + 'static,
        G: Gate + 'static,
    {
        HookListener::serve_tcp_beside(
            edge,
            gate,
            addr,
            identity,
            |served| served,
            None::<Nothing>,
            None::<Nothing>,
        )
        .await
    }

    /// [`HookListener::serve_tcp_gated`], the coordinator served through
    /// `front` (what stands in front of the generated service: the daemon's
    /// judges every request's offer there, as it does its own service's),
    /// and serving `beside` and `and_beside` too on the same listener (the
    /// user daemon's `Ctxloom` service, slice 2 step 5, and its second
    /// package's): one socket, one certificate, its own admission.
    pub async fn serve_tcp_beside<E, G, F, W, S, T>(
        edge: Arc<E>,
        gate: G,
        addr: std::net::SocketAddr,
        identity: TlsIdentity,
        front: F,
        beside: Option<S>,
        and_beside: Option<T>,
    ) -> Result<HookListener, ListenerError>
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
        T: tonic::codegen::Service<
                tonic::codegen::http::Request<tonic::body::Body>,
                Response = tonic::codegen::http::Response<tonic::body::Body>,
                Error = std::convert::Infallible,
            > + tonic::server::NamedService
            + Clone
            + Send
            + Sync
            + 'static,
        T::Future: Send + 'static,
    {
        HookListener::serve_tcp_limited(
            edge,
            gate,
            addr,
            identity,
            front,
            (beside, and_beside),
            Limits::default(),
        )
        .await
    }

    /// [`HookListener::serve_tcp_beside`] with the listener's [`Limits`]
    /// given (a test's small ones; the daemon's are the default).
    pub async fn serve_tcp_limited<E, G, F, W, S, T>(
        edge: Arc<E>,
        gate: G,
        addr: std::net::SocketAddr,
        identity: TlsIdentity,
        front: F,
        (beside, and_beside): (Option<S>, Option<T>),
        limits: Limits,
    ) -> Result<HookListener, ListenerError>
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
        T: tonic::codegen::Service<
                tonic::codegen::http::Request<tonic::body::Body>,
                Response = tonic::codegen::http::Response<tonic::body::Body>,
                Error = std::convert::Infallible,
            > + tonic::server::NamedService
            + Clone
            + Send
            + Sync
            + 'static,
        T::Future: Send + 'static,
    {
        if addr.ip().is_unspecified() {
            return Err(ListenerError::Unspecified {
                addr: addr.to_string(),
            });
        }
        let coordinator = Coordinator::new(EdgeCommands::new(Arc::clone(&edge)), (), gate);
        let service = front(
            CommandHandlerCoordinatorServiceServer::new(Served::new(Arc::new(coordinator)))
                .max_decoding_message_size(MAX_REQUEST_BYTES),
        );
        let tls = ServerTlsConfig::new()
            .identity(Identity::from_pem(identity.cert_pem, identity.key_pem));
        let listener = Listener::tcp(addr)
            .declare(reach_of(addr.ip()))
            .tls(tls)
            .request_timeout(limits.request_timeout)
            .max_concurrent_streams(limits.max_concurrent_streams)
            .tls_handshake_timeout(limits.tls_handshake_timeout);
        let mut server = Server::builder().add_service(service);
        if let Some(beside) = beside {
            server = server.add_service(beside);
        }
        if let Some(and_beside) = and_beside {
            server = server.add_service(and_beside);
        }
        let running = server
            .listen(listener)
            .bind()
            .await
            .map_err(|cause| ListenerError::bind_addr(addr, &cause))?;
        let (addr, reach) = running
            .bound()
            .endpoints()
            .iter()
            .find_map(|e| match e {
                BoundEndpoint::Tcp { addr, arrival } => Some((*addr, *arrival)),
                BoundEndpoint::Uds { .. } => None,
            })
            .ok_or_else(|| ListenerError::NotBound {
                addr: addr.to_string(),
            })?;
        Ok(HookListener {
            running,
            endpoint: addr.to_string(),
            addr,
            reach,
        })
    }

    /// The address a TCP listener is bound to.
    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.addr
    }

    /// The handle on the listener's `grpc.health.v1` service, for the daemon
    /// to say whether it is really working (SERVING is set once bound).
    pub fn health(&self) -> Health {
        self.running.health()
    }

    /// What the TCP listener declares of its requests.
    pub fn reach(&self) -> Reach {
        self.reach
    }

    /// Stop serving: the calls open get [`STOP_GRACE`] to finish, then every
    /// connection still open is ended (a call still in its handler is cut).
    /// Returns only once every copy of the service, and so of the edge it
    /// serves through, is released (rulings 131, 140): a run closes its
    /// store on this return.
    pub async fn stop(self) -> Result<(), ListenerError> {
        self.stop_within(STOP_GRACE).await
    }

    /// [`HookListener::stop`] with `grace` for the open calls. A client that
    /// holds a connection open never holds the run's end past `grace` (and
    /// the moment the cut connections take to end): angzarr's
    /// `Running::shutdown_within`.
    pub async fn stop_within(self, grace: Duration) -> Result<(), ListenerError> {
        let endpoint = self.endpoint;
        self.running
            .shutdown_within(grace)
            .await
            .map_err(|cause| ListenerError::stop(&endpoint, &cause))
    }
}

/// No service beside the coordinator's.
#[derive(Clone)]
enum Nothing {}

impl tonic::server::NamedService for Nothing {
    const NAME: &'static str = "";
}

impl tonic::codegen::Service<tonic::codegen::http::Request<tonic::body::Body>> for Nothing {
    type Response = tonic::codegen::http::Response<tonic::body::Body>;
    type Error = std::convert::Infallible;
    type Future = std::future::Ready<Result<Self::Response, Self::Error>>;

    fn poll_ready(
        &mut self,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        match *self {}
    }

    fn call(&mut self, _: tonic::codegen::http::Request<tonic::body::Body>) -> Self::Future {
        match *self {}
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
