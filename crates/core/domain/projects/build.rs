//! The projects domain layer (domain types, wire conversions, payload enums
//! and their `DomainMessage` impls: angzarr-build's markup layer), generated
//! into `OUT_DIR` from the protos. Generated code is never committed.

// A build script runs at build time, never in the core: it reads the descriptor
// set the markup pass wrote and writes the pass's output under OUT_DIR, as
// angzarr-build itself does.
#![allow(clippy::disallowed_methods)]

#[path = "../../wire/daemon-proto/refusal_status_build.rs"]
mod refusal_status;

const PROTOS: &[&str] = &["ctxloom/projects/v1/projects.proto"];
const WIRE: &[(&str, &str)] = &[("ctxloom.projects.v1", "::projects_proto::v1")];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::markup_domain(PROTOS, &includes, WIRE)?;
    angzarr_build::adapters(PROTOS, &includes, &[])?;
    angzarr_build::descriptors(PROTOS, &includes, &[])?;
    angzarr_build::register(PROTOS, &includes, &[])?;
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let set = std::fs::read(out.join("angzarr.descriptors"))?;
    let refusals = refusal_status::refusals(&set, &["ctxloom.projects.v1"], "crate::domain", "")?;
    std::fs::write(out.join("refusals.rs"), refusals)?;
    Ok(())
}
