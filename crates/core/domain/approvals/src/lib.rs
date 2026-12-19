//! The approvals domain's names. A permission ask is held by its run (the
//! `runs` domain), answered once, withdrawn or expired there; what stays here
//! is the ask's NAME, `ask-<adjective>-<noun>`, which is derived from the ask's
//! request id and claimed by nothing ([`ask_name`]), and the resource name
//! an ask is addressed by ([`ApprovalName`]). The ask's option types are
//! `ctxloom.approvals.v1`'s, which the runs' asks carry.

mod root;

pub use root::{ask_name, ApprovalName, ASK_PREFIX};
