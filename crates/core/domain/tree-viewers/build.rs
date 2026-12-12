//! The tree-viewers domain layer, generated into `OUT_DIR` from the protos.
//! Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    angzarr_build::markup_domain(
        &["ctxloom/tree_viewers/v1/tree_viewers.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        &[("ctxloom.tree_viewers.v1", "::tree_viewers_proto::v1")],
    )
}
