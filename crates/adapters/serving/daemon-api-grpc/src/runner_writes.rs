//! A runner's writes (design 3.1, owner ruling 2026-12-10): `Record` a fact
//! and `Send` a command, each a ctxloom domain message on the runner
//! protocol's own wire. The runner never speaks the event store's wire;
//! [`CoordinatedWrites`] is the one place the two meet. It admits each write
//! by the runner gate ([`RunGate`]: the attach key, the session's allowlist,
//! the streams it owns, the daemon's stamp of the evidence) and hands it to
//! the kernel as today's coordinator takes a book, answering as the store's
//! `Record` and `Handle` verbs do: accepted (applied or duplicate), or for a
//! command a typed refusal in an OK answer. When the store's verbs change,
//! only this adapter does.

use std::sync::Arc;

use angzarr_coordinator::angzarr_coordinator_base::{Answered, Coded, Refusal as _};
use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_coordinator::angzarr_proto::v1::{
    command_page, Command, CommandBook, CommandPage, Cover, DeliveryOutcome, Fact, FactOrigin, Uuid,
};
use angzarr_coordinator::{Arrival, Credential, Unauthenticated};
use angzarr_coordinator_grpc::{status, status_of};
use coded_diagnostic::Diagnostic;
use daemon_api::{IdMalformed, Infrastructure, StreamMissing, WriteEmpty};
use daemon_proto::google::protobuf::Any;
use daemon_proto::runner::{
    send_response, Accepted, OwnStream, RecordRequest, RecordResponse, Refusal, SendRequest,
    SendResponse, WriteDelivery,
};
use run_ports::Edge;
use runs_application::{ActingFor, DenialClass, Denied, EdgeCommands, Holder, HolderGate, Runner};
use tonic::Status;

/// What the runner service writes through: one fact or one command of the
/// holder `credential` presents. `acting_for` is the run a station names in
/// the request's metadata ([`runs_application::ACTING_FOR_METADATA`]), never
/// read from its body.
pub trait RunnerWrites: Send + Sync {
    fn record<'a>(
        &'a self,
        credential: &'a Credential,
        acting_for: Option<&'a str>,
        request: RecordRequest,
    ) -> BoxFuture<'a, Result<RecordResponse, Status>>;

    fn send<'a>(
        &'a self,
        credential: &'a Credential,
        acting_for: Option<&'a str>,
        request: SendRequest,
    ) -> BoxFuture<'a, Result<SendResponse, Status>>;
}

/// [`RunnerWrites`] through today's coordinator over the kernel's edge,
/// behind the holder gate.
pub struct CoordinatedWrites<E: Edge> {
    edge: Arc<E>,
    /// The gate every request is admitted by, and asked why a library write
    /// was refused.
    gate: HolderGate,
}

impl<E: Edge + 'static> CoordinatedWrites<E> {
    pub fn new(edge: Arc<E>, gate: HolderGate) -> CoordinatedWrites<E> {
        CoordinatedWrites { edge, gate }
    }

    /// The coordinator for one request, admitting by the holder gate for the
    /// run `acting_for` names, if any.
    fn coordinator(
        &self,
        acting_for: Option<&str>,
    ) -> angzarr_coordinator::Coordinator<EdgeCommands<E>, (), ActingFor> {
        angzarr_coordinator::Coordinator::new(
            EdgeCommands::new(Arc::clone(&self.edge)),
            (),
            self.gate.acting(acting_for.map(str::to_string)),
        )
    }
}

impl<E: Edge + 'static> RunnerWrites for CoordinatedWrites<E> {
    fn record<'a>(
        &'a self,
        credential: &'a Credential,
        acting_for: Option<&'a str>,
        request: RecordRequest,
    ) -> BoxFuture<'a, Result<RecordResponse, Status>> {
        Box::pin(async move {
            let coordinator = self.coordinator(acting_for);
            let session = opened(&coordinator, credential).await?;
            let runner = runner_of(session.principal().identity())?;
            let cover = match request.stream() {
                OwnStream::Run => runner.identity().run_cover(),
                OwnStream::Session => runner.identity().session_cover(),
                OwnStream::Tree => tree_cover(runner, &request.tree)?,
                OwnStream::Unspecified => {
                    return Err(malformed(&StreamMissing {
                        run: runner.run_id(),
                    }))
                }
            };
            let fact = request.fact.ok_or_else(|| {
                malformed(&WriteEmpty {
                    run: runner.run_id(),
                })
            })?;
            let book = book(
                cover,
                None,
                command_page::Body::Fact(Fact {
                    payload: Some(packed(fact)),
                    origin: Some(FactOrigin {
                        external_id: request.fact_id,
                        description: String::new(),
                    }),
                }),
            );
            if let Some(denied) = self.gate.refusal(session.principal().identity(), &book) {
                return Err(denied_status(&denied));
            }
            let answered = session.handle(book).await.map_err(|f| status_of(&f))?;
            Ok(RecordResponse {
                accepted: Some(accepted(&answered)),
            })
        })
    }

    fn send<'a>(
        &'a self,
        credential: &'a Credential,
        acting_for: Option<&'a str>,
        request: SendRequest,
    ) -> BoxFuture<'a, Result<SendResponse, Status>> {
        Box::pin(async move {
            let coordinator = self.coordinator(acting_for);
            let session = opened(&coordinator, credential).await?;
            let runner = runner_of(session.principal().identity())?;
            let cover = match (request.session.as_str(), request.tree.as_str()) {
                ("", "") => runner.identity().session_cover(),
                ("", tree) => tree_cover(runner, tree)?,
                (named, "") => Cover {
                    domain: sessions::SESSION_DOMAIN.to_string(),
                    root: Some(uuid_of(runner, "session", named)?),
                    edition: None,
                },
                // A command is for one stream.
                (_, _) => {
                    return Err(malformed(&IdMalformed {
                        run: runner.run_id(),
                        field: "tree".to_string(),
                        value: request.tree.clone(),
                    }))
                }
            };
            let command_id = match request.command_id.as_str() {
                "" => None,
                id => Some(uuid_of(runner, "command_id", id)?),
            };
            let command = request.command.ok_or_else(|| {
                malformed(&WriteEmpty {
                    run: runner.run_id(),
                })
            })?;
            let book = book(
                cover,
                command_id,
                command_page::Body::Command(Command {
                    payload: Some(packed(command)),
                    handling: None,
                }),
            );
            // A library command outside the footprint is refused with the
            // refusal's own stable code and class, ahead of the
            // coordinator's blank "unknown domain".
            if let Some(denied) = self.gate.refusal(session.principal().identity(), &book) {
                return Err(denied_status(&denied));
            }
            // A failure that carries a typed refusal is the session's
            // decision; any other is the write not being made.
            let answer = match session.handle(book).await {
                Ok(answered) => send_response::Answer::Accepted(accepted(&answered)),
                Err(failure) => match failure.coded().refusal {
                    Some(refusal) => send_response::Answer::Refused(Refusal {
                        refusal: Some(unpacked(refusal)),
                    }),
                    None => return Err(status_of(&failure)),
                },
            };
            Ok(SendResponse {
                answer: Some(answer),
            })
        })
    }
}

/// The coordinator's session of the holder `credential` admits.
async fn opened<'c, E: Edge + 'static>(
    coordinator: &'c angzarr_coordinator::Coordinator<EdgeCommands<E>, (), ActingFor>,
    credential: &Credential,
) -> Result<angzarr_coordinator::Session<'c, EdgeCommands<E>, (), ActingFor>, Status> {
    coordinator
        .open(Arrival::Loopback, Some(credential))
        .await
        .map_err(|_| status_of(&Unauthenticated.coded()))
}

/// The run a write is made as: the run itself, or the run a station acts for.
/// A station that names no run writes nothing here.
fn runner_of(holder: &Holder) -> Result<&Runner, Status> {
    match holder {
        Holder::Run(runner) | Holder::Acting { runner, .. } => Ok(runner),
        Holder::Site(_) => Err(status_of(&Unauthenticated.coded())),
    }
}

/// The library stream of the tree `name`, which must be named.
fn tree_cover(runner: &Runner, name: &str) -> Result<Cover, Status> {
    if name.is_empty() {
        return Err(malformed(&StreamMissing {
            run: runner.run_id(),
        }));
    }
    Ok(Cover {
        domain: library_tree::LIBRARY_DOMAIN.to_string(),
        root: Some(library_tree::tree_root(name)),
        edition: None,
    })
}

/// A refused library write as the status it answers: invalid argument, as
/// the coordinator's unknown-domain refusal it replaces, the refusal's stable
/// code as the `ErrorInfo`'s reason and its args, rendered as text, as the
/// metadata, with the `class` a runner acts on (`ask`, `replan` or `never`).
pub(crate) fn denied_status(denied: &Denied) -> Status {
    let class = match denied.class() {
        DenialClass::Ask => "ask",
        DenialClass::Replan => "replan",
        DenialClass::Never => "never",
    };
    let args = run_control::client::flat_args(denied)
        .into_iter()
        .map(|arg| (arg.name, arg.value))
        .chain([("class".to_string(), class.to_string())]);
    status(&Coded::new(
        Infrastructure::Malformed.code(),
        denied.code(),
        args,
    ))
}

/// The book of one page, `body`, for the stream `cover`.
fn book(cover: Cover, command_id: Option<Uuid>, body: command_page::Body) -> CommandBook {
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            command_id,
            correlation_id: None,
            body: Some(body),
        }),
    }
}

/// The runner protocol's `Any` as the store's.
fn packed(any: Any) -> prost_types::Any {
    prost_types::Any {
        type_url: any.type_url,
        value: any.value,
    }
}

/// The store's `Any` as the runner protocol's.
fn unpacked(any: prost_types::Any) -> Any {
    Any {
        type_url: any.type_url,
        value: any.value,
    }
}

fn accepted(answered: &Answered) -> Accepted {
    let delivery = match answered.delivery {
        DeliveryOutcome::Applied => WriteDelivery::Applied,
        DeliveryOutcome::Duplicate => WriteDelivery::Duplicate,
        DeliveryOutcome::Unspecified => WriteDelivery::Unspecified,
    };
    Accepted {
        delivery: delivery.into(),
    }
}

/// `text`, the request's `field`, as a store id; malformed when it is not
/// UUID text.
fn uuid_of(runner: &Runner, field: &str, text: &str) -> Result<Uuid, Status> {
    uuid::Uuid::parse_str(text)
        .map(|id| Uuid {
            value: id.as_bytes().to_vec().into(),
        })
        .map_err(|_| {
            malformed(&IdMalformed {
                run: runner.run_id(),
                field: field.to_string(),
                value: text.to_string(),
            })
        })
}

/// A write the runner protocol cannot carry: refused as an invalid argument
/// under its code.
fn malformed(diagnostic: &dyn Diagnostic) -> Status {
    crate::infrastructure(Infrastructure::Malformed, diagnostic.code())
}

#[cfg(test)]
#[path = "runner_writes.test.rs"]
mod tests;
