//! The wiring layer of the policy between the seat and the scheduler, each end's package read at
//! its own crate's domain layer, the scheduler's proto from the directory that Cargo hands on.

const PROTOS: &[&str] = &["pinproof/alarm/v1/alarm.proto"];
const DOMAIN: &[(&str, &str)] = &[
    ("pinproof.v1", "::pin_proof::domain"),
    ("io.angzarr.scheduler.v1", "::angzarr_scheduler::domain"),
];

#[expect(
    clippy::disallowed_methods,
    reason = "a build script reads the directory Cargo hands it in DEP_ANGZARR_SCHEDULER_PROTO_DIR; the spike is removed again"
)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scheduler = std::env::var("DEP_ANGZARR_SCHEDULER_PROTO_DIR")?;
    let own = ["proto", "../pin-proof/proto", &scheduler];
    let includes = &angzarr_build::Includes::embedded(&own);
    angzarr_build::policies(PROTOS, includes, DOMAIN)?;
    Ok(())
}
