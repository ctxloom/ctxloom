//! The wiring layer of the runner's reactors and its policy: each end's package read at its own crate's domain layer.

const PROTOS: &[&str] = &["ctxloom/next/runner/app/v1/app.proto"];
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.next.run.v1", "::run::domain"),
    ("ctxloom.next.seat.v1", "::seat::domain"),
    ("ctxloom.next.words.v1", "::run::words"),
];

#[expect(
    clippy::disallowed_methods,
    reason = "a build script reads the directory Cargo hands it in DEP_ANGZARR_SCHEDULER_PROTO_DIR"
)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scheduler = std::env::var("DEP_ANGZARR_SCHEDULER_PROTO_DIR")?;
    let own = [
        "proto",
        "../../domain/run/proto",
        "../../domain/seat/proto",
        "../../wire/words/proto",
        &scheduler,
    ];
    let includes = &angzarr_build::Includes::embedded(&own);
    angzarr_build::policies(PROTOS, includes, DOMAIN)?;
    Ok(())
}
