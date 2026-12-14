//! What the sessions domains run under, and the daemon's retention default.

use angzarr_embedded::Registry;
use projects::{ProjectAggregate, ProjectNameAggregate};
use sessions::{session_upcaster, NameClaimAggregate, SessionAggregate, SESSION_DOMAIN};

/// The registry the sessions domains run under: the session aggregate and the
/// name claims'.
pub fn registry() -> Registry {
    let mut registry = Registry::new();
    let expected = "the sessions, session-names, projects and project-names domains, each once";
    sessions::register_session(&mut registry, SessionAggregate::default).expect(expected);
    registry
        .upcast_with(SESSION_DOMAIN, session_upcaster())
        .expect(expected);
    sessions::register_name_claim(&mut registry, NameClaimAggregate::default).expect(expected);
    projects::register_project(&mut registry, ProjectAggregate::default).expect(expected);
    projects::register_project_name(&mut registry, ProjectNameAggregate::default).expect(expected);
    registry
}

/// How long a session's transcript is kept after it ended, unless configured
/// (Go: `session_transcript_retention`, 30 days): the daemon's destroy's.
pub const DEFAULT_RETENTION_DAYS: u64 = 30;
