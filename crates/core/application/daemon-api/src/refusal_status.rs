//! The status a rejection is answered under: the one the refused message's
//! type declares (`(refusal_status)`), read by type from the crate that owns
//! it. The client-side contract names no domain, so the server, which depends
//! on the domains, resolves it.

use angzarr_embedded::Rejected;

/// The one business status a refusal no listed domain declares is answered under: the tree's
/// unmet-precondition error, from its one root.
fn unlisted() -> i32 {
    run_ports::Infrastructure::Unmet.status()
}

/// The status `rejected`'s refusal declares, or the unlisted status for a
/// type no listed domain declares.
pub(crate) fn of(rejected: &Rejected) -> i32 {
    of_type(&rejected.refusal_object().type_url)
}

/// The status the refusal message of type `url` declares, or the unlisted status.
pub(crate) fn of_type(url: &str) -> i32 {
    sessions::refusal_status_of(url)
        .or_else(|| runs::refusal_status_of(url))
        .or_else(|| library_tree::refusal_status_of(url))
        .or_else(|| trust::refusal_status_of(url))
        .or_else(|| approvals::refusal_status_of(url))
        .or_else(|| projects::refusal_status_of(url))
        .or_else(|| user_settings::refusal_status_of(url))
        .or_else(|| daemon_proto::refusal_status_of(url))
        .unwrap_or_else(unlisted)
}

#[cfg(test)]
#[path = "refusal_status.test.rs"]
mod tests;
