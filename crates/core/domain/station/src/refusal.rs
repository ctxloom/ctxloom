//! A rejection as a typed refusal, and back.
//!
//! The rules raise a [`StationRejection`]: a stable code, args and English,
//! which the edge prints. On the wire a command refuses with a typed refusal
//! MESSAGE of the protos (`proto/ctxloom/station/v1`), one per rejection,
//! listed in the `refuses` of the command that raises it, under the status
//! its `(refusal_status)` option declares. `TryFrom<&TypedRefusal>` turns it
//! back for the application, keyed by the refusal's TYPE and by nothing else.

use angzarr_embedded::markup::TypedRefusal;

use crate::{
    BootstrapInvalid, DaemonStartMissing, SiteRetired, StaleEpoch, StationHeld, StationRejection,
    TtlInvalid,
};

/// What a command handler fails with for `rejection`: the typed refusal
/// message of the variant, one of the command's `refuses(..)` choice
/// `$choice`, under the status the message declares.
macro_rules! refuse {
    ($rejection:ident, $value:expr, $choice:ty, [$($variant:ident $({$($field:ident),*})? => $message:ident),* $(,)?]) => {
        match $value {
            $(
                $rejection::$variant $({$($field),*})? => ::angzarr_embedded::markup::Failed::Rejected {
                    rejection: <$choice>::from($crate::$message { $($($field),*)? }),
                    status: <$crate::$message as $crate::Refusal>::REFUSAL_STATUS,
                },
            )*
        }
    };
}

pub(crate) use refuse;

/// A typed refusal that is none of this domain's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotOurs;

/// The rejection a station command's typed refusal is, by its type.
impl TryFrom<&TypedRefusal> for StationRejection {
    type Error = NotOurs;

    fn try_from(refusal: &TypedRefusal) -> Result<Self, NotOurs> {
        if let Some(StationHeld { epoch }) = refusal.object() {
            return Ok(StationRejection::StationHeld { epoch });
        }
        if let Some(StaleEpoch { seen, current }) = refusal.object() {
            return Ok(StationRejection::StaleEpoch { seen, current });
        }
        if refusal.object::<BootstrapInvalid>().is_some() {
            return Ok(StationRejection::BootstrapInvalid);
        }
        if refusal.object::<TtlInvalid>().is_some() {
            return Ok(StationRejection::TtlInvalid);
        }
        if refusal.object::<DaemonStartMissing>().is_some() {
            return Ok(StationRejection::DaemonStartMissing);
        }
        if let Some(SiteRetired { site }) = refusal.object() {
            return Ok(StationRejection::SiteRetired { site });
        }
        Err(NotOurs)
    }
}

#[cfg(test)]
#[path = "refusal.test.rs"]
mod tests;
