//! The wire, domain, adapter and registration layers of the projectors' proto. The seat's events and the words are
//! references, each read from its own crate; the scheduler's proto comes from the directory that Cargo hands on.

const PROTOS: &[&str] = &["ctxloom/next/seatlist/v1/seatlist.proto"];
const WIRE: &[(&str, &str)] = &[
    ("ctxloom.next.seatlist.v1", "crate::wire"),
    ("ctxloom.next.seat.v1", "::seat::wire"),
    ("ctxloom.next.words.v1", "::words::wire"),
    ("io.angzarr.scheduler.v1", "::angzarr_scheduler::wire"),
];
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.next.seatlist.v1", "crate::domain"),
    ("ctxloom.next.seat.v1", "::seat::domain"),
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
        "../../wire/words/proto",
        &scheduler,
    ];
    let includes = &angzarr_build::Includes::embedded(&own);
    angzarr_build::wire_with(PROTOS, includes, &WIRE[1..])?;
    angzarr_build::markup_domain_with(PROTOS, includes, WIRE, DOMAIN)?;
    angzarr_build::adapters_with(PROTOS, includes, &[], DOMAIN)?;
    angzarr_build::register_with(PROTOS, includes, &[], DOMAIN)?;
    Ok(())
}
