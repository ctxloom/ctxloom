//! The [`FactSink`] a hook process delivers through: a gRPC client of the run
//! process's `CommandHandlerCoordinatorService.Handle` over TCP
//! (`CTXLOOM_ENDPOINT`, a URL), the bearer (`CTXLOOM_BEARER`) in the `authorization`
//! metadata (owner rulings 2026-11-08 item 9, 2026-11-09 items 16 and 17).
//!
//! The endpoint is `https://` only (rulings 35-37): TLS authenticates the
//! SERVER, the run's self-signed certificate (`CTXLOOM_TLS_CERT`, public) is
//! the channel's sole root, and the bearer authenticates the child. A
//! plaintext endpoint is never dialed and nothing is sent (`Unavailable`, so
//! the hook says it did not record, never a silent refusal); a listener that does not
//! speak TLS, or whose certificate is not the pinned one, expired, or does not
//! name the host dialed, is unavailable, never retried in the clear.
//!
//! `deliver` is synchronous, so the sink owns a small current-thread runtime
//! (on a thread of its own, so it may be called from inside another runtime)
//! and blocks on the call. The deadline `within` bounds the WHOLE call, the
//! connect included: a dead or stuck listener costs a hook at most its budget
//! and the hook fails open.
//!
//! How the outcome maps to a [`Delivery`]:
//!
//! | outcome                                                | delivery      |
//! |--------------------------------------------------------|---------------|
//! | `CommandResult` APPLIED                                | `Applied`     |
//! | `CommandResult` DUPLICATE (an answer, not an error)    | `Duplicate`   |
//! | `CommandResult` with no outcome                        | `Refused`     |
//! | INTERNAL `ANGZARR_REASON_FACT_DEAD_LETTERED`           | `Parked`      |
//! | DEADLINE_EXCEEDED, or the deadline passing             | `TimedOut`    |
//! | connect or transport failure, UNAVAILABLE, ABORTED, RESOURCE_EXHAUSTED, UNKNOWN, INTERNAL, DATA_LOSS | `Unavailable` |
//! | a plaintext (`http://`) endpoint, never dialed           | `Unavailable` |
//! | a failed precondition `ClientRevisionNewer` (a daemon older than this client, whose fact stays held for one that serves it) | `Unavailable` |
//! | a failed precondition `ClientRevisionUnliftable`, `ClientRevisionUnoffered` (a fact this daemon cannot take, now or ever) | `Refused`, saying what the daemon accepts |
//! | any other status (unauthenticated, permission denied, not found, ...) | `Refused` |
//!
//! Each status is read back through `run_ports::Infrastructure`, the
//! infrastructure tree's one root, which names them; the sink names none.
//!
//! The bearer is a secret: the sink's `Debug` withholds it, and every detail
//! it produces has the bearer's text scrubbed out.
//!
//! [`health`] is the liveness and readiness of a listener (T16): the standard
//! `grpc.health.v1.Health` Check (tonic-health's messages and client, at
//! the version the lock holds for angzarr's server), over the same pinned
//! certificate, presenting no bearer (angzarr's server answers it outside
//! its gate). A listener
//! whose certificate is not the pinned one never hears a call, so a stale
//! port another process took is never handed anything.

use std::fmt;
use std::time::Duration;

use angzarr_embedded::v1::{CommandBook, DeliveryOutcome};
use angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use angzarr_proto_transport_distributed::v1::CommandResult;
use daemon_proto::{v1, Packages};
use prost::{Message, Name};
use run_ports::{parse_endpoint, Bearer, Delivery, FactSink, Infrastructure, PublicCert};
use tonic::metadata::MetadataValue;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Endpoint};
use tonic::{Code, Request, Status};
use tonic_health::pb::health_check_response::ServingStatus;
use tonic_health::pb::health_client::HealthClient;
use tonic_health::pb::HealthCheckRequest;

/// `google.rpc.Status`, the message a status's details travel in.
#[derive(Clone, PartialEq, Message)]
struct RpcStatus {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(string, tag = "2")]
    message: String,
    #[prost(message, repeated, tag = "3")]
    details: Vec<prost_types::Any>,
}

/// `google.rpc.ErrorInfo`: the reason is the key a refusal is answered under.
#[derive(Clone, PartialEq, Message)]
struct ErrorInfo {
    #[prost(string, tag = "1")]
    reason: String,
}

/// Why a call did not answer.
enum Failed {
    /// No connection, or a broken one: said as text.
    Transport(String),
    /// The listener answered with a status.
    Status(Status),
}

/// The sink: where the run's listener is, and the credential it is given.
pub struct GrpcSink {
    endpoint: String,
    bearer: Bearer,
    cert: PublicCert,
    /// The packages every delivery offers in its `ctxloom-api` header: the
    /// daemon judges each call by it.
    offer: Packages,
}

impl GrpcSink {
    /// A sink delivering to the listener at the URL `endpoint`
    /// (`https://<host>:<port>`), authenticated by `bearer`, pinning `cert`,
    /// every delivery offering `offer`.
    pub fn new(
        endpoint: impl Into<String>,
        bearer: Bearer,
        cert: PublicCert,
        offer: Packages,
    ) -> GrpcSink {
        GrpcSink {
            endpoint: endpoint.into(),
            bearer,
            cert,
            offer,
        }
    }

    async fn call(
        &self,
        book: CommandBook,
        offer: Option<&Packages>,
    ) -> Result<CommandResult, Failed> {
        let channel = connect(&self.endpoint, &self.cert).await?;
        let mut request = Request::new(book);
        let mut value = MetadataValue::try_from(format!("Bearer {}", self.bearer.expose()))
            .map_err(|_| Failed::Transport("the bearer is not valid header text".to_string()))?;
        value.set_sensitive(true);
        request.metadata_mut().insert("authorization", value);
        let offered = MetadataValue::try_from(offer.unwrap_or(&self.offer).text())
            .map_err(|_| Failed::Transport("the offer is not valid header text".to_string()))?;
        request
            .metadata_mut()
            .insert(daemon_proto::API_METADATA, offered);
        CommandHandlerCoordinatorServiceClient::new(channel)
            .handle(request)
            .await
            .map(tonic::Response::into_inner)
            .map_err(Failed::Status)
    }

    fn scrub(&self, text: String) -> String {
        match self.bearer.expose() {
            "" => text,
            secret => text.replace(secret, "<redacted>"),
        }
    }

    fn block_on(&self, book: CommandBook, offer: Option<&Packages>, within: Duration) -> Delivery {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .enable_io()
            .build()
        {
            Ok(runtime) => runtime,
            Err(e) => {
                return Delivery::Unavailable {
                    detail: self.scrub(format!("no runtime to deliver on: {e}")),
                }
            }
        };
        runtime.block_on(async {
            match tokio::time::timeout(within, self.call(book, offer)).await {
                Err(_) => Delivery::TimedOut,
                Ok(Ok(result)) => delivery_of_result(&result),
                Ok(Err(Failed::Status(status))) => self.delivery_of_status(&status),
                Ok(Err(Failed::Transport(text))) => Delivery::Unavailable {
                    detail: self.scrub(text),
                },
            }
        })
    }

    fn delivery_of_status(&self, status: &Status) -> Delivery {
        if let Some(revision) = revision_of(status) {
            return match revision {
                Delivery::Unavailable { detail } => Delivery::Unavailable {
                    detail: self.scrub(detail),
                },
                Delivery::Refused { detail } => Delivery::Refused {
                    detail: self.scrub(detail),
                },
                other => other,
            };
        }
        let reason = reason_of(status);
        match delivery_of_code(status.code(), status.message(), &reason) {
            Delivery::Unavailable { detail } => Delivery::Unavailable {
                detail: self.scrub(detail),
            },
            Delivery::Refused { detail } => Delivery::Refused {
                detail: self.scrub(detail),
            },
            other => other,
        }
    }
}

impl fmt::Debug for GrpcSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GrpcSink")
            .field("endpoint", &self.endpoint)
            .field("bearer", &self.bearer)
            .field("cert", &self.cert)
            .finish()
    }
}

impl FactSink for GrpcSink {
    fn deliver(&self, book: CommandBook, offer: Option<&Packages>, within: Duration) -> Delivery {
        // A thread of its own: this may be called from inside another
        // runtime's thread, which cannot block on one.
        std::thread::scope(|scope| {
            match scope
                .spawn(move || self.block_on(book, offer, within))
                .join()
            {
                Ok(delivery) => delivery,
                Err(_) => Delivery::Unavailable {
                    detail: "the delivery panicked".to_string(),
                },
            }
        })
    }
}

/// A channel to the listener at the URL `endpoint`, over TLS pinning `cert`.
async fn connect(endpoint: &str, cert: &PublicCert) -> Result<Channel, Failed> {
    let dial = parse_endpoint(endpoint)
        .map_err(|e| Failed::Transport(format!("the endpoint is not usable: {e}")))?;
    Endpoint::from_shared(dial.url())
        .map_err(|e| Failed::Transport(format!("the endpoint is not usable: {e}")))?
        .tls_config(tls_for(&dial.host, cert))
        .map_err(|e| Failed::Transport(format!("the certificate is not usable: {}", chain(&e))))?
        .connect()
        .await
        .map_err(|e| Failed::Transport(format!("cannot reach the listener: {}", chain(&e))))
}

/// The health check's answer over `channel` for `service` (the empty name is
/// the server's overall status).
async fn check(channel: Channel, service: &str) -> Result<ServingStatus, Failed> {
    HealthClient::new(channel)
        .check(Request::new(HealthCheckRequest {
            service: service.to_string(),
        }))
        .await
        .map(|response| response.into_inner().status())
        .map_err(Failed::Status)
}

/// The channel's TLS: `cert` is the ONLY root (no system roots, no webpki
/// roots), and the server's name is the URL's host (an IP literal or a runtime's
/// host alias), which the certificate must name.
fn tls_for(host: &str, cert: &PublicCert) -> ClientTlsConfig {
    ClientTlsConfig::new()
        .ca_certificate(Certificate::from_pem(cert.to_pem()))
        .domain_name(host)
}

/// What a `CommandResult` means to its sender.
fn delivery_of_result(result: &CommandResult) -> Delivery {
    match DeliveryOutcome::try_from(result.delivery) {
        Ok(DeliveryOutcome::Applied) => Delivery::Applied,
        Ok(DeliveryOutcome::Duplicate) => Delivery::Duplicate,
        _ => Delivery::Refused {
            detail: "the listener gave no delivery outcome".to_string(),
        },
    }
}

/// What a failed call's status means to its sender: the infrastructure
/// error it names, read back through the tree's one root
/// ([`Infrastructure::read`], its key the message or the reason), as a
/// delivery; anything else (a business refusal's status) is refused.
fn delivery_of_code(code: Code, message: &str, reason: &str) -> Delivery {
    let detail = format!("{code:?}: {message}");
    match Infrastructure::read(code as i32, &[message, reason]) {
        Some(Infrastructure::TimedOut) => Delivery::TimedOut,
        Some(Infrastructure::Parked) => Delivery::Parked,
        // The daemon has no record of the fact's session (s4-Q14, H3).
        Some(Infrastructure::SessionUnknown) => Delivery::NoSuchSession,
        Some(
            Infrastructure::Unavailable
            | Infrastructure::Conflict
            | Infrastructure::Exhausted
            | Infrastructure::Unknown
            | Infrastructure::Failed
            | Infrastructure::DataLoss,
        ) => Delivery::Unavailable { detail },
        // A host precondition unmet (the daemon's diagnosed failure) does
        // not heal on a resend: refused, as a request that cannot be read.
        Some(
            Infrastructure::Malformed
            | Infrastructure::Unimplemented
            | Infrastructure::Unauthenticated
            | Infrastructure::Denied
            | Infrastructure::Unmet,
        )
        | None => Delivery::Refused { detail },
    }
}

/// What a daemon's refusal of this client's offer means to a fact: held for
/// a daemon that serves it when the daemon is OLDER than the client
/// (`ClientRevisionNewer`), set aside when this client is too old, or offers
/// nothing, for it ever to be taken (`ClientRevisionUnliftable`,
/// `ClientRevisionUnoffered`); each says what the daemon accepts. None for
/// any other status.
fn revision_of(status: &Status) -> Option<Delivery> {
    let rpc = RpcStatus::decode(status.details()).ok()?;
    rpc.details.iter().find_map(|any| {
        let name = any.type_url.rsplit('/').next()?;
        let value = any.value.as_slice();
        if name == v1::ClientRevisionNewer::full_name() {
            let refused = v1::ClientRevisionNewer::decode(value).ok()?;
            Some(Delivery::Unavailable {
                detail: format!(
                    "the daemon is older than this client: it accepts {} (this client offers {}, newer than {})",
                    daemon_proto::accepts_text(&refused.accepts),
                    refused.package,
                    refused.current,
                ),
            })
        } else if name == v1::ClientRevisionUnliftable::full_name() {
            let refused = v1::ClientRevisionUnliftable::decode(value).ok()?;
            Some(Delivery::Refused {
                detail: format!(
                    "the daemon cannot take this client's {}, below its floor {}: it accepts {}",
                    refused.package,
                    refused.floor,
                    daemon_proto::accepts_text(&refused.accepts),
                ),
            })
        } else if name == v1::ClientRevisionUnoffered::full_name() {
            let refused = v1::ClientRevisionUnoffered::decode(value).ok()?;
            Some(Delivery::Refused {
                detail: format!(
                    "the daemon was offered no packages ({:?}): it accepts {}",
                    refused.offered,
                    daemon_proto::accepts_text(&refused.accepts),
                ),
            })
        } else {
            None
        }
    })
}

/// The reason key a status carries in its `google.rpc.ErrorInfo` detail.
fn reason_of(status: &Status) -> String {
    RpcStatus::decode(status.details())
        .ok()
        .and_then(|rpc| {
            rpc.details
                .iter()
                .find_map(|any| ErrorInfo::decode(any.value.as_slice()).ok())
        })
        .map(|info| info.reason)
        .unwrap_or_default()
}

/// An error with its sources, as one line.
fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// What a daemon's health says: its liveness (the standard health service
/// named `""`) and its readiness (the service the caller names).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// Nothing answered: no connection, another certificate, no health
    /// service, or the deadline passing.
    Down,
    /// It answers and its liveness is NOT_SERVING: a loop stalled, or a
    /// shutdown begun. It may recover, or go.
    Stalled,
    /// It lives and its readiness is NOT_SERVING: it is starting (its read
    /// models replaying) and will serve.
    Warming,
    /// It lives and is ready.
    Ready,
}

impl Health {
    /// Whether a daemon answered liveness SERVING: warming or ready.
    pub fn is_alive(self) -> bool {
        matches!(self, Health::Warming | Health::Ready)
    }
}

/// The health of the listener at the URL `endpoint` within `within`, over TLS
/// pinning `cert` as its sole root: liveness, the standard `""` check, then
/// readiness, the check of the health service `readiness` (the daemon API's
/// generated service name, which the caller knows and this adapter does not).
/// No bearer is presented.
///
/// A daemon that registers no readiness service answers the check of it as
/// an unknown service, a status the infrastructure tree names no error for
/// ([`Infrastructure::read`]): with liveness serving it is [`Health::Ready`],
/// ready once it is bound. [`Health::Warming`] is a readiness service that
/// answers NOT_SERVING. A status the tree does name (nobody there, a
/// failure) is [`Health::Down`].
pub fn health(endpoint: &str, cert: &PublicCert, within: Duration, readiness: &str) -> Health {
    // A thread of its own, as a delivery's: the caller may be inside a
    // runtime's thread, which cannot block on another.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .enable_io()
                    .build()
                else {
                    return Health::Down;
                };
                runtime.block_on(async {
                    tokio::time::timeout(within, async {
                        let Ok(channel) = connect(endpoint, cert).await else {
                            return Health::Down;
                        };
                        match check(channel.clone(), "").await {
                            Ok(ServingStatus::Serving) => {}
                            Ok(ServingStatus::NotServing) => return Health::Stalled,
                            Ok(_) | Err(_) => return Health::Down,
                        }
                        match check(channel, readiness).await {
                            Ok(ServingStatus::Serving) => Health::Ready,
                            Ok(_) => Health::Warming,
                            Err(Failed::Status(status))
                                if Infrastructure::read(status.code() as i32, &[]).is_none() =>
                            {
                                Health::Ready
                            }
                            Err(_) => Health::Down,
                        }
                    })
                    .await
                    .unwrap_or(Health::Down)
                })
            })
            .join()
            .unwrap_or(Health::Down)
    })
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
