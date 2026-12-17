//! The distill-run domain (rule 6, owner ruling D28, 2026-12-05): one stream
//! per distill request id, holding the one fact that the distiller's launch
//! was handed. It is a FACT (`RecordDistillHanded`, keyed
//! `distill-run:<request_id>`), never refused: the aggregate records it once,
//! and a resend is a DUPLICATE, which launches nothing.

#[allow(dead_code)]
mod domain {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.runs.distill.v1.domain.rs"
    ));
}
/// The aggregate's state, in the package of its own (`ctxloom.runs.distill.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.runs.distill.state.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_distill_run {
    pub use crate::DistillRunAggregate as DefaultDistillRun;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod aggregate;
mod name;

/// The aggregate's events, one variant per event type.
pub type DistillEvent = DistillRunEvent;

pub use aggregate::DistillRunAggregate;
pub use domain::*;
pub use name::{distill_run_key, distill_run_root, DISTILL_RUN_DOMAIN};
