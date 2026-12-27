//! The generated layer of the spike's proto, which imports the scheduler's: read from the
//! directory that Cargo hands on from angzarr-scheduler, its types that crate's.

const PROTOS: &[&str] = &["pinproof/v1/pinproof.proto"];
const WIRE: &[(&str, &str)] = &[
    ("pinproof.v1", "crate::wire"),
    ("io.angzarr.scheduler.v1", "::angzarr_scheduler::wire"),
];
const DOMAIN: &[(&str, &str)] = &[
    ("pinproof.v1", "crate::domain"),
    ("io.angzarr.scheduler.v1", "::angzarr_scheduler::domain"),
];

#[expect(
    clippy::disallowed_methods,
    reason = "a build script reads the directory Cargo hands it in DEP_ANGZARR_SCHEDULER_PROTO_DIR; the spike is removed again"
)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scheduler = std::env::var("DEP_ANGZARR_SCHEDULER_PROTO_DIR")?;
    let own = ["proto", &scheduler];
    let includes = &angzarr_build::Includes::embedded(&own);
    angzarr_build::wire_with(PROTOS, includes, &WIRE[1..])?;
    angzarr_build::markup_domain_with(PROTOS, includes, WIRE, DOMAIN)?;
    angzarr_build::adapters_with(PROTOS, includes, &[], DOMAIN)?;
    angzarr_build::register_with(PROTOS, includes, &[], DOMAIN)?;
    Ok(())
}
