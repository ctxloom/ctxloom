//! The sessions domain layer (domain types, wire conversions, payload enums
//! and their `DomainMessage` impls: angzarr-build's markup layer), generated
//! into `OUT_DIR` from the protos. Generated code is never committed.

fn main() -> Result<(), angzarr_build::BuildError> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::markup_domain_with(
        &[
            "ctxloom/type/v1/type.proto",
            "ctxloom/sessions/v1/sessions.proto",
            "ctxloom/sessions/v1/names.proto",
            "ctxloom/sessions/v1/removal.proto",
            "ctxloom/sessions/v1/capture.proto",
            "ctxloom/sessions/v1/outbox.proto",
            "ctxloom/sessions/v1/daemon.proto",
        ],
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
        &[
            ("ctxloom.sessions.v1", "::sessions_proto::v1"),
            ("ctxloom.type.v1", "::sessions_proto::ctxloom::r#type::v1"),
        ],
        // The shared value types' domain layer is this crate's own copy
        // (`shared`), which the package's messages name.
        &[("ctxloom.type.v1", "crate::shared")],
    )
}
