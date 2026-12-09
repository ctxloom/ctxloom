//! The runner protocol's prost types, generated into `OUT_DIR` with
//! angzarr's settings. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    angzarr_build::wire(
        &["ctxloom/runner/v1/runner.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
    )
}
