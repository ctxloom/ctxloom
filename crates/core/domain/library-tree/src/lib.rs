//! The library domain (step 10 U0; `library-domain.design.md` and its
//! AMENDMENT, "git holds the content"): what ctxloom observed of a library
//! TREE in git, and (from 10b) what it intended to change there. One stream
//! per tree (L1): a project checkout's `.ctxloom/`, named
//! `projects/{p}/checkouts/{c}/library` (`{c}` a harp in its
//! `.ctxloom/state/checkout`, L2), or the home's, `users/me/library` (L10).
//!
//! An observation is a FACT (`RecordTreeObserved`, L5), keyed by
//! [`observation_key`] (L4), and carries no sequence; the `TreeObserved` it
//! records ties each changed path's git id to the event's own sequence,
//! and [`Library`] folds `{last sequence, oid}` per path. A write's command
//! carries the content id of the bytes it was planned on, and is refused
//! stale when the record last saw another there. Commands (ReplaceFile, CreateDirectory, TrashPath,
//! MovePath, RunSequence, L17) are decided on evidence (L14) and record an
//! intent; nothing sends them before 10b (U3). Nothing here holds a
//! file's text, a config value or a key.

// The generated command enum: `RunSequence` carries steps and the others
// one change, so its variants differ in size; a command is built once per
// change, so the size costs nothing.
#[allow(dead_code, clippy::large_enum_variant)]
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.library.v1.domain.rs"));
}
/// The aggregate's state, in the package of its own (`ctxloom.library.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.library.state.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
/// The status a refusal message of a type URL declares: the wire crate's table, the one source.
pub use library_domain_proto::refusal_status_of;
// The generated adapters route every command and apply every event in one function each, which
// grows a line per event and command: allowed here and nowhere else in the crate.
#[allow(clippy::too_many_lines)]
mod generated_adapters {
    include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
}
pub use generated_adapters::adapters;
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_library {
    pub use crate::LibraryAggregate as DefaultLibrary;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod aggregate;
mod announce;
mod key;
mod name;
mod refusal;
mod rejection;
mod state;

pub use aggregate::{LibraryAggregate, FOREIGN_OUTSIDE_WRITER, FOREIGN_WRITERS, TREE_UNREADABLE};
pub use announce::{announced, Announcement};
pub use domain::*;
pub use key::{
    content_id, etag_of, in_library, listing_book, listing_key, observation_book, observation_key,
};
pub use name::{kind_of, tree_root, TreeName, CHECKOUT_FILE, HOME_TREE};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{LibraryTreeRejection, EN_US};
pub use state::{cause_of, Library, Resource, Slot, KEEP_DAYS, LIBRARY_DOMAIN};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
