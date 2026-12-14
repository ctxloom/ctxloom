//! The command half the hook listener serves: core's [`Commands`] and
//! [`Served`] over the [`Edge`] port (owner ruling 2026-11-09, item 17). The
//! coordinator's gate has already admitted the book (the user, what she may
//! send, the streams it reaches); what is left is to hand it to the kernel
//! through the edge's exposure seam, as a request from this machine, and to
//! answer what the kernel answers: applied or duplicate, or a failure as its
//! gRPC code and key.
//!
//! `handle`, `handle_sync` and `record` are served (the trait's other operations
//! answer UNIMPLEMENTED by its defaults), and only the session, run,
//! trust and library domains are reachable. `handle_sync` (angzarr's SIMPLE mode, T16) is the kernel's:
//! answered once the projectors it names (the read models registered in the
//! kernel, S32) have projected its events, with what each answered.

use std::sync::Arc;

use angzarr_coordinator::angzarr_coordinator_base::{Answer, Answered, Code, Coded, Refusal};
use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_coordinator::{Commands, Reach, Served, Synced};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::v1::{event_page, CommandBook, Cover, ReferenceBook};
use angzarr_embedded::{Failure, Payload as _, Recovery, Rejected};
use run_ports::{Arrival, Edge, Infrastructure, Unserved};

/// The kernel behind the edge, as the coordinator's command half.
pub struct EdgeCommands<E: Edge> {
    edge: Arc<E>,
}

impl<E: Edge> EdgeCommands<E> {
    pub fn new(edge: Arc<E>) -> EdgeCommands<E> {
        EdgeCommands { edge }
    }

    /// `book` placed: a capture fact a hook addressed to its session (it was
    /// told no incarnation, and held the fact for the daemon to place) is
    /// addressed to the run of the session's latest incarnation. Any other
    /// book, and a capture fact of a session with no incarnation yet, goes as
    /// it is.
    async fn placed(&self, book: ReferenceBook) -> ReferenceBook {
        let Some(session) = book
            .cover
            .as_ref()
            .filter(|cover| cover.aggregate == sessions::SESSION_DOMAIN)
            .and_then(|cover| cover.root.clone())
        else {
            return book;
        };
        let captured = book
            .page
            .as_ref()
            .and_then(|page| page.payload.as_ref())
            .is_some_and(|payload| crate::capture_fact_urls().contains(&payload.type_url));
        if !captured {
            return book;
        }
        let stream = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(session.clone()),
            edition: None,
        };
        let Ok(pages) = self.edge.events(&stream, 0).await else {
            return book;
        };
        let latest = pages
            .iter()
            .filter_map(|page| match &page.body {
                Some(event_page::Body::Event(any)) => sessions::SessionEvent::from_any(any).ok(),
                _ => None,
            })
            .filter_map(|event| match event {
                sessions::SessionEvent::IncarnationOwed(owed) => Some(owed.incarnation),
                _ => None,
            })
            .max();
        let (Some(incarnation), Ok(text)) = (latest, uuid::Uuid::from_slice(&session.value)) else {
            return book;
        };
        ReferenceBook {
            cover: Some(Cover {
                aggregate: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(&text.to_string(), incarnation)),
                edition: None,
            }),
            ..book
        }
    }
}

/// Reach is the session stream's domain, the run stream's and a project's
/// trust's, on this machine: a hook sends its facts to its session, a hosted
/// one-shot's command its stop to its run (U4), the user her trust in a
/// project (step 8 U1), and her answer to an ask, or an engine's withdrawal
/// of one (step 8 U4), and a library tree's operations and observations
/// (step 10a U0); what each caller may send there is its gate's
/// allowlist's to say.
impl<E: Edge> Served for EdgeCommands<E> {
    fn reach(&self, domain: &str) -> Reach {
        let reached = [
            sessions::SESSION_DOMAIN,
            runs::RUN_DOMAIN,
            trust::TRUST_DOMAIN,
            library_tree::LIBRARY_DOMAIN,
        ];
        match reached.contains(&domain) {
            true => Reach::Loopback,
            false => Reach::None,
        }
    }
}

/// How a command failed, as the coordinator answers it: the kernel's own
/// failure, or one of the edge's (a `Coded`).
#[derive(Clone, Debug, PartialEq)]
pub enum EdgeFailure {
    Kernel(Failure<Rejected>),
    Coded(Coded),
}

impl From<Coded> for EdgeFailure {
    fn from(coded: Coded) -> EdgeFailure {
        EdgeFailure::Coded(coded)
    }
}

impl Refusal for EdgeFailure {
    fn coded(&self) -> Coded {
        match self {
            EdgeFailure::Coded(coded) => coded.clone(),
            EdgeFailure::Kernel(failure) => coded_of(failure),
        }
    }
}

/// A kernel failure as its key, args and status: a refusal under its own
/// (the status the domain's refusal declared); a failure the kernel codes under a
/// spec key as that key; a malformed book an invalid-argument status; anything else
/// INTERNAL under its own code. Every status this side names is an
/// infrastructure error's ([`Infrastructure`], the tree's one root).
fn coded_of(failure: &Failure<Rejected>) -> Coded {
    match failure {
        Failure::Rejected(rejected) => coded_of_router(rejected.as_coded()),
        Failure::Kernel(kernel) => match kernel.as_coded() {
            Some(coded) => coded_of_router(coded),
            None => {
                let error = match kernel.recovery() {
                    Recovery::Invalid => Infrastructure::Malformed,
                    _ => Infrastructure::Failed,
                };
                Coded::from_diagnostic(error.code(), failure)
            }
        },
        other => Coded::from_diagnostic(Infrastructure::Failed.code(), other),
    }
}

/// The router's coded error as the coordinator's [`Coded`]: key, args and
/// status, and a typed refusal's object, which the status carries in its
/// details so a client reads the refusal's own fields.
fn coded_of_router(coded: CodedError) -> Coded {
    let answered = Coded::new(
        Code::from_number(coded.grpc as i32).unwrap_or(Infrastructure::Failed.code()),
        coded.code,
        coded.extras,
    );
    match coded.refusal {
        Some(refusal) => answered.with_refusal(*refusal),
        None => answered,
    }
}

/// The answer to a capture fact addressed to a session the daemon has no
/// record of: capture.proto's `FactSessionUnknown`, its full name the key
/// ([`run_ports::NO_SUCH_SESSION`]), the session's root its arg, under
/// the status [`Infrastructure::SessionUnknown`] names (a fact is never
/// refused, so no `(refusal_status)` declares it: it is an infrastructure
/// error, the listener's own answer, as the kernel's spec keys are).
fn no_such_session_answer(book: &ReferenceBook) -> Coded {
    let session = book
        .cover
        .as_ref()
        .and_then(|cover| cover.root.as_ref())
        .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
        .map(|root| root.to_string())
        .unwrap_or_default();
    Coded::new(
        Infrastructure::SessionUnknown.code(),
        run_ports::NO_SUCH_SESSION,
        [("session".to_string(), session)],
    )
}

/// What the edge answered a command, as the coordinator answers it: accepted as its events and
/// delivery, or its refusal as the typed message it is.
fn answer_of(answered: angzarr_embedded::Answered) -> Answer {
    match answered {
        angzarr_embedded::Answered::Accepted { events, delivery } => {
            Answer::Accepted(Answered { events, delivery })
        }
        angzarr_embedded::Answered::Refused(refusal) => Answer::Refused(refusal),
    }
}

/// A command the kernel refused is the OK answer it is in the coordinator's contract: the typed
/// refusal, packed. Any other failure of it stays a failure.
fn refused_or_failed(unserved: Unserved) -> Result<Answer, EdgeFailure> {
    match unserved {
        Unserved::Failed(Failure::Rejected(rejected)) => {
            Ok(Answer::Refused(rejected.refusal_object().clone()))
        }
        other => Err(EdgeFailure::Kernel(other.answer())),
    }
}

impl<E: Edge> Commands for EdgeCommands<E> {
    type Failure = EdgeFailure;

    /// The aggregate the kernel does not serve, as the kernel answers it, so a
    /// hidden aggregate and a missing one are one answer.
    fn unknown_aggregate(&self, aggregate: &str) -> EdgeFailure {
        EdgeFailure::Kernel(
            Unserved::Hidden {
                domain: aggregate.to_string(),
            }
            .answer(),
        )
    }

    fn handle<'a>(&'a self, book: CommandBook) -> BoxFuture<'a, Result<Answer, EdgeFailure>> {
        Box::pin(async move {
            match self.edge.serve(book, Arrival::Loopback).await {
                Ok(answered) => Ok(answer_of(answered)),
                Err(unserved) => refused_or_failed(unserved),
            }
        })
    }

    fn handle_sync<'a>(
        &'a self,
        book: CommandBook,
        projectors: Vec<String>,
    ) -> BoxFuture<'a, Result<Answer<Synced>, EdgeFailure>> {
        Box::pin(async move {
            match self
                .edge
                .serve_sync(book, projectors, Arrival::Loopback)
                .await
            {
                Ok(synced) => Ok(match answer_of(synced.answered) {
                    Answer::Accepted(answered) => Answer::Accepted(Synced {
                        answered,
                        projections: synced.projections,
                    }),
                    Answer::Refused(refusal) => Answer::Refused(refusal),
                }),
                Err(unserved) => match refused_or_failed(unserved)? {
                    Answer::Refused(refusal) => Ok(Answer::Refused(refusal)),
                    Answer::Accepted(_) => unreachable!("a failure is never an acceptance"),
                },
            }
        })
    }

    fn record<'a>(&'a self, book: ReferenceBook) -> BoxFuture<'a, Result<Answered, EdgeFailure>> {
        Box::pin(async move {
            let book = self.placed(book).await;
            let asked = book.clone();
            match self.edge.record(book).await {
                // A capture fact recorded nowhere: the session has no record
                // (s4-Q14, H3 follow-up), a distinct answer, never "applied".
                Ok(answered) if crate::no_such_session(&asked, &answered) => {
                    Err(EdgeFailure::Coded(no_such_session_answer(&asked)))
                }
                Ok(angzarr_embedded::Answered::Accepted { events, delivery }) => {
                    Ok(Answered { events, delivery })
                }
                Ok(angzarr_embedded::Answered::Refused(_)) => {
                    unreachable!("a fact is never refused")
                }
                Err(failure) => Err(EdgeFailure::Kernel(failure)),
            }
        })
    }
}

#[cfg(test)]
#[path = "hook_commands.test.rs"]
mod tests;
