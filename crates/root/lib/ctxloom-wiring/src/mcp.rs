//! `ctxloom mcp serve` composed (slice 3, T20): ctxloom's MCP server over
//! the session the engine's environment names (`CTXLOOM_SESSION`, s3-Q3),
//! reaching the user's daemon as every client does (its discovery file
//! under ctxloom's home, `CTXLOOM_DATA_DIR`; one spawned and waited for when
//! none serves, S16), but NEVER stopping one (OD-3: a daemon of another
//! version is a typed refusal of the call, never stopped under the
//! sessions it hosts).

use std::future::Future;
use std::io::Write as _;
use std::sync::Arc;

use cli_support::Exit;
use ctxloom_cli::Failure;
use daemon_api_client::{Caller, Daemons, Unreached};
use presentation::Catalog;
use process_env::EnvSnapshot;

use crate::Wiring;

/// The noun the verb joins.
pub const NOUN: &str = "mcp";

/// Whether `noun verb` is `mcp serve`.
pub fn is_serve(noun: &str, verb: &str) -> bool {
    noun == NOUN && verb == mcp_server::VERB
}

/// `mcp serve`: this process serves the session `CTXLOOM_SESSION` names
/// until its input ends. With none named it is refused (exit 48), never
/// served as the user.
pub fn serve(
    env: &Arc<EnvSnapshot>,
    stamp: &str,
    wakes: bool,
    out: &mut dyn std::io::Write,
) -> Result<Exit, Failure> {
    let Some(session) = env.non_empty(run_ports::SESSION_VARIABLE) else {
        return Err(Failure::new(
            mcp_server::McpError::NoSession {
                variable: run_ports::SESSION_VARIABLE.to_string(),
            },
            Exit::REFUSED,
        ));
    };
    let session = session.to_string_lossy().into_owned();
    let wiring = Wiring::new(Arc::clone(env)).map_err(|e| Failure::new(e, Exit::FAILED))?;
    let fs = wiring.fs();
    let backoff = crate::daemon::Reach::new(&wiring, stamp).backoff();
    // `child_launch`'s `project`: relative to the session's own project
    // root, `CTXLOOM_ROOT` (step 8 Q-C), never the engine's working
    // directory, which may be a scratch checkout; none set, the server's.
    let base = env
        .non_empty(run_ports::ROOT_VARIABLE)
        .map(std::path::PathBuf::from)
        .or_else(|| env.cwd().ok())
        .unwrap_or_default();
    let resolver = crate::daemon::project_resolver(&wiring, base);
    let outbox = outbox(&wiring, stamp);
    let caller = Caller::new(
        SessionReach {
            wiring: Arc::new(wiring),
            stamp: stamp.to_string(),
        },
        &session,
        crate::daemon::caller_of(env, daemon_proto::v1::client::Kind::Mcp, stamp),
        Box::new(crate::daemon::request_id),
    )
    // `child_launch` names a child that names none (slice 4 U3).
    .map(|caller| {
        caller
            .naming(Box::new(crate::session_name))
            .resolving(resolver)
            // Keyed writes that find no daemon wait in the session's hold.
            .outboxed(outbox)
    })
    .map_err(|e| {
        let exit = cli_support::ExitClass::exit(&e);
        Failure::new(e, exit)
    })?;
    let catalog = tool_catalog().map_err(|e| {
        Failure::new(
            mcp_server::McpError::Failed {
                detail: e.to_string(),
            },
            Exit::FAILED,
        )
    })?;
    let told = env
        .non_empty(run_ports::DELEGATION_LIMIT_VARIABLE)
        .map(|value| value.to_string_lossy().into_owned());
    let catalog = Arc::new(catalog);
    let said = Arc::clone(&catalog);
    let server = mcp_server::Server::new(caller, stamp)
        .saying(Box::new(move |d| said.message(d)))
        .granted(delegation_limit_of(told.as_deref()));
    // A hosted child is fed its messages as turns, never as elements.
    let server = if wakes {
        server
    } else {
        server.without_message_notes()
    };
    // The terminal wake: where its engine exported a way to wake it to this
    // server (its engine started it), the server keeps its session awake.
    let exported = |name: &str| {
        env.non_empty(name)
            .map(|value| value.to_string_lossy().into_owned())
    };
    let run_client = env.non_empty(run_ports::RUN_CLIENT_VARIABLE).is_some();
    let server = match terminal_poster(wakes, &exported, run_client, fs) {
        Some(post) => server.waking(mcp_server::wake::Wakes {
            post,
            mint: Box::new(nonce),
            backoff,
            // Stdout is the protocol's: a wake not issued is said on stderr.
            log: Box::new(move |wake, why| {
                let _ = writeln!(
                    std::io::stderr(),
                    "ctxloom: {wake} not issued: {}: {}",
                    why.code(),
                    catalog.message(why)
                );
            }),
        }),
        None => server,
    };
    mcp_server::serve(server, out).map_err(|e| Failure::new(e, Exit::FAILED))?;
    Ok(Exit::OK)
}

/// The terminal wake's poster of this server, if it has one: only a server
/// constructed with it (a terminal session's, `wakes`) has one, a hosted
/// child's deliveries being the daemon's, and only where its engine exported
/// a way to wake it.
///
/// A run whose client is fed by the daemon (`run_client`: every terminal with
/// an engine feed sets the variable) posts its own turns:
/// this server posts none beside it, or each message would start two. A
/// claude terminal with no run client, which claude exports its socket to all
/// the same, is woken here: nothing else would.
fn terminal_poster(
    wakes: bool,
    exported: &dyn Fn(&str) -> Option<String>,
    run_client: bool,
    fs: Arc<dyn file_system::Fs>,
) -> Option<Arc<dyn daemon_api_client::AgentFeed>> {
    if !wakes || run_client {
        return None;
    }
    run_ports::wake_of(
        &[
            &engine_claude::TerminalWake,
            &engine_opencode::TerminalWake::new(fs),
        ],
        exported,
    )
}

/// The delegation limit the session's grant names, as the daemon told it in
/// [`run_ports::DELEGATION_LIMIT_VARIABLE`]: none where nothing is told (no
/// grant says otherwise, every tool is listed). A value that is no count fails
/// CLOSED, as the aggregate's own limit does: it grants none.
fn delegation_limit_of(told: Option<&str>) -> Option<u32> {
    told.map(|text| text.trim().parse().unwrap_or(0))
}

/// Where this session's keyed writes wait when no daemon can be reached:
/// the session's hold under the home, as its hooks' facts are held, so the
/// next hook or command that reaches a daemon delivers them in order.
fn outbox(wiring: &Wiring, stamp: &str) -> daemon_api_client::Outbox {
    daemon_api_client::Outbox::new(
        Arc::new(fact_spool::Spool::at_home(wiring.fs(), wiring.home())),
        stamp,
        ctxloom_compose::daemon::own_offer(wiring.env()),
        ctxloom_compose::capture::held_at,
    )
}

/// A wake's nonce: the random tail of a fresh v7 id, 16 hex digits.
fn nonce() -> String {
    let id = uuid::Uuid::now_v7().simple().to_string();
    id[id.len() - run_ports::NONCE_DIGITS..].to_string()
}

/// The messages a tool's error is said in: the wiring's sources, which hold
/// every crate a call can come to (the daemon's client and its refusals,
/// the sessions domain's, the server's own).
pub fn tool_catalog() -> Result<Catalog, presentation::CatalogError> {
    Catalog::en_us(&crate::catalog_sources())
}

/// The user's daemon as a session's MCP server reaches it: the CLI's reach
/// (S14, S16), owned, so the server holds it for its life; a daemon of
/// another version is refused, never stopped (OD-3).
struct SessionReach {
    wiring: Arc<Wiring>,
    stamp: String,
}

impl SessionReach {
    /// `call` over this reach, run on the runtime's blocking pool: the
    /// reach's waits (a health probe, the pause between looks for a daemon
    /// that is starting, up to `CTXLOOM_DAEMON_WAIT`) block their thread,
    /// and the server's runtime has two workers, which a wait would hold
    /// for its whole length. Its awaits are driven from the pool's thread,
    /// on the runtime's own drivers.
    async fn off_the_workers<T: Send + 'static>(
        &self,
        call: impl FnOnce(crate::daemon::Reach<'_>) -> std::pin::Pin<Box<dyn Future<Output = T> + '_>>
            + Send
            + 'static,
    ) -> T {
        let (wiring, stamp) = (Arc::clone(&self.wiring), self.stamp.clone());
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            let reach = crate::daemon::Reach::new(&wiring, &stamp).never_stopping();
            runtime.block_on(call(reach))
        })
        .await
        .unwrap_or_else(|gone| std::panic::resume_unwind(gone.into_panic()))
    }
}

impl Daemons for SessionReach {
    type Api = daemon_client::DaemonClient;

    async fn serving(&self) -> Result<Option<daemon_client::DaemonClient>, Unreached> {
        self.off_the_workers(|reach| Box::pin(async move { reach.serving().await }))
            .await
    }

    async fn reach(&self) -> Result<daemon_client::DaemonClient, Unreached> {
        self.off_the_workers(|reach| Box::pin(async move { reach.reach().await }))
            .await
    }
}

#[cfg(test)]
#[path = "mcp.test.rs"]
mod tests;
