//! What an accepted input came to, read from the edge's [`Answered`].

use angzarr_embedded::v1::DeliveryOutcome;
use angzarr_embedded::Answered;

/// The accessors of an [`Answered`] the use cases read: only a command is
/// ever refused, and every path here that reads a delivery has sent
/// a fact or a command it has already matched a refusal of.
pub(crate) trait Accepted {
    /// How the coordinator treated the delivery.
    fn delivery(&self) -> DeliveryOutcome;
}

impl Accepted for Answered {
    fn delivery(&self) -> DeliveryOutcome {
        match self {
            Answered::Accepted { delivery, .. } => *delivery,
            Answered::Refused(_) => DeliveryOutcome::Unspecified,
        }
    }
}
