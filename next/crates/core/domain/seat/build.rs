//! The generated layer of the seat's proto, which imports the scheduler's and the words': each is read at
//! the crate that owns it. The scheduler's proto comes from the directory that Cargo hands on.

const PROTOS: &[&str] = &["ctxloom/next/seat/v1/seat.proto"];
const ALL: &[&str] = &[
    "ctxloom/next/seat/v1/seat.proto",
    "ctxloom/next/words/v1/words.proto",
];
const WIRE: &[(&str, &str)] = &[
    ("ctxloom.next.seat.v1", "crate::wire"),
    (
        "ctxloom.next.words.v1",
        "crate::packages::ctxloom::next::words::v1",
    ),
    ("io.angzarr.scheduler.v1", "::angzarr_scheduler::wire"),
];
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.next.seat.v1", "crate::domain"),
    ("ctxloom.next.words.v1", "crate::words"),
    ("io.angzarr.scheduler.v1", "::angzarr_scheduler::domain"),
];

#[expect(
    clippy::disallowed_methods,
    reason = "a build script reads the directory Cargo hands it in DEP_ANGZARR_SCHEDULER_PROTO_DIR"
)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scheduler = std::env::var("DEP_ANGZARR_SCHEDULER_PROTO_DIR")?;
    let own = ["proto", "../words/proto", &scheduler];
    let includes = &angzarr_build::Includes::embedded(&own);
    angzarr_build::wire_with(ALL, includes, &WIRE[2..])?;
    angzarr_build::markup_domain_with(ALL, includes, WIRE, DOMAIN)?;
    angzarr_build::adapters_with(PROTOS, includes, &[], DOMAIN)?;
    angzarr_build::register_with(PROTOS, includes, &[], DOMAIN)?;
    Ok(())
}
