//! The wiring layer of the daemon's policies and reactors, which stand between the seat and the run (two crates that depend on
//! neither): each end is read at its crate's domain layer. The scheduler's proto comes from the directory that Cargo hands on.

const PROTOS: &[&str] = &["ctxloom/next/daemon/v1/daemon.proto"];
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.next.seat.v1", "::seat::domain"),
    ("ctxloom.next.run.v1", "::run::domain"),
    ("ctxloom.next.words.v1", "::seat::words"),
    ("io.angzarr.scheduler.v1", "::angzarr_scheduler::domain"),
];

#[expect(
    clippy::disallowed_methods,
    reason = "a build script reads the directory Cargo hands it in DEP_ANGZARR_SCHEDULER_PROTO_DIR"
)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scheduler = std::env::var("DEP_ANGZARR_SCHEDULER_PROTO_DIR")?;
    let own = [
        "proto",
        "../../domain/seat/proto",
        "../../domain/run/proto",
        "../../wire/words/proto",
        &scheduler,
    ];
    let includes = &angzarr_build::Includes::embedded(&own);
    angzarr_build::policies(PROTOS, includes, DOMAIN)?;
    Ok(())
}
