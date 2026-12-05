//! The stream's name, root and key.

/// The domain's name: its streams' `Cover.domain`.
pub const DISTILL_RUN_DOMAIN: &str = "distill-run";

/// The stream root of the distill request `request_id`: the UUIDv5 of
/// `distill-run/<request_id>` in ctxloom's one namespace.
pub fn distill_run_root(request_id: &str) -> angzarr_embedded::v1::Uuid {
    angzarr_embedded::v1::Uuid::from_bytes(
        *sessions::root_of(&format!("distill-run/{request_id}")).as_bytes(),
    )
}

/// The external id of the fact that the distiller of `request_id` was handed:
/// `distill-run:<request_id>`.
pub fn distill_run_key(request_id: &str) -> String {
    format!("distill-run:{request_id}")
}
