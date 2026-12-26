//! What a hook process of a run's engine is told, in its environment.
//!
//! On the HOST (slice 4 U7, owner ruling s4-Q3): the run's session, by its
//! resource name ([`SESSION_VARIABLE`]), and the run ([`RUN_VARIABLE`]), set
//! by [`name_the_run`]. A hook delivers to the user's daemon, found by its
//! discovery file, with the USER bearer (U2); no host run serves a listener
//! of its own, mints a credential of its own or tells its engine an
//! endpoint, a bearer or a certificate.
//!
//! The env-named arrival ([`ENDPOINT_VARIABLE`], [`BEARER_VARIABLE`],
//! [`TLS_CERT_VARIABLE`], [`hook_environment`], [`Bearer::compose`] and
//! [`Bearer::parse`]) is KEPT for M10b's container arrival (OD-13): a
//! container's hooks cannot read the host's discovery file, so M10b's
//! launcher will tell them where to deliver and with which (per-container)
//! bearer. Nothing on the host calls [`hook_environment`] (a workspace test
//! holds it to M10b's list); flag it as dead code if M10b lands without
//! calling it. Pure: the endpoint URL and the variables are computed from
//! what they are given (the bound port is injected, never read here).
//!
//! A bearer is a SECRET. It reaches the engine's environment and nowhere
//! else: never a log line or an error message ([`Bearer`]'s `Debug` is
//! redacted, [`BearerError`] does not echo what it was given, and
//! [`RedactedEnv`] prints an environment's names and none of its values).

use std::collections::BTreeMap;
use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

use crate::tls::PublicCert;
use crate::token::Token;

/// The variable that names where a hook delivers, `https://<host>:<port>`:
/// kept for M10b's container arrival (OD-13); no host run sets it, and a
/// hook that finds it set delivers there alone, never to the daemon.
pub const ENDPOINT_VARIABLE: &str = "CTXLOOM_ENDPOINT";
/// The variable that holds the bearer of [`ENDPOINT_VARIABLE`]'s listener:
/// the secret. Kept for M10b's container arrival (OD-13); no host run sets
/// it.
pub const BEARER_VARIABLE: &str = "CTXLOOM_BEARER";
/// The variable that names the run (UUID text): not a secret.
pub const RUN_VARIABLE: &str = "CTXLOOM_RUN";
/// The variable that names the incarnation of the session whose run
/// [`RUN_VARIABLE`] names (decimal): a run's root is a hash of it, so a hook
/// that holds a fact for the run (and checks a held fact's book against it)
/// is told it rather than searching for it. Not a secret.
pub const INCARNATION_VARIABLE: &str = "CTXLOOM_INCARNATION";

/// The variable that holds [`ENDPOINT_VARIABLE`]'s listener certificate, the
/// hook's sole trust root: base64 of the DER on one line. Public, not a
/// secret. Kept for M10b's container arrival (OD-13); no host run sets it.
pub const TLS_CERT_VARIABLE: &str = "CTXLOOM_TLS_CERT";

/// The variable that names the run's session by its resource name,
/// `projects/{project}/sessions/{session}` (slice 3, s3-Q3: the ONE variable;
/// `CTXLOOM_SESSION_HARP` is retired): its harp is the name's last segment
/// (a statusline's), the stable id a hook addresses its facts to is the
/// name's UUIDv5 (review finding 6, ruling 87: never read from the session's
/// directory), and ctxloom's MCP server is the session it names. Not a
/// secret; the gate still holds a hook to the session of the run its bearer
/// names.
pub const SESSION_VARIABLE: &str = "CTXLOOM_SESSION";

/// The variable that tells a session's own MCP server how many open children
/// its grant lets it hold (`AgentLaunch.grant.delegation_limit`), so it lists
/// no `child_launch` for a session granted none without reaching the daemon
/// (its tool list is static and its startup waits for nothing). Absent: no
/// grant says otherwise and every tool is listed. Not a secret. The runner's
/// launch context replaces this variable (R6).
pub const DELEGATION_LIMIT_VARIABLE: &str = "CTXLOOM_DELEGATION_LIMIT";

/// The six hook variables. A host run's engine is given its run's own
/// session, run and incarnation and none of the other three
/// ([`name_the_run`]): an inherited value of any of the six is never passed
/// on.
pub const HOOK_VARIABLES: [&str; 6] = [
    ENDPOINT_VARIABLE,
    BEARER_VARIABLE,
    RUN_VARIABLE,
    INCARNATION_VARIABLE,
    TLS_CERT_VARIABLE,
    SESSION_VARIABLE,
];

/// The three variables of the env-named arrival, which no host run tells its
/// engine (slice 4 U7): kept for M10b's container arrival (OD-13).
pub const LISTENER_VARIABLES: [&str; 3] = [ENDPOINT_VARIABLE, BEARER_VARIABLE, TLS_CERT_VARIABLE];

/// The URL a hook process dials for the listener at `host` and `port`:
/// `https://<host>:<port>`. An IPv6 literal is bracketed. Port 0 is a request
/// to bind, never a place to dial: it is refused.
pub fn endpoint_url(host: &str, port: u16) -> Result<String, EndpointError> {
    let url = match host.contains(':') {
        true => format!("https://[{host}]:{port}"),
        false => format!("https://{host}:{port}"),
    };
    match port {
        0 => Err(EndpointError::PortZero { endpoint: url }),
        _ => Ok(url),
    }
}

/// Where an endpoint URL says to dial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dial {
    /// The host, an IPv6 literal without its brackets.
    pub host: String,
    pub port: u16,
}

impl Dial {
    /// The URL a client channel is built from.
    pub fn url(&self) -> String {
        let host = &self.host;
        match host.contains(':') {
            true => format!("https://[{host}]:{}", self.port),
            false => format!("https://{host}:{}", self.port),
        }
    }
}

/// The dial an endpoint URL names: `https://`, a host, a port (not 0) and
/// nothing else. `http://` is [`EndpointError::Plaintext`]: there is no
/// downgrade.
pub fn parse_endpoint(text: &str) -> Result<Dial, EndpointError> {
    let malformed = || EndpointError::Malformed {
        endpoint: text.to_string(),
    };
    let (scheme, rest) = text.split_once("://").ok_or_else(malformed)?;
    let secure = match scheme {
        "http" => false,
        "https" => true,
        "" => return Err(malformed()),
        other
            if other
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) =>
        {
            return Err(EndpointError::Scheme {
                scheme: other.to_string(),
            })
        }
        _ => return Err(malformed()),
    };
    let (host, port) = match rest.strip_prefix('[') {
        Some(bracketed) => {
            let (host, after) = bracketed.split_once(']').ok_or_else(malformed)?;
            (host, after.strip_prefix(':').ok_or_else(malformed)?)
        }
        None => rest.rsplit_once(':').ok_or_else(malformed)?,
    };
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._:".contains(c));
    let port: u16 = port.parse().map_err(|_| malformed())?;
    if !host_ok {
        return Err(malformed());
    }
    match (port, secure) {
        (0, _) => Err(EndpointError::PortZero {
            endpoint: text.to_string(),
        }),
        (_, false) => Err(EndpointError::Plaintext {
            endpoint: text.to_string(),
        }),
        (port, true) => Ok(Dial {
            host: host.to_string(),
            port,
        }),
    }
}

/// Why an endpoint text is not a listener's URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndpointError {
    /// Not `<scheme>://<host>:<port>`.
    Malformed { endpoint: String },
    /// A scheme other than `http` and `https`.
    Scheme { scheme: String },
    /// An `http://` endpoint: the callback is TLS only.
    Plaintext { endpoint: String },
    /// Port 0: a request to bind, never a place to dial.
    PortZero { endpoint: String },
}

impl fmt::Display for EndpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for EndpointError {
    fn code(&self) -> &str {
        match self {
            EndpointError::Malformed { .. } => run_ports_code!("endpoint-malformed"),
            EndpointError::Scheme { .. } => run_ports_code!("endpoint-scheme"),
            EndpointError::Plaintext { .. } => run_ports_code!("endpoint-plaintext"),
            EndpointError::PortZero { .. } => run_ports_code!("endpoint-port-zero"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            EndpointError::Malformed { endpoint }
            | EndpointError::Plaintext { endpoint }
            | EndpointError::PortZero { endpoint } => vec![("endpoint", endpoint.as_str().into())],
            EndpointError::Scheme { scheme } => vec![("scheme", scheme.as_str().into())],
        }
    }
}

/// What kind of holder a bearer names: a run (`r`) or a site (`s`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HolderKind {
    Run,
    Site,
}

impl HolderKind {
    /// The letter a bearer's text starts with.
    pub fn letter(self) -> char {
        match self {
            HolderKind::Run => 'r',
            HolderKind::Site => 's',
        }
    }
}

/// Who a bearer names, before its token is judged: a kind and a root (a
/// run's or a site's, UUID text). The same root under two kinds is two
/// holders.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HolderId {
    pub kind: HolderKind,
    pub root: String,
}

impl HolderId {
    /// The run `root` (UUID text).
    pub fn run(root: &str) -> HolderId {
        HolderId {
            kind: HolderKind::Run,
            root: root.to_string(),
        }
    }

    /// The site `root` (UUID text).
    pub fn site(root: &str) -> HolderId {
        HolderId {
            kind: HolderKind::Site,
            root: root.to_string(),
        }
    }
}

/// A bearer a client presents: the user bearer (T12), the daemon's token
/// alone ([`Bearer::user`]), or a holder's `<kind>.<root>.<64 hexadecimal
/// digits>` ([`Bearer::compose`], [`Bearer::compose_for`], [`Bearer::parse`]),
/// kind `r` for a run and `s` for a site. A run's is minted by the daemon
/// for the runner it hosts. Its `Debug` is redacted; the text comes out only
/// through [`Bearer::expose`], for the one call or environment it is given
/// to.
#[derive(Clone, PartialEq, Eq)]
pub struct Bearer(String);

impl Bearer {
    /// The bearer of `token` for the run named by `run` (UUID text).
    pub fn compose(run: &str, token: &Token) -> Bearer {
        Bearer::compose_for(&HolderId::run(run), token)
    }

    /// The bearer of `token` for `holder`.
    pub fn compose_for(holder: &HolderId, token: &Token) -> Bearer {
        Bearer(format!(
            "{}.{}.{}",
            holder.kind.letter(),
            holder.root,
            &*token.to_text()
        ))
    }

    /// The user bearer (T12): `token`'s 64 hexadecimal digits alone, as the
    /// daemon's discovery file holds it. It names no holder.
    pub fn user(token: &Token) -> Bearer {
        Bearer(token.to_text().to_string())
    }

    /// The holder and token of a bearer's text, or why it holds none. The
    /// refusal does not carry the text.
    pub fn parse(text: &str) -> Result<(HolderId, Token), BearerError> {
        let malformed = || BearerError::Malformed {
            length: text.len() as u64,
        };
        let mut parts = text.splitn(3, '.');
        let (Some(kind), Some(root), Some(secret)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(malformed());
        };
        let kind = match kind {
            "r" => HolderKind::Run,
            "s" => HolderKind::Site,
            _ => return Err(malformed()),
        };
        if root.is_empty() {
            return Err(malformed());
        }
        let token = Token::from_text(secret).map_err(|_| malformed())?;
        Ok((
            HolderId {
                kind,
                root: root.to_string(),
            },
            token,
        ))
    }

    /// The secret text.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Bearer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Bearer(redacted)")
    }
}

/// A bearer text that is not `<kind>.<root>.<token>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BearerError {
    Malformed { length: u64 },
}

impl fmt::Display for BearerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for BearerError {
    fn code(&self) -> &str {
        run_ports_code!("bearer-malformed")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        let BearerError::Malformed { length } = self;
        vec![("length", (*length).into())]
    }
}

/// The variables of the env-named arrival: the endpoint, the bearer, the
/// run, its certificate and its session (its resource name).
///
/// Kept for M10b's container arrival (OD-13): its container launcher tells a
/// container's hooks where to deliver with these. No host run calls it
/// (slice 4 U7; a workspace test holds its callers to M10b's list); flag it
/// as dead code if M10b lands without calling it.
pub fn hook_environment(
    endpoint: &str,
    run: &str,
    session: &str,
    token: &Token,
    cert: &PublicCert,
) -> BTreeMap<String, String> {
    BTreeMap::from([
        (SESSION_VARIABLE.to_string(), session.to_string()),
        (ENDPOINT_VARIABLE.to_string(), endpoint.to_string()),
        (
            BEARER_VARIABLE.to_string(),
            Bearer::compose(run, token).expose().to_string(),
        ),
        (RUN_VARIABLE.to_string(), run.to_string()),
        (
            TLS_CERT_VARIABLE.to_string(),
            crate::tls::cert_to_env_value(cert),
        ),
    ])
}

/// `env` as a HOST run's engine is given it for its hooks (slice 4 U7):
/// every inherited hook variable taken out (one from a session the caller
/// was started inside is never passed on), then the run's own session, by
/// its resource name, run and the run's `incarnation` set. Nothing names an endpoint, a bearer or a
/// certificate, so a hook delivers to the user's daemon (U2). The session's
/// delegation limit, where its launch granted one, is told as
/// [`DELEGATION_LIMIT_VARIABLE`]; an inherited value of it is never passed on.
pub fn name_the_run(
    env: &mut BTreeMap<String, String>,
    run: &str,
    incarnation: u32,
    session: &str,
    delegation_limit: Option<u32>,
) {
    for name in HOOK_VARIABLES
        .into_iter()
        .chain([DELEGATION_LIMIT_VARIABLE])
    {
        env.remove(name);
    }
    if let Some(limit) = delegation_limit {
        env.insert(DELEGATION_LIMIT_VARIABLE.to_string(), limit.to_string());
    }
    env.insert(SESSION_VARIABLE.to_string(), session.to_string());
    env.insert(RUN_VARIABLE.to_string(), run.to_string());
    env.insert(INCARNATION_VARIABLE.to_string(), incarnation.to_string());
}

/// An environment as `Debug` shows it: every variable's name, no value.
pub struct RedactedEnv<'a>(pub &'a BTreeMap<String, String>);

impl fmt::Debug for RedactedEnv<'_> {
    /// The names alone: every value is withheld, whatever its name
    /// (credential values never render; no list of sensitive names to keep).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut map = f.debug_map();
        for name in self.0.keys() {
            map.entry(name, &"<redacted>");
        }
        map.finish()
    }
}

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(EndpointError::Malformed {
            endpoint: "127.0.0.1".to_string(),
        }),
        Box::new(EndpointError::Scheme {
            scheme: "ftp".to_string(),
        }),
        Box::new(EndpointError::Plaintext {
            endpoint: "http://127.0.0.1:9".to_string(),
        }),
        Box::new(EndpointError::PortZero {
            endpoint: "https://127.0.0.1:0".to_string(),
        }),
        Box::new(BearerError::Malformed { length: 3 }),
    ]
}

#[cfg(test)]
#[path = "hook.test.rs"]
mod tests;
