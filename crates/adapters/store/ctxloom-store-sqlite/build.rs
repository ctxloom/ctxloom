//! The descriptor set of every message a store of this build can hold, written to `OUT_DIR`:
//! the export expands each stored `Any` through it (angzarr-store-transfer's descriptor pool).
//! Generated code is never committed.

/// The protos whose messages the store keeps: each domain's events, snapshots' states and
/// refusals, and the scheduler's. The daemon's API protos are never stored.
const PROTOS: &[&str] = &[
    "ctxloom/type/v1/type.proto",
    "ctxloom/approvals/v1/approvals.proto",
    "ctxloom/approvals/names/v1/names.proto",
    "ctxloom/library/v1/library.proto",
    "ctxloom/projects/v1/projects.proto",
    "ctxloom/projects/names/v1/names.proto",
    "ctxloom/runs/v1/runs.proto",
    "ctxloom/runs/v1/capture.proto",
    "ctxloom/runs/distill/v1/distill_runs.proto",
    "ctxloom/sessions/v1/sessions.proto",
    "ctxloom/sessions/v1/capture.proto",
    "ctxloom/sessions/v1/daemon.proto",
    "ctxloom/sessions/names/v1/names.proto",
    "ctxloom/sessions/v1/outbox.proto",
    "ctxloom/sessions/v1/removal.proto",
    "ctxloom/settings/v1/settings.proto",
    "ctxloom/station/v1/station.proto",
    "ctxloom/tree_viewers/v1/tree_viewers.proto",
    "ctxloom/trust/v1/trust.proto",
    "io/angzarr/scheduler/v1/scheduler.proto",
    "ctxloom/approvals/names/state/v1/state.proto",
    "ctxloom/library/state/v1/state.proto",
    "ctxloom/projects/state/v1/state.proto",
    "ctxloom/projects/names/state/v1/state.proto",
    "ctxloom/runs/state/v1/state.proto",
    "ctxloom/runs/distill/state/v1/state.proto",
    "ctxloom/sessions/state/v1/state.proto",
    "ctxloom/sessions/names/state/v1/state.proto",
    "ctxloom/settings/state/v1/state.proto",
    "ctxloom/station/state/v1/state.proto",
    "ctxloom/tree_viewers/state/v1/state.proto",
    "ctxloom/trust/state/v1/state.proto",
];

fn main() -> Result<(), angzarr_build::BuildError> {
    println!("cargo:rerun-if-changed=../../../../proto");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    // protoc's whole set (imports included) lands in `OUT_DIR/angzarr.descriptors`.
    angzarr_build::descriptors(PROTOS, &includes, &[])
}
