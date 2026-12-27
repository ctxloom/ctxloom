//! The run.

pub mod wire {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.run.v1.rs"));
}
pub mod words {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.words.v1.domain.rs"));
}
#[expect(
    clippy::large_enum_variant,
    reason = "the generated enums hold a Loadout by value in BeginRun and RunBegun; they are built once for each run"
)]
pub mod domain {
    // The generated refusal `RunIsOver` names its enum bare, as its own package's.
    use crate::words::Ending;
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.run.v1.domain.rs"));
}
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

pub mod default_run;
