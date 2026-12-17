//! The sessions domain layer (domain types, wire conversions, payload enums and their
//! `DomainMessage` impls: angzarr-build's markup layer), its generated adapters,
//! descriptors and registration, and the `Refusal` trait of its refusal messages
//! (`refusals.rs`), generated into `OUT_DIR` from the protos. Generated code is never
//! committed.

// A build script runs at build time, never in the core: it reads the descriptor
// set the markup pass wrote and writes the pass's output under OUT_DIR, as
// angzarr-build itself does.
#![allow(clippy::disallowed_methods)]

#[path = "../../wire/daemon-proto/refusal_status_build.rs"]
mod refusal_status;

const PROTOS: &[&str] = &[
    "ctxloom/type/v1/type.proto",
    "ctxloom/sessions/v1/sessions.proto",
    "ctxloom/sessions/names/v1/names.proto",
    "ctxloom/sessions/v1/removal.proto",
    "ctxloom/sessions/v1/capture.proto",
    "ctxloom/sessions/v1/outbox.proto",
    "ctxloom/sessions/v1/daemon.proto",
    "ctxloom/sessions/state/v1/state.proto",
    "ctxloom/sessions/names/state/v1/state.proto",
];
const WIRE: &[(&str, &str)] = &[
    ("ctxloom.sessions.v1", "::sessions_proto::v1"),
    ("ctxloom.sessions.names.v1", "::sessions_proto::names::v1"),
    ("ctxloom.type.v1", "::sessions_proto::ctxloom::r#type::v1"),
    ("ctxloom.sessions.state.v1", "::sessions_proto::state::v1"),
    (
        "ctxloom.sessions.names.state.v1",
        "::sessions_proto::names::state::v1",
    ),
];
/// The shared value types' domain layer is this crate's own copy (`shared`), which the
/// package's messages name.
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.sessions.v1", "crate::domain"),
    ("ctxloom.type.v1", "crate::shared"),
    ("ctxloom.sessions.names.v1", "crate::name_claims"),
    ("ctxloom.sessions.state.v1", "crate::state_layer"),
    (
        "ctxloom.sessions.names.state.v1",
        "crate::name_claims_state_layer",
    ),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::markup_domain_with(PROTOS, &includes, WIRE, DOMAIN)?;
    angzarr_build::adapters_with(PROTOS, &includes, &[], DOMAIN)?;
    angzarr_build::register_with(PROTOS, &includes, &[], DOMAIN)?;
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let set = std::fs::read(out.join("angzarr.descriptors"))?;
    let refusals = refusal_status::refusals(
        &set,
        &[
            ("ctxloom.sessions.v1", "crate::domain"),
            ("ctxloom.sessions.names.v1", "crate::name_claims"),
        ],
        "",
        false,
    )?;
    std::fs::write(out.join("refusals.rs"), refusals)?;
    Ok(())
}
