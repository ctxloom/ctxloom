//! The runs domain layer (domain types, wire conversions, payload enums and
//! their `DomainMessage` impls: angzarr-build's markup layer), generated into
//! `OUT_DIR` from the protos. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    angzarr_build::markup_domain_with(
        &["ctxloom/type/v1/type.proto", "ctxloom/runs/v1/runs.proto"],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        &[
            ("ctxloom.runs.v1", "::runs_proto::v1"),
            ("ctxloom.type.v1", "::runs_proto::ctxloom::r#type::v1"),
        ],
        // The shared value types' domain layer is this crate's own copy
        // (`shared`), which the package's messages name.
        &[("ctxloom.type.v1", "crate::shared")],
    )
}
