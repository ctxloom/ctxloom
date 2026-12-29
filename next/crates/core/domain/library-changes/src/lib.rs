//! The changes of a library.

angzarr_embedded::include_generated!();

pub mod default_library_changes;

/// A command of ctxloom made the change.
pub const BY_CTXLOOM: &str = "ctxloom";

/// Somebody else made it: an editor, version control, today's program.
pub const BY_OTHER: &str = "other";
