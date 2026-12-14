//! The scheduler domain layer (domain types, wire conversions, payload enums
//! and their `DomainMessage` impls: angzarr-build's markup layer), its generated
//! adapters, descriptors and registration, generated into `OUT_DIR` from the
//! protos. Generated code is never committed.

const PROTOS: &[&str] = &["io/angzarr/scheduler/v1/scheduler.proto"];
const WIRE: &[(&str, &str)] = &[("io.angzarr.scheduler.v1", "::scheduler_proto::v1")];

fn main() -> Result<(), angzarr_build::BuildError> {
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::markup_domain(PROTOS, &includes, WIRE)?;
    angzarr_build::adapters(PROTOS, &includes, &[])?;
    angzarr_build::descriptors(PROTOS, &includes, &[])?;
    angzarr_build::register(PROTOS, &includes, &[])
}
