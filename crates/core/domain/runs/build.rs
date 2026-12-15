//! The runs domain layer (domain types, wire conversions, payload enums and their
//! `DomainMessage` impls: angzarr-build's markup layer), its generated adapters,
//! descriptors and registration, and the `Refusal` trait of its refusal messages
//! (`refusals.rs`), generated into `OUT_DIR` from the protos. Generated code is never
//! committed.

// A build script runs at build time, never in the core: it reads the descriptor
// set the markup pass wrote and writes the pass's output under OUT_DIR, as
// angzarr-build itself does.
#![allow(clippy::disallowed_methods)]

#[path = "../../wire/daemon-proto/refusal_status_build.rs"]
mod refusal_status;

const PROTOS: &[&str] = &[
    "ctxloom/type/v1/type.proto",
    "ctxloom/approvals/v1/approvals.proto",
    "ctxloom/runs/v1/runs.proto",
    "ctxloom/runs/v1/capture.proto",
];
const WIRE: &[(&str, &str)] = &[
    ("ctxloom.runs.v1", "::runs_proto::v1"),
    ("ctxloom.type.v1", "::runs_proto::ctxloom::r#type::v1"),
    (
        "ctxloom.approvals.v1",
        "::runs_proto::ctxloom::approvals::v1",
    ),
];
/// The shared value types' domain layer is this crate's own copy (`shared`), and so is the
/// approvals' option types' (`approval_types`), which the package's messages name.
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.type.v1", "crate::shared"),
    ("ctxloom.approvals.v1", "crate::approval_types"),
];
/// The approval-name aggregate is the approvals crate's; here its package serves the asks' option
/// types alone, so its component is never adapted, described or registered.
const NOT_HERE: &[&str] = &["approval-names"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::markup_domain_with(PROTOS, &includes, WIRE, DOMAIN)?;
    angzarr_build::adapters_with(PROTOS, &includes, NOT_HERE, DOMAIN)?;
    angzarr_build::register_with(PROTOS, &includes, NOT_HERE, DOMAIN)?;
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let set = std::fs::read(out.join("angzarr.descriptors"))?;
    let refusals =
        refusal_status::refusals(&set, &["ctxloom.runs.v1"], "crate::domain", "", false)?;
    std::fs::write(out.join("refusals.rs"), refusals)?;
    Ok(())
}
