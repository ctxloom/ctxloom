//! The client a request names (owner, 2026-11-18): every request made on a
//! user's behalf carries one `Caller` (`daemon_proto::Carries`), and its
//! `client` says which program asked and which proto packages it `speaks`.
//! The daemon admits a client by revision, never by build stamp (owner
//! rulings 2026-12-04, O3/O4): every package the client speaks must lie in
//! its family's `[floor, current]` range of the daemon's `accepts`, whatever
//! its kind. A client above a range is refused `ClientRevisionNewer`, below
//! it `ClientRevisionUnliftable`. The stamp only drives the CLI's hand-over.
//! A launch runs the client's program for its hooks and leads its engine's
//! `PATH` with the client's directory ([`program_of`]).

use daemon_proto::v1;

use daemon_api_contract::ApiError;

/// How a request was admitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Every package the client speaks is the daemon's current.
    Own,
    /// A client that speaks `packages` below the daemon's current of their
    /// family: admitted, its messages lifted.
    Lifted { packages: Vec<String> },
}

impl Admission {
    /// What the daemon's log says of this admission; none for a client of
    /// the daemon's current revision.
    pub fn said(&self) -> Option<String> {
        match self {
            Admission::Own => None,
            Admission::Lifted { packages } => Some(format!(
                "admitted a client speaking {}, lifted to this daemon's current",
                packages.join(", ")
            )),
        }
    }
}

/// Admit a request whose caller is `caller` to a daemon whose `accepts` are
/// given. A request that names no caller, or a caller no client, speaks no
/// API and is refused.
pub fn admit(
    accepts: &[v1::PackageRange],
    caller: Option<&v1::Caller>,
) -> Result<Admission, ApiError> {
    let speaks = caller
        .and_then(|caller| caller.client.as_ref())
        .map_or(&[][..], |client| client.speaks.as_slice());
    let lifted = daemon_api_contract::admit(accepts, speaks).map_err(ApiError::Refused)?;
    Ok(match lifted.is_empty() {
        true => Admission::Own,
        false => Admission::Lifted { packages: lifted },
    })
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
