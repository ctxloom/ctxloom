#![allow(clippy::disallowed_methods)]

//! The user-settings domain's prost types, generated into `OUT_DIR` with angzarr's
//! settings. Generated code is never committed.

#[path = "../daemon-proto/refusal_status_build.rs"]
mod refusal_status;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::wire(
        &[
            "ctxloom/settings/v1/settings.proto",
            "ctxloom/settings/state/v1/state.proto",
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
            &[("ctxloom.settings.v1", "crate::v1")],
            "::prost::Name",
            true,
        )?,
    )?;
    Ok(())
}
