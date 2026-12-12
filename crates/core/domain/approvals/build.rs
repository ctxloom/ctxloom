//! The approvals domain layer, generated into `OUT_DIR` from the protos.
//! Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::markup_domain_with(
        &["ctxloom/approvals/v1/approvals.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        &[("ctxloom.approvals.v1", "::approvals_proto::v1")],
        &[],
    )
}
