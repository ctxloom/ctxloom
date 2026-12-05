//! The distill-run domain (rule 6, owner ruling D28, 2026-12-05): one stream
//! per distill request id, holding the one fact that the distiller's launch
//! was handed. It is a FACT (`RecordDistillHanded`, keyed
//! `distill-run:<request_id>`), never refused: the aggregate records it once,
//! and a resend is a DUPLICATE, which launches nothing.

#[allow(dead_code)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.runs.v1.domain.rs"));
}
mod aggregate;
mod name;

/// The aggregate's events, one variant per event type.
pub type DistillEvent = DistillRunStateEvent;

pub use aggregate::DistillRunAggregate;
pub use generated::*;
pub use name::{distill_run_key, distill_run_root, DISTILL_RUN_DOMAIN};
