//! The distill-run domain layer (domain types, wire conversions, payload enums and their
//! `DomainMessage` impls: angzarr-build's markup layer), its generated adapters and
//! registration, generated into `OUT_DIR` from the protos (it declares no refusal). Generated
//! code is never committed.

const PROTOS: &[&str] = &[
    "ctxloom/runs/distill/v1/distill_runs.proto",
    "ctxloom/runs/distill/state/v1/state.proto",
];
const WIRE: &[(&str, &str)] = &[
    ("ctxloom.runs.distill.v1", "::runs_proto::distill::v1"),
    (
        "ctxloom.runs.distill.state.v1",
        "::runs_proto::distill::state::v1",
    ),
];
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.runs.distill.v1", "crate::domain"),
    ("ctxloom.runs.distill.state.v1", "crate::state_layer"),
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
    Ok(())
}
