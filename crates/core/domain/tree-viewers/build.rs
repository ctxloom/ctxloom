//! The tree-viewers domain layer, generated into `OUT_DIR` from the protos.
//! Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::markup_domain(
        &["ctxloom/tree_viewers/v1/tree_viewers.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        &[("ctxloom.tree_viewers.v1", "::tree_viewers_proto::v1")],
    )
}
