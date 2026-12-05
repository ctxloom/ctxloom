//! The client a request names (owner, 2026-11-18): every request made on a
//! user's behalf carries one `Caller` (`daemon_proto::Carries`), and its
//! `client` says which program asked. A launch runs the client's program for
//! its hooks and leads its engine's `PATH` with the client's directory
//! ([`program_of`]). Which packages a client offers is judged by its
//! `ctxloom-api` request header, never by its stamp or its `Caller`
//! (`daemon_api_contract::negotiate`).

use daemon_proto::v1;

/// The program a launch asked by `client` runs (its hooks, its statusline)
/// and leads its engine's `PATH` with: the client's, when it names one; none,
/// the daemon's own.
pub fn program_of(client: Option<&v1::Client>) -> Option<daemon_application::Program> {
    client
        .filter(|client| {
            client.kind != v1::client::Kind::Editor as i32 && !client.program.is_empty()
        })
        .map(|client| daemon_application::Program {
            name: client.program.clone(),
            dir: client.program_dir.clone(),
        })
}

#[cfg(test)]
#[path = "program.test.rs"]
mod tests;
