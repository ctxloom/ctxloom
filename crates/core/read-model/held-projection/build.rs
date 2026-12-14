//! The read models' generated descriptors, from `proto/ctxloom/readmodels`: each projector's proto
//! is its only declaration (angzarr R9), its sources the aggregates of the events that name it.
//! Generated code is never committed.

// A build script runs at build time, never in the core: angzarr-build writes under OUT_DIR.
#![allow(clippy::disallowed_methods)]

const PROTOS: &[&str] = &["ctxloom/readmodels/v1/readmodels.proto"];

fn main() -> Result<(), angzarr_build::BuildError> {
    // Every proto of the tree: an event naming a read model changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    println!("cargo:rerun-if-changed=../../../../proto/io");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::descriptors(PROTOS, &includes, &[])
}
