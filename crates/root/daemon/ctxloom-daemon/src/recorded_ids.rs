//! The ids the library stream records, read for the gates' stamp: the daemon's
//! `RecordedIds` over the checkouts' held projection.

use runs_application::RecordedIds;

/// The checkouts' record, read for the id of one file.
pub(crate) struct CheckoutIds(pub(crate) library_checkout::LibraryCheckouts);

impl RecordedIds for CheckoutIds {
    /// Read on the blocking side: a gate stamps on the coordinator's async
    /// path, where a read model's lock is never taken off the blocking side. On
    /// a multi-thread runtime the worker hands its queue on while it reads
    /// (`block_in_place`); a current-thread one has no other worker to park.
    fn id_of(&self, tree: &str, path: &str) -> Option<String> {
        let read =
            || held_projection::blocking_side::run(|| self.0.checkouts().file_id(tree, path));
        match tokio::runtime::Handle::try_current() {
            Ok(runtime)
                if runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread =>
            {
                tokio::task::block_in_place(read)
            }
            _ => read(),
        }
    }
}
