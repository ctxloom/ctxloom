//! The client a request names (owner, 2026-11-18): every request made on a
//! user's behalf carries one `Caller` (`daemon_proto::Carries`), and its
//! `client` says which program asked. The daemon admits a ctxloom program (the
//! CLI, `mcp serve`, a hook) only of its own version: one ctxloom version
//! runs at a time (OD-61/OD-62), so a client of another version is refused
//! `ClientVersionMismatch`, its fix `ctxloom daemon stop`. The one exception
//! is a session's MCP server of an OLDER version ([`run_ports::newer`]): it
//! outlives a reinstall and restart, holds no run, and is admitted, said in
//! the daemon's log with both stamps ([`Admission::said`]). An EDITOR (a
//! separately released extension) is admitted on [`API_REVISION`] instead,
//! refused `ClientApiRevisionMismatch`.
//! A launch runs the client's program for its hooks and leads its engine's
//! `PATH` with the client's directory ([`program_of`]).

use daemon_proto::v1;

use daemon_api_contract::{ApiError, ApiRefusal};

/// The API revision this daemon serves. Bump it on any change that breaks an
/// existing client of the API (a removed or renumbered field, a changed
/// meaning, a removed RPC); additive changes do not bump it. An EDITOR client
/// is admitted when its `Client.api_revision` equals it.
pub const API_REVISION: u32 = 1;

/// How a request was admitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Of the daemon's own stamp, or an editor on its API revision.
    Own,
    /// A session's MCP server of an older version than the daemon's.
    Older { client_version: String },
}

impl Admission {
    /// What the daemon's log says of this admission; none for a client of
    /// its own stamp. `own` is the daemon's stamp.
    pub fn said(&self, own: &str) -> Option<String> {
        match self {
            Admission::Own => None,
            Admission::Older { client_version } => Some(format!(
                "admitted an older session's MCP server: its version {client_version}, this daemon's {own}"
            )),
        }
    }
}

/// Admit a request whose caller is `caller` to the daemon whose stamp is
/// `own`: a client of the same stamp, or a session's MCP server of an older
/// version. A request that names no caller, or a caller no client, names no
/// version, which is not the daemon's. A NEWER client is refused whatever
/// its kind: its daemon is the older one.
pub fn admit(own: &str, caller: Option<&v1::Caller>) -> Result<Admission, ApiError> {
    let client = caller.and_then(|caller| caller.client.as_ref());
    if let Some(editor) = client.filter(|client| client.kind == v1::client::Kind::Editor as i32) {
        return admit_editor(editor).map(|()| Admission::Own);
    }
    let version = client.map_or("", |client| client.version.as_str());
    if version == own {
        return Ok(Admission::Own);
    }
    if client.is_some_and(|client| client.kind == v1::client::Kind::Mcp as i32)
        && run_ports::newer(own, version)
    {
        return Ok(Admission::Older {
            client_version: version.to_string(),
        });
    }
    Err(ApiError::Refused(ApiRefusal::of(
        &v1::ClientVersionMismatch {
            client_version: version.to_string(),
            daemon_version: own.to_string(),
            kind: client.map_or(0, |client| client.kind),
        },
    )))
}

/// An EDITOR is admitted on the API revision it speaks, not the build stamp.
fn admit_editor(editor: &v1::Client) -> Result<(), ApiError> {
    if editor.api_revision == API_REVISION {
        return Ok(());
    }
    Err(ApiError::Refused(ApiRefusal::of(
        &v1::ClientApiRevisionMismatch {
            client_revision: editor.api_revision,
            daemon_revision: API_REVISION,
        },
    )))
}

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
#[path = "admit.test.rs"]
mod tests;
