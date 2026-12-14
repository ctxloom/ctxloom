//! The test lamp's wire types, domain layer, adapters and register(),
//! generated into `OUT_DIR` from `proto/toy/lamp/v1/lamp.proto`. Generated code is never
//! committed.

// A build script runs at build time, never in the core: angzarr-build writes
// under OUT_DIR, as it does for every ctxloom domain.
#![allow(clippy::disallowed_methods)]

const PROTOS: &[&str] = &["toy/lamp/v1/lamp.proto"];
/// The projector the tests write by hand: its descriptor alone.
const OBSERVERS: &[&str] = &["toy/lamp/v1/observers.proto"];
/// The frozen earlier shapes: wire types only.
const FROZEN: &[&str] = &["toy/lamp/v0/lamp.proto"];

fn main() -> Result<(), angzarr_build::BuildError> {
    println!("cargo:rerun-if-changed=proto");
    let includes = angzarr_build::Includes::vendored(&["proto"], "../../../../proto/third_party");
    angzarr_build::wire(&[PROTOS, FROZEN].concat(), &includes)?;
    angzarr_build::markup_domain(PROTOS, &includes, &[("toy.lamp.v1", "crate::lamp::wire")])?;
    angzarr_build::adapters(PROTOS, &includes, &[])?;
    angzarr_build::register(PROTOS, &includes, &[])?;
    angzarr_build::descriptors(OBSERVERS, &includes, &[])
}
