//! The distill-run domain layer (domain types, wire conversions, payload enums and their
//! `DomainMessage` impls: angzarr-build's markup layer), its generated adapters and
//! registration, generated into `OUT_DIR` from the protos (it declares no refusal). Generated
//! code is never committed.

const PROTOS: &[&str] = &["ctxloom/runs/distill/v1/distill_runs.proto"];
const WIRE: &[(&str, &str)] = &[("ctxloom.runs.distill.v1", "::runs_proto::distill::v1")];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::markup_domain(PROTOS, &includes, WIRE)?;
    angzarr_build::adapters(PROTOS, &includes, &[])?;
    angzarr_build::register(PROTOS, &includes, &[])?;
    Ok(())
}
