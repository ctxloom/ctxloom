//! The fixture's wire types, domain layer, generated adapters and registration, generated
//! into `OUT_DIR` from its proto. A test-only crate, so the calls are here rather than in a
//! wire crate of its own. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    println!("cargo:rerun-if-changed=../../../../proto/io/angzarr/scheduler");
    let protos = ["io/angzarr/scheduler/fixture/v1/fixture.proto"];
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::wire(&protos, &includes)?;
    angzarr_build::markup_domain(
        &protos,
        &includes,
        &[("io.angzarr.scheduler.fixture.v1", "crate::wire")],
    )?;
    angzarr_build::adapters(&protos, &includes, &[])?;
    angzarr_build::register(&protos, &includes, &[])
}
