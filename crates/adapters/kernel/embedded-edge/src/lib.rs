//! The driven adapter that implements `run_ports::Edge` over
//! `angzarr_embedded_host::App` (the owner approved the in-process slice; no
//! transport). The conversions are pure and tested here; the
//! whole path over a real `App` is `ctxloom-wiring`'s `core_link` test, because a
//! driven adapter sees ports and never a use case.
//!
//! angzarr-embedded stays reusable tooling: nothing of ctxloom (session, run,
//! bundle, approval) appears in this crate's signatures.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::{Arc, OnceLock};

use angzarr_embedded::angzarr_ports::{Cause, EventRead, StreamRef};
use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::v1::{CommandBook, Cover, EventBook, EventPage, ReferenceBook};
use angzarr_embedded::{
    Answer, Answered, Failure, Handled, KernelError, Rejected, Sampled, StoreError,
};
use angzarr_embedded_host::config::Expose;
use angzarr_embedded_host::stores::Stores;
use angzarr_embedded_host::App;
use run_ports::{Arrival, Edge, Input, SyncAnswered, Unserved};

/// The host's arrival for the core's.
pub fn host_arrival(arrival: Arrival) -> angzarr_embedded_host::Arrival {
    match arrival {
        Arrival::Loopback => angzarr_embedded_host::Arrival::Loopback,
        Arrival::Ip => angzarr_embedded_host::Arrival::Ip,
    }
}

/// The core's `Unserved` for the host's.
pub fn unserved(unserved: angzarr_embedded_host::Unserved) -> Unserved {
    match unserved {
        angzarr_embedded_host::Unserved::Hidden { hidden, .. } => Unserved::Hidden {
            domain: hidden.aggregate,
        },
        angzarr_embedded_host::Unserved::Failed(failure) => Unserved::Failed(widen(failure)),
    }
}

/// A failure that cannot be a refusal, as one that may: the edge answers a refusal as an `Err`.
fn widen(failure: Failure<Infallible>) -> Failure<Rejected> {
    match failure {
        Failure::Rejected(never) => match never {},
        Failure::Downstream {
            path,
            error,
            dead_letters,
        } => Failure::Downstream {
            path,
            error,
            dead_letters,
        },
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

/// What a command was answered, as the edge answers it: accepted as its events, or its
/// refusal as the failure it always was.
#[allow(
    clippy::result_large_err,
    reason = "`angzarr_embedded::Failure<Rejected>` is 216 bytes (its `Downstream` arm carries a path, a step error and dead letters by value); `Edge` answers it whole"
)]
fn accepted(answer: Result<Answer, Failure<Infallible>>) -> Result<Handled, Failure<Rejected>> {
    match answer {
        Ok(Answer::Accepted(handled)) => Ok(handled),
        Ok(Answer::Refused(rejected)) => Err(Failure::Rejected(rejected)),
        Err(failure) => Err(widen(failure)),
    }
}

/// What `Unserved`-free handling answers: the addressed stream's events (an
/// empty book when the chain wrote none to it) and the delivery outcome, as
/// the exposure seam answers.
fn answered(handled: Handled, cover: Option<Cover>) -> Answered {
    answered_from(handled.books(), handled.delivery(), cover)
}

fn answered_from(
    books: Vec<EventBook>,
    delivery: angzarr_embedded::v1::DeliveryOutcome,
    cover: Option<Cover>,
) -> Answered {
    let events = books
        .into_iter()
        .find(|book| book.cover == cover)
        .unwrap_or(EventBook {
            cover,
            ..EventBook::default()
        });
    Answered::Accepted {
        events: Some(events),
        delivery,
    }
}

/// What a caller is answered when its command COMMITTED and only a projector
/// failed after the commit: the success it would have had. The events are
/// those the chain appended (a chain's `Failure::Projection` holds them); a
/// simple call's named projector that failed holds none, so the answer names
/// the stream with no events, and the caller reads what it needs. `None` for
/// any other failure, which is the caller's to be told.
fn committed_despite(failure: &Failure<Rejected>, cover: &Option<Cover>) -> Option<Answered> {
    match failure {
        Failure::Projection { committed, .. } => Some(answered_from(
            committed.clone(),
            angzarr_embedded::v1::DeliveryOutcome::Applied,
            cover.clone(),
        )),
        Failure::Kernel(KernelError::SyncProjectionFailed { .. }) => Some(answered_from(
            Vec::new(),
            angzarr_embedded::v1::DeliveryOutcome::Applied,
            cover.clone(),
        )),
        _ => None,
    }
}

/// An application's edge: `serve` is `App::serve_in`, `handle` is
/// `App::handle_in`, `events` is `App::events_in`, each on the one store key;
/// `serve_sync` is the kernel's `handle_sync` (T16) behind the same exposure
/// as `serve`, which the edge is told ([`EmbeddedEdge::exposed`]: the host
/// keeps its own map to itself).
pub struct EmbeddedEdge<R: Stores<Key = ()>> {
    app: Arc<App<R>>,
    sample: Box<dyn Fn() -> Sampled + Send + Sync>,
    exposed: BTreeMap<String, Expose>,
    applied: OnceLock<Applied>,
    heard: OnceLock<Heard>,
    failed: OnceLock<Failed>,
}

/// What is told of each book the edge applied, once it is applied and
/// before it is answered: the book, and where it arrived from (a `handle`
/// is the core's own, `Loopback`).
pub type Applied = Box<dyn Fn(Input<'_>, Arrival) + Send + Sync>;

/// What is told of each book the edge RECEIVES, before it is judged: the
/// book alone (a refused one too).
pub type Heard = Box<dyn Fn(Input<'_>) + Send + Sync>;

/// What is told of each projector that failed after a commit: its name and
/// its cause. The call's own answer is the failure; this is for the log.
pub type Failed = Box<dyn Fn(&str, &Report) + Send + Sync>;

/// The projectors `failure` says failed after a commit, each with its cause:
/// a chain's `Failure::Projection`, or a simple call's named projector
/// (`SyncProjectionFailed`). Any other failure names none.
pub fn projector_failures(failure: &Failure<Rejected>) -> Vec<(String, Report)> {
    match failure {
        Failure::Projection { failures, .. } => failures.clone(),
        Failure::Kernel(KernelError::SyncProjectionFailed {
            projector, cause, ..
        }) => vec![(projector.clone(), cause.clone())],
        _ => Vec::new(),
    }
}

impl<R: Stores<Key = ()>> EmbeddedEdge<R> {
    /// An edge over `app`; `sample` gives each call its instant and command id
    /// (the composition root's clock and ids).
    pub fn new(
        app: Arc<App<R>>,
        sample: impl Fn() -> Sampled + Send + Sync + 'static,
    ) -> EmbeddedEdge<R> {
        EmbeddedEdge {
            app,
            sample: Box::new(sample),
            exposed: BTreeMap::new(),
            applied: OnceLock::new(),
            heard: OnceLock::new(),
            failed: OnceLock::new(),
        }
    }

    /// Tell `applied` of each book this edge applies, once it is applied and
    /// before it is answered (the composition root's: a test-support kill
    /// switch, slice 4 U6). Set once; a second is ignored, and whether this
    /// one was set is answered.
    pub fn telling(&self, applied: Applied) -> bool {
        self.applied.set(applied).is_ok()
    }

    /// Tell `heard` of each book this edge receives, before it is judged and
    /// whether or not it is applied (the composition root's test-support log
    /// of the commands the daemon takes). Set once; whether this one was set
    /// is answered.
    pub fn hearing(&self, heard: Heard) -> bool {
        self.heard.set(heard).is_ok()
    }

    /// Tell `failed` of each projector that fails after a commit this edge
    /// made, as the call's failure goes back to its caller (the composition
    /// root's: the daemon's log, where nothing else says it). Set once; whether
    /// this one was set is answered.
    pub fn failing(&self, failed: Failed) -> bool {
        self.failed.set(failed).is_ok()
    }

    /// Say `failure`'s failed projectors, if it names any.
    fn said(&self, failure: &Failure<Rejected>) {
        if let Some(failed) = self.failed.get() {
            for (projector, cause) in projector_failures(failure) {
                failed(&projector, &cause);
            }
        }
    }

    fn hear(&self, input: Input<'_>) {
        if let Some(heard) = self.heard.get() {
            heard(input);
        }
    }

    /// Tell what is told of applied inputs that `input` was.
    fn applied(&self, input: Input<'_>, arrival: Arrival) {
        if let Some(applied) = self.applied.get() {
            applied(input, arrival);
        }
    }

    /// The edge, its SIMPLE requests served behind `exposed`: the exposure
    /// the application was built with. A domain not in it is exposed
    /// `"none"`, as the host's own seam says.
    #[must_use]
    pub fn exposed(mut self, exposed: BTreeMap<String, Expose>) -> EmbeddedEdge<R> {
        self.exposed = exposed;
        self
    }
}

/// The domain of `book` where `arrival` may not reach it under `exposed`
/// (hidden, as the host's exposure seam hides it); `None` where it may.
fn hidden(
    exposed: &BTreeMap<String, Expose>,
    book: &CommandBook,
    arrival: Arrival,
) -> Option<String> {
    hidden_cover(exposed, book.cover.as_ref(), arrival)
}

/// [`hidden`] for the stream a book (a command's or a fact's) names.
fn hidden_cover(
    exposed: &BTreeMap<String, Expose>,
    cover: Option<&Cover>,
    arrival: Arrival,
) -> Option<String> {
    let cover = cover?;
    let expose = exposed.get(&cover.aggregate).copied().unwrap_or_default();
    match host_arrival(arrival).admitted_by(expose) {
        true => None,
        false => Some(cover.aggregate.clone()),
    }
}

impl<R: Stores<Key = ()>> Edge for EmbeddedEdge<R> {
    async fn serve(&self, book: CommandBook, arrival: Arrival) -> Result<Answered, Unserved> {
        self.hear(Input::Command(&book));
        if let Some(domain) = hidden(self.app.exposure(), &book, arrival) {
            return Err(Unserved::Hidden { domain });
        }
        let cover = book.cover.clone();
        let told = self.applied.get().map(|_| book.clone());
        let served = match accepted(self.app.handle(book, &(self.sample)()).await)
            .inspect_err(|failure| self.said(failure))
        {
            Ok(handled) => answered(handled, cover),
            Err(failure) => committed_despite(&failure, &cover).ok_or(Unserved::Failed(failure))?,
        };
        if let Some(book) = told {
            self.applied(Input::Command(&book), arrival);
        }
        Ok(served)
    }

    async fn handle(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        self.hear(Input::Command(&book));
        let cover = book.cover.clone();
        let told = self.applied.get().map(|_| book.clone());
        let answer = match accepted(self.app.handle(book, &(self.sample)()).await)
            .inspect_err(|failure| self.said(failure))
        {
            Ok(handled) => answered(handled, cover),
            Err(failure) => committed_despite(&failure, &cover).ok_or(failure)?,
        };
        if let Some(book) = told {
            self.applied(Input::Command(&book), Arrival::Loopback);
        }
        Ok(answer)
    }

    async fn record(&self, book: ReferenceBook) -> Result<Answered, Failure<Rejected>> {
        self.hear(Input::Fact(&book));
        let cover = book.cover.clone();
        let told = self.applied.get().map(|_| book.clone());
        let answer = match self
            .app
            .record(book, &(self.sample)())
            .await
            .map_err(widen)
            .inspect_err(|failure| self.said(failure))
        {
            Ok(handled) => answered(handled, cover),
            Err(failure) => committed_despite(&failure, &cover).ok_or(failure)?,
        };
        if let Some(book) = told {
            self.applied(Input::Fact(&book), Arrival::Loopback);
        }
        Ok(answer)
    }

    async fn serve_sync(
        &self,
        book: CommandBook,
        projectors: Vec<String>,
        arrival: Arrival,
    ) -> Result<SyncAnswered, Unserved> {
        self.hear(Input::Command(&book));
        if let Some(domain) = hidden(&self.exposed, &book, arrival) {
            return Err(Unserved::Hidden { domain });
        }
        let cover = book.cover.clone();
        let told = self.applied.get().map(|_| book.clone());
        let store = self
            .app
            .stores()
            .store(&())
            .await
            .map_err(|error| Unserved::Failed(Failure::Kernel(KernelError::Store(error))))?;
        let synced = self
            .app
            .kernel()
            .handle_sync(&store, book, &projectors, &(self.sample)())
            .await;
        let answer = match synced {
            Ok(Answer::Accepted(synced)) => SyncAnswered {
                answered: answered(synced.handled, cover),
                projections: synced.projections,
            },
            Ok(Answer::Refused(rejected)) => {
                return Err(Unserved::Failed(Failure::Rejected(rejected)));
            }
            Err(failure) => {
                let failure = widen(failure);
                self.said(&failure);
                let answered =
                    committed_despite(&failure, &cover).ok_or(Unserved::Failed(failure))?;
                SyncAnswered {
                    answered,
                    projections: Vec::new(),
                }
            }
        };
        if let Some(book) = told {
            self.applied(Input::Command(&book), arrival);
        }
        Ok(answer)
    }

    async fn serve_record(
        &self,
        book: ReferenceBook,
        arrival: Arrival,
    ) -> Result<Answered, Unserved> {
        if let Some(domain) = hidden_cover(self.app.exposure(), book.cover.as_ref(), arrival) {
            self.hear(Input::Fact(&book));
            return Err(Unserved::Hidden { domain });
        }
        self.record(book).await.map_err(Unserved::Failed)
    }

    async fn serve_record_sync(
        &self,
        book: ReferenceBook,
        projectors: Vec<String>,
        arrival: Arrival,
    ) -> Result<SyncAnswered, Unserved> {
        self.hear(Input::Fact(&book));
        if let Some(domain) = hidden_cover(self.app.exposure(), book.cover.as_ref(), arrival) {
            return Err(Unserved::Hidden { domain });
        }
        let cover = book.cover.clone();
        let told = self.applied.get().map(|_| book.clone());
        let synced = self
            .app
            .record_sync(book, &projectors, &(self.sample)())
            .await;
        let answer = match synced.map_err(widen) {
            Ok(synced) => SyncAnswered {
                answered: answered(synced.handled, cover),
                projections: synced.projections,
            },
            Err(failure) => {
                self.said(&failure);
                let answered =
                    committed_despite(&failure, &cover).ok_or(Unserved::Failed(failure))?;
                SyncAnswered {
                    answered,
                    projections: Vec::new(),
                }
            }
        };
        if let Some(book) = told {
            self.applied(Input::Fact(&book), arrival);
        }
        Ok(answer)
    }

    // The store reads from `from` itself (`EventRead::read`), and the pages
    // go through the domain's upcast rules as `App::events_in` sends its own
    // (`Catalog::upcast_pages`): the same seam, over the tail alone.
    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        let store = self.app.stores().store(&()).await?;
        let pages = store.read(stream, from, None).await?.pages;
        self.app
            .registry()
            .catalog()
            .upcast_pages(&cover.aggregate, pages)
            .await
            .map_err(|error| {
                store_error(KernelError::Upcast {
                    stream: cover.clone(),
                    error,
                })
            })
    }

    async fn head(&self, cover: &Cover) -> Result<u64, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        let store = self.app.stores().store(&()).await?;
        Ok(store.head(stream).await?.next_sequence)
    }
}

/// Why `App::events` could not answer, as the edge's own error: the store's
/// failure as it was, and a stream whose upcast rule failed as unreadable.
fn store_error(error: KernelError) -> StoreError {
    match error {
        KernelError::Store(store) => store,
        KernelError::Upcast { stream, .. } => StoreError::Unreadable {
            stream: Box::new(stream),
            sequence: 0,
            reason: Cause::new(UPCAST_FAILED, []),
        },
        _ => StoreError::Unavailable(Cause::new(READ_FAILED, [])),
    }
}

/// The codes of the causes `store_error` gives a read the kernel refused.
const UPCAST_FAILED: &str = "embedded-edge-upcast-failed";
const READ_FAILED: &str = "embedded-edge-read-failed";

#[cfg(test)]
#[path = "lamp_fixture.rs"]
mod lamp_fixture;
// The generated lamp code names these at the crate root.
#[cfg(test)]
use lamp_fixture::{adapters, default_lamp, domain, lamp};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
