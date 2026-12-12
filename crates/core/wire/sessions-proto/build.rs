//! The sessions domain's prost types, generated into `OUT_DIR` with
//! angzarr's settings. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    angzarr_build::wire(
        &[
            "ctxloom/sessions/v1/sessions.proto",
            "ctxloom/sessions/v1/names.proto",
            "ctxloom/sessions/v1/projects.proto",
            "ctxloom/sessions/v1/removal.proto",
            "ctxloom/sessions/v1/capture.proto",
            "ctxloom/sessions/v1/outbox.proto",
            "ctxloom/sessions/v1/daemon.proto",
        ],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
    )
}
