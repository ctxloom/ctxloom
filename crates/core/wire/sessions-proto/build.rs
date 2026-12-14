//! The sessions domain's prost types, generated into `OUT_DIR` with
//! angzarr's settings. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::wire_with(
        &[
            "ctxloom/sessions/v1/sessions.proto",
            "ctxloom/sessions/v1/names.proto",
            "ctxloom/sessions/v1/removal.proto",
            "ctxloom/sessions/v1/capture.proto",
            "ctxloom/sessions/v1/outbox.proto",
            "ctxloom/sessions/v1/daemon.proto",
        ],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        // The scheduler's messages (the title retry's `ArmAlarm`) are the scheduler's own.
        &[("io.angzarr.scheduler.v1", "::scheduler_proto::v1")],
    )
}
