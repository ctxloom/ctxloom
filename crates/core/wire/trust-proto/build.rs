//! The trust domain's prost types, generated into `OUT_DIR` with angzarr's
//! settings. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    angzarr_build::wire(
        &["ctxloom/trust/v1/trust.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
    )
}
