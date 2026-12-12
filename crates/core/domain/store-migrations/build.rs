//! The store-migration domain layer, generated into `OUT_DIR` from the protos.
//! Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::markup_domain(
        &["ctxloom/runs/v1/store_migrations.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        &[("ctxloom.runs.v1", "::runs_proto::v1")],
    )
}
