//! The runners' door: one local server, loopback only, a certificate of its own made at each start. Every call is judged once by
//! local-serve's gate, which asks the keys of the runs ([`RunKeys`]); angzarr's services are added beside ctxloom's own and ask the
//! same keys.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{Commands, Gate, Served};
use angzarr_coordinator_grpc::{Arrival, DeclareArrival, Edge, Queries};
use local_record::PublicCert;
use local_serve::{Limits, LocalServer, ServerBuilder};
use local_tls::CertNames;
use runner_wire::DaemonAnswers;

use crate::attach::Attached;
use crate::error::RunnerDoorError;
use crate::gate::RunVerifier;
use crate::keys::RunKeys;
use crate::service::questions;

/// How long the door's certificate holds. The daemon makes a new one at each start. [inferred]
pub const CERT_LIFETIME: Duration = Duration::from_secs(366 * 24 * 60 * 60);

/// A door being made: what the daemon adds to it beside ctxloom's questions.
pub struct DoorBuilder {
    server: ServerBuilder,
    cert: PublicCert,
}

/// angzarr's coordinator edge as services of this door: commands and facts, and reads. Each is declared to come from loopback,
/// which this door is, and nothing else: a service not declared answers every call as one from the network.
pub fn angzarr_services<C, R, G>(builder: DoorBuilder, edge: Edge<C, R, G>) -> DoorBuilder
where
    C: Commands + Served + 'static,
    R: Queries + 'static,
    G: Gate + 'static,
{
    use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::CommandHandlerCoordinatorServiceServer;
    use angzarr_embedded::angzarr_proto_transport_distributed::v1::event_query_service_server::EventQueryServiceServer;
    let commands = DeclareArrival::new(
        CommandHandlerCoordinatorServiceServer::new(edge.clone())
            .max_decoding_message_size(crate::MAX_MESSAGE)
            .max_encoding_message_size(crate::MAX_MESSAGE),
        Arrival::Loopback,
    );
    let reads = DeclareArrival::new(
        EventQueryServiceServer::new(edge)
            .max_decoding_message_size(crate::MAX_MESSAGE)
            .max_encoding_message_size(crate::MAX_MESSAGE),
        Arrival::Loopback,
    );
    DoorBuilder {
        server: builder.server.add_service(commands).add_service(reads),
        cert: builder.cert,
    }
}

/// The daemon's projectors as one service of this door, each a handler of its own: the runners' coordinators run a projector for each
/// name, whose handler is the daemon, over plain calls of the runner's (`ProjectorService.Project`, angzarr's own). The request names no
/// projector, so each call carries its name in the header [`runner_wire::PROJECTOR_HEADER`] and is routed by it; a name that is not
/// here, or none, is refused with [`RunnerDoorError::UnknownProjector`]. Each name has its own position, kept by the runner.
pub fn projector_service(
    builder: DoorBuilder,
    handlers: Vec<(
        String,
        Arc<dyn angzarr_embedded::angzarr_router::cpb::ProjectorService>,
    )>,
) -> DoorBuilder {
    use angzarr_embedded::angzarr_router::cpb::{projector_service_grpc, projector_service_server};
    let routed = crate::projectors::Routed::new(
        handlers
            .into_iter()
            .map(|(name, handler)| {
                let served: Arc<dyn projector_service_server::ProjectorService> =
                    Arc::new(projector_service_grpc::Server(handler));
                (name, served)
            })
            .collect(),
    );
    let served = projector_service_server::ProjectorServiceServer::new(routed)
        .max_decoding_message_size(crate::MAX_MESSAGE)
        .max_encoding_message_size(crate::MAX_MESSAGE);
    DoorBuilder {
        server: builder.server.add_service(served),
        cert: builder.cert,
    }
}

/// The door, serving. Dropping it stops it at once, calls and all.
pub struct RunnersDoor {
    server: LocalServer,
    cert: PublicCert,
    attached: Attached,
}

/// Begins a door on a loopback port the system gives, with a certificate made now, answering ctxloom's questions by `daemon`.
/// `add` puts the services of angzarr beside them.
pub async fn open(
    keys: RunKeys,
    daemon: Arc<dyn DaemonAnswers>,
    now: SystemTime,
    add: impl FnOnce(DoorBuilder) -> DoorBuilder,
) -> Result<RunnersDoor, RunnerDoorError> {
    open_with(Attached::new(), keys, daemon, now, add).await
}

/// As [`open`], with the runners that attach held in `attached`, which the caller made first: the daemon's application is built with
/// the way to the runs ([`crate::ToRuns`]) over the same [`Attached`], and the application is what the door's served record needs, so
/// the door cannot be the one to make it.
pub async fn open_with(
    attached: Attached,
    keys: RunKeys,
    daemon: Arc<dyn DaemonAnswers>,
    now: SystemTime,
    add: impl FnOnce(DoorBuilder) -> DoorBuilder,
) -> Result<RunnersDoor, RunnerDoorError> {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let identity =
        local_tls::mint(&CertNames::dialing(loopback), now, CERT_LIFETIME).map_err(|e| {
            RunnerDoorError::CannotMint {
                ext_err_txt: e.to_string(),
            }
        })?;
    let cert = identity.public().clone();
    let server = LocalServer::builder(SocketAddr::new(loopback, 0), identity, RunVerifier(keys))
        .limits(Limits::default())
        .add_service(questions(daemon, attached.clone()));
    let built = add(DoorBuilder { server, cert });
    let cert = built.cert.clone();
    let server = built
        .server
        .serve()
        .await
        .map_err(|e| RunnerDoorError::CannotServe {
            ext_err_txt: e.to_string(),
        })?;
    Ok(RunnersDoor {
        server,
        cert,
        attached,
    })
}

impl RunnersDoor {
    /// Where the door listens, `https://127.0.0.1:port`.
    pub fn endpoint(&self) -> String {
        format!("https://{}", self.server.local_addr())
    }

    /// The runners that are attached to this door, by worker.
    pub fn attached(&self) -> &Attached {
        &self.attached
    }

    /// The certificate that a runner trusts, and nothing else.
    pub fn cert(&self) -> &PublicCert {
        &self.cert
    }

    /// Stops accepting at once, gives the calls open `grace`, and ends the rest.
    pub async fn stop_within(self, grace: Duration) -> Result<(), RunnerDoorError> {
        self.server
            .stop_within(grace)
            .await
            .map_err(|e| RunnerDoorError::CannotStop {
                ext_err_txt: e.to_string(),
            })
    }
}

impl std::fmt::Debug for RunnersDoor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunnersDoor")
            .field("addr", &self.server.local_addr())
            .finish()
    }
}
