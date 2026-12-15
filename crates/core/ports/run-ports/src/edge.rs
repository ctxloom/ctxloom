//! The edge: the exposure seam as a port.

use std::convert::Infallible;
use std::future::Future;

use angzarr_embedded::v1::{CommandBook, Cover, EventPage, Projection, ReferenceBook};
use angzarr_embedded::{Answered, Failure, KernelError, Malformed, Rejected, StoreError};

/// Where a request arrived from (angzarr-embedded-host's `Arrival`, here as
/// the core's own): the host listener's loopback or the network (the
/// container bridge).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Loopback,
    Ip,
}

/// Why a request was not served (the host's `Unserved`, as the core's own).
#[derive(Clone, Debug, PartialEq)]
pub enum Unserved {
    /// The domain is not exposed to where the request arrived from, or the
    /// identity does not own the stream: answered exactly as an unknown
    /// domain is. `domain` is the real one, for the host's own log.
    Hidden { domain: String },
    /// The kernel's own failure.
    Failed(Failure<Rejected>),
}

impl Unserved {
    /// What the CALLER is answered: for a hidden domain, the kernel's
    /// unknown-domain refusal, the same a missing domain gets.
    pub fn answer(&self) -> Failure<Rejected> {
        match self {
            Unserved::Hidden { domain } => {
                Failure::Kernel(KernelError::Malformed(Malformed::UnknownAggregate {
                    aggregate: domain.clone(),
                }))
            }
            Unserved::Failed(failure) => failure.clone(),
        }
    }
}

/// A failure that cannot be a refusal, as one that may: the edge answers a refusal as an `Err`,
/// so a path whose domain refuses nothing joins it here. Total: the refusal arm is `Infallible`.
pub fn widen(failure: Failure<Infallible>) -> Failure<Rejected> {
    match failure {
        Failure::Rejected(never) => match never {},
        Failure::Downstream(downstream) => Failure::Downstream(downstream),
        Failure::Kernel(error) => Failure::Kernel(error),
        Failure::Projection {
            committed,
            failures,
            dead_letters,
        } => Failure::Projection {
            committed,
            failures,
            dead_letters,
        },
    }
}

/// One input the edge takes: a command or a fact, each as the kernel takes it (a fact is a
/// `ReferenceBook`, recorded, never refused).
#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    Command(&'a CommandBook),
    Fact(&'a ReferenceBook),
}

impl Input<'_> {
    /// The stream the input is addressed to.
    pub fn cover(&self) -> Option<&Cover> {
        match self {
            Input::Command(book) => book.cover.as_ref(),
            Input::Fact(book) => book.cover.as_ref(),
        }
    }

    /// The packed message the input carries: the command or the fact.
    pub fn payload(&self) -> Option<&angzarr_embedded::Any> {
        match self {
            Input::Command(book) => book.page.as_ref()?.payload.as_ref(),
            Input::Fact(book) => book.page.as_ref()?.payload.as_ref(),
        }
    }
}

/// What the coordinator did with an answered input's delivery: applied, or found already
/// applied (a DUPLICATE). A refusal recorded nothing, so it is the default outcome.
pub fn delivery_of(answered: &Answered) -> angzarr_embedded::v1::DeliveryOutcome {
    match answered {
        Answered::Accepted { delivery, .. } => *delivery,
        Answered::Refused(_) => angzarr_embedded::v1::DeliveryOutcome::default(),
    }
}

/// One book to send, a command's or a fact's: what a port that sends either takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Book {
    Command(CommandBook),
    Fact(ReferenceBook),
}

impl From<CommandBook> for Book {
    fn from(book: CommandBook) -> Book {
        Book::Command(book)
    }
}

impl From<ReferenceBook> for Book {
    fn from(book: ReferenceBook) -> Book {
        Book::Fact(book)
    }
}

/// What a SIMPLE (`HandleSync`) request answers (T16, S32): the command's
/// outcome as [`Edge::serve`] answers it, and each projector it named's
/// projection, in the order first named.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncAnswered {
    pub answered: Answered,
    pub projections: Vec<Projection>,
}

/// The core as the agent listener reaches it. `serve` is the exposure seam
/// (`App::serve_in`); `handle` is the core's own unexposed path
/// (`App::handle_in`); `events` is a read of one stream from a sequence.
pub trait Edge: Send + Sync {
    /// One request to the listener, from `arrival`.
    fn serve(
        &self,
        book: CommandBook,
        arrival: Arrival,
    ) -> impl Future<Output = Result<Answered, Unserved>> + Send;

    /// One command of the core's own, not subject to exposure.
    fn handle(
        &self,
        book: CommandBook,
    ) -> impl Future<Output = Result<Answered, Failure<Rejected>>> + Send;

    /// One fact of the core's own, recorded: never refused, not subject to exposure.
    fn record(
        &self,
        book: ReferenceBook,
    ) -> impl Future<Output = Result<Answered, Failure<Rejected>>> + Send;

    /// `book`, a command or a fact, as the core's own: [`Edge::handle`] or [`Edge::record`].
    fn send(&self, book: Book) -> impl Future<Output = Result<Answered, Failure<Rejected>>> + Send {
        async move {
            match book {
                Book::Command(book) => self.handle(book).await,
                Book::Fact(book) => self.record(book).await,
            }
        }
    }

    /// One SIMPLE request to the listener (angzarr's `HandleSync`, T16), from
    /// `arrival`: served as [`Edge::serve`] serves it, and answered once each
    /// projector `projectors` names has projected its events, with what each
    /// answered (the kernel's `handle_sync`). An edge that runs no projector
    /// serves none: the domain is answered hidden, as one not exposed is.
    fn serve_sync(
        &self,
        book: CommandBook,
        projectors: Vec<String>,
        arrival: Arrival,
    ) -> impl Future<Output = Result<SyncAnswered, Unserved>> + Send {
        let _ = (projectors, arrival);
        let domain = book.cover.map(|c| c.aggregate).unwrap_or_default();
        async move { Err(Unserved::Hidden { domain }) }
    }

    /// One fact to the listener, from `arrival`: recorded as [`Edge::record`] records it, but
    /// subject to exposure as [`Edge::serve`] is, so a fact for an aggregate not exposed to where
    /// it arrived from is answered hidden. An edge that serves none hides every aggregate.
    fn serve_record(
        &self,
        book: ReferenceBook,
        arrival: Arrival,
    ) -> impl Future<Output = Result<Answered, Unserved>> + Send {
        let _ = arrival;
        let domain = book.cover.map(|c| c.aggregate).unwrap_or_default();
        async move { Err(Unserved::Hidden { domain }) }
    }

    /// One fact to the listener, from `arrival`, served as [`Edge::serve_record`] serves it and
    /// answered once each projector `projectors` names has projected its events (the kernel's
    /// `record_sync`). An edge that runs no projector serves none: the aggregate is hidden.
    fn serve_record_sync(
        &self,
        book: ReferenceBook,
        projectors: Vec<String>,
        arrival: Arrival,
    ) -> impl Future<Output = Result<SyncAnswered, Unserved>> + Send {
        let _ = (projectors, arrival);
        let domain = book.cover.map(|c| c.aggregate).unwrap_or_default();
        async move { Err(Unserved::Hidden { domain }) }
    }

    /// The pages of `cover`'s stream from `from` on, oldest first; none for an
    /// absent stream.
    fn events(
        &self,
        cover: &Cover,
        from: u64,
    ) -> impl Future<Output = Result<Vec<EventPage>, StoreError>> + Send;

    /// The sequence the next event of `cover`'s stream will take (0 for an
    /// absent stream): a lookup of the stream's head that reads no page, so a
    /// follower learns whether a stream moved without reading it.
    fn head(&self, cover: &Cover) -> impl Future<Output = Result<u64, StoreError>> + Send;
}

#[cfg(test)]
#[path = "edge.test.rs"]
mod tests;
