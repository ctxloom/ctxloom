//! What the engine is told when the daemon has been gone too long, and when
//! it is back inside the grace (design 2.8, decision D1).

use std::time::Duration;

use crate::fact::{Delivery, Message};

/// A warning joins the turn in flight, which it must reach without cutting
/// it; to an idle engine it is a turn of its own.
const WARNING: Delivery = Delivery::Steer;

/// The grace warning of outage `outage`: how long the engine has, where to
/// write its note, and the tool that ends it.
pub(crate) fn grace(outage: u32, grace: Duration, note: &str) -> Message {
    let minutes = grace.as_secs().div_ceil(60);
    Message {
        id: format!("grace-warning:{outage}"),
        text: format!(
            "ctxloom's daemon is unavailable. You have {minutes} minutes. Write what a \
             successor needs into {note}, then call `mcp__ctxloom__ready_to_die`."
        ),
        delivery: WARNING,
    }
}

/// The withdrawal of outage `outage`'s warning.
pub(crate) fn withdrawn(outage: u32) -> Message {
    Message {
        id: format!("grace-withdrawn:{outage}"),
        text: "ctxloom's daemon is back. Disregard the earlier warning and carry on.".to_string(),
        delivery: WARNING,
    }
}
