#![allow(clippy::disallowed_methods)]

//! The sessions domain's prost types, generated into `OUT_DIR` with
//! angzarr's settings. Generated code is never committed.

#[path = "../daemon-proto/refusal_status_build.rs"]
mod refusal_status;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::wire(
        &[
            "ctxloom/sessions/v1/sessions.proto",
            "ctxloom/sessions/names/v1/names.proto",
            "ctxloom/sessions/v1/removal.proto",
            "ctxloom/sessions/v1/capture.proto",
            "ctxloom/sessions/v1/outbox.proto",
            "ctxloom/sessions/v1/daemon.proto",
            "ctxloom/sessions/state/v1/state.proto",
            "ctxloom/sessions/names/state/v1/state.proto",
        ],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
    )?;
    // The refusals' declared statuses, read from the descriptor set `wire` wrote.
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let set = std::fs::read(out.join("angzarr.descriptors"))?;
    std::fs::write(
        out.join("refusals.rs"),
        refusal_status::refusals(
            &set,
            &[
                ("ctxloom.sessions.v1", "crate::v1"),
                ("ctxloom.sessions.names.v1", "crate::names::v1"),
            ],
            "::prost::Name",
            true,
        )?,
    )?;
    Ok(())
}
