//! The projects domain layer (domain types, wire conversions, payload enums
//! and their `DomainMessage` impls: angzarr-build's markup layer), generated
//! into `OUT_DIR` from the protos. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    angzarr_build::markup_domain_with(
        &["ctxloom/projects/v1/projects.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        &[
            ("ctxloom.projects.v1", "::projects_proto::v1"),
            ("ctxloom.sessions.v1", "::sessions_proto::v1"),
        ],
        // The refusals the project commands raise are the sessions domain's
        // own types, never a copy.
        &[("ctxloom.sessions.v1", "::sessions")],
    )
}
