//! The recording port: how a station sends a fact or a command, and reads
//! what the library record holds, without naming how it reaches the daemon.
//! In the daemon's own process it is the edge (`Observations`); in a runner
//! or the site station it is the runner protocol's `Record` and `Send`.

use std::future::Future;
use std::sync::Arc;

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::{Answered, Failure, Rejected};
use ctxloom_ports::{LibraryVcs, Operations};
use library_tree::TreeName;

use crate::{Observations, ReadError};
use run_ports::Edge;

/// What the write pipeline needs of the record and of the machine's ports.
pub trait Recording: Send + Sync {
    /// `book`, a command or a fact of the library domain, sent.
    fn send(
        &self,
        book: CommandBook,
    ) -> impl Future<Output = Result<Answered, Failure<Rejected>>> + Send;

    /// The intent recorded under `request_id`, in any tree.
    fn known(&self, request_id: &str) -> Option<library_checkout::Known>;

    /// What the record holds of `tree`.
    fn held(&self, tree: &TreeName) -> library_tree::Library;

    /// Whether the pending intent `request_id` of `tree` was left by a
    /// writer that is gone.
    fn abandoned(&self, tree: &TreeName, request_id: &str) -> bool;

    /// The pending intent `request_id` of `tree` put to the aggregate as
    /// abandoned by `by`: whether it was superseded (`false`: its writer is
    /// live, the aggregate's word).
    fn abandon(
        &self,
        tree: &TreeName,
        request_id: &str,
        by: &str,
    ) -> impl Future<Output = Result<bool, ReadError>> + Send;

    /// The pending intent `request_id` of `tree`, which a gone writer left,
    /// taken up by this writer's generation before its retry goes on:
    /// whether this generation holds it afterwards (`false`: it was
    /// superseded first, and nothing of it may go on).
    fn resume(
        &self,
        tree: &TreeName,
        request_id: &str,
    ) -> impl Future<Output = Result<bool, ReadError>> + Send;

    /// This writer's generation: what its intents are stamped with.
    fn generation(&self) -> &str;

    /// How many intents `tree` holds pending, by the read model.
    fn pending(&self, tree: &TreeName) -> usize;

    /// The version control a step is recorded as a revision in, if any.
    fn vcs(&self) -> Option<&Arc<dyn LibraryVcs>>;

    /// The atomic operations a step is made through, if any.
    fn operations(&self) -> Option<&Arc<dyn Operations>>;
}

impl<E: Edge + 'static> Recording for Observations<E> {
    fn send(
        &self,
        book: CommandBook,
    ) -> impl Future<Output = Result<Answered, Failure<Rejected>>> + Send {
        Observations::send(self, book)
    }

    fn known(&self, request_id: &str) -> Option<library_checkout::Known> {
        Observations::known(self, request_id)
    }

    fn held(&self, tree: &TreeName) -> library_tree::Library {
        Observations::held(self, tree)
    }

    fn abandoned(&self, tree: &TreeName, request_id: &str) -> bool {
        Observations::abandoned(self, tree, request_id)
    }

    fn abandon(
        &self,
        tree: &TreeName,
        request_id: &str,
        by: &str,
    ) -> impl Future<Output = Result<bool, ReadError>> + Send {
        Observations::abandon(self, tree, request_id, by)
    }

    fn resume(
        &self,
        tree: &TreeName,
        request_id: &str,
    ) -> impl Future<Output = Result<bool, ReadError>> + Send {
        Observations::resume(self, tree, request_id)
    }

    fn generation(&self) -> &str {
        Observations::generation(self)
    }

    fn pending(&self, tree: &TreeName) -> usize {
        Observations::pending(self, tree)
    }

    fn vcs(&self) -> Option<&Arc<dyn LibraryVcs>> {
        Observations::vcs(self)
    }

    fn operations(&self) -> Option<&Arc<dyn Operations>> {
        Observations::operations(self)
    }
}
