//! The approvals domain's names and option types. A permission ask is held by
//! its run (the `runs` domain), answered once, withdrawn or expired there; what
//! stays here is the ask's NAME, `ask-<adjective>-<noun>` (D9, Q7), unique
//! among the asks of its project by a claim stream of its own in
//! `approval-names` ([`name_root`]), the rejections an answer is told with
//! ([`ApprovalsRejection`]). The ask's option types are `ctxloom.approvals.v1`'s, which the runs'
//! asks carry; this crate holds the name claim's package, `ctxloom.approvals.names.v1`.
//!
//! - [`ApprovalNameAggregate`]: an ask's name claimed for it.

// Generated code: an ask's fact and event carry its whole ask (options and
// names), so its payload enums' variants differ in size.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
mod domain {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.approvals.names.v1.domain.rs"
    ));
}
/// The aggregate's state, in the package of its own (`ctxloom.approvals.names.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.approvals.names.state.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
/// The status a refusal message of a type URL declares: the wire crate's table, the one source.
pub use approvals_proto::refusal_status_of;
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_approval_name {
    pub use crate::ApprovalNameAggregate as DefaultApprovalName;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod names;
mod refusal;
mod rejection;
mod root;
mod state;

pub use domain::*;
pub use names::{ApprovalNameAggregate, NameClaim};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{ApprovalsRejection, EN_US};
pub use root::{ask_name, name_root, ApprovalName, ASK_PREFIX};
pub use state::{APPROVALS_DOMAIN, APPROVAL_NAMES_DOMAIN};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
