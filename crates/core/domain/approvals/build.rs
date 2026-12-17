//! The approvals domain layer, generated into `OUT_DIR` from the protos.
//! Generated code is never committed.

// A build script runs at build time, never in the core: it reads the descriptor
// set the markup pass wrote and writes the pass's output under OUT_DIR, as
// angzarr-build itself does.
#![allow(clippy::disallowed_methods)]

#[path = "../../wire/daemon-proto/refusal_status_build.rs"]
mod refusal_status;

const PROTOS: &[&str] = &[
    "ctxloom/approvals/names/v1/names.proto",
    "ctxloom/approvals/names/state/v1/state.proto",
];
const WIRE: &[(&str, &str)] = &[
    ("ctxloom.approvals.names.v1", "::approvals_proto::names::v1"),
    (
        "ctxloom.approvals.names.state.v1",
        "::approvals_proto::names::state::v1",
    ),
];
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.approvals.names.v1", "crate::domain"),
    ("ctxloom.approvals.names.state.v1", "crate::state_layer"),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::markup_domain_with(PROTOS, &includes, WIRE, DOMAIN)?;
    angzarr_build::adapters_with(PROTOS, &includes, &[], DOMAIN)?;
    angzarr_build::register_with(PROTOS, &includes, &[], DOMAIN)?;
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let set = std::fs::read(out.join("angzarr.descriptors"))?;
    let refusals = refusal_status::refusals(
        &set,
        &[("ctxloom.approvals.names.v1", "crate::domain")],
        "",
        false,
    )?;
    std::fs::write(out.join("refusals.rs"), refusals)?;
    Ok(())
}
