//! The runs domain's prost types, generated into `OUT_DIR` with
//! angzarr's settings. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::wire(
        &[
            "ctxloom/runs/v1/runs.proto",
            "ctxloom/runs/v1/capture.proto",
            "ctxloom/runs/v1/distill_runs.proto",
            "ctxloom/runs/v1/store_migrations.proto",
        ],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
    )
}
