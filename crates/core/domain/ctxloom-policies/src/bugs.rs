//! The keys of the bugs a policy answers with: a defect of the wiring, never a business
//! answer, dead-lettered by the runtime.

/// A refusal the policy has no answer for: its command and the refusal's type name the
/// refused input. A refusal of a command a policy sent that the domain cannot raise, or
/// that means a bug upstream (an owner that holds a child that does not exist).
pub(crate) const REFUSAL_UNANSWERED: &str = "policies-refusal-unanswered";
