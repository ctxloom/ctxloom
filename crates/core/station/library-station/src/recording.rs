//! The recording port: how a station sends a fact or a command, and reads
//! what the library record holds, without naming how it reaches the daemon.
//! The files a station touches (its scanner, its operations, its version
//! control) are not the record: they are the pipeline's own ports.
//! In the daemon's own process it is the edge (`Observations`); in a runner
//! or the site station it is the runner protocol's `Record` and `Send`.

use std::future::Future;

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::{Answered, Failure, Rejected};
use library_tree::TreeName;

use crate::Observations;
use run_ports::Edge;

/// What the write pipeline needs of the library record.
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

    /// The export recorded under `request_id`, in any tree (AIP-155).
    fn exported(&self, request_id: &str) -> Option<library_tree::BundleExported>;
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

    fn exported(&self, request_id: &str) -> Option<library_tree::BundleExported> {
        Observations::exported(self, request_id)
    }
}
