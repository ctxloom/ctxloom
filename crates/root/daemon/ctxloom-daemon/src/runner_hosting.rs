//! The runner service, mounted beside the daemon's own on its one listener
//! (design section 14), its transport admitting the user's bearer or a runner
//! the runner gate judges. It serves two kinds of client: a terminal run's
//! client, fed what its run owes it from the run feed projection; and each
//! driven child's runner of an engine a runner hosts, a `ctxloom runner`
//! process.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use credentials::OsTokenSource;
use daemon_api::{MessageTexts, Pending as Pinned};
use daemon_api_grpc::{ControlEvents, CoordinatedWrites, Registry, RunnerServer};
use daemon_application::StoreHolderRecords;
use daemon_proto::runner::service::runner_service_server::RunnerServiceServer;
use file_system::Fs;
use hook_listener::Beside;
use runs_application::{ChildEvidence, ChildPlans, HolderGate, RunFacts, RunGate};

use crate::serve::CoreEdge;

/// Whether this daemon hosts its driven children under runners: always.
pub(crate) fn hosting_runners(_: &process_env::EnvSnapshot) -> bool {
    true
}

/// A runner's child launches: none is planned yet. A runner sends none in
/// this step (its agent's tools reach the daemon as they always have), so
/// the gate refuses any it is sent.
struct NoChildPlans;

impl ChildPlans for NoChildPlans {
    fn plan(&self, _: &RunFacts, _: &sessions::LaunchChild) -> Option<ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &RunFacts) -> Option<runs_application::OwnerPlace> {
        None
    }
}

/// What a runner's control stream says to the daemon. The stream itself is the
/// runner's liveness: while it is open the run's runner holder is alive, and
/// when it ends the lease's time starts ([`daemon_application::Liveness`]).
/// What it says beside that is not acted on yet: its flushes are R5's
/// (adoption), and an order's answer is the fact its runner records.
struct Heard {
    liveness: Option<Arc<daemon_application::Liveness>>,
}

impl ControlEvents for Heard {
    fn holding(self: Arc<Self>, run: &str) -> Option<Box<dyn std::any::Any + Send>> {
        let liveness = self.liveness.as_ref()?;
        let holder = daemon_application::runner_holder(run);
        Some(Box::new(liveness.holding(run, &holder)))
    }
    fn alive(&self, _: &str) {}
    fn applied(&self, _: &str, _: &daemon_proto::runner::Applied) {}
    fn flushed(&self, _: &str) {}
}

/// The text of the messages a run's turns name, read from the delivery model's
/// message rows (the run-queue rows carry ids alone). A terminal
/// run's client gets it framed as a hook frames a message, its sender named by
/// the session index; a driven child gets the message's own text, as its
/// engine is given any message.
#[derive(Clone)]
struct SentTexts {
    delivery: delivery::DeliveryModel,
    index: session_index::SessionIndexes,
}

impl MessageTexts for SentTexts {
    fn text<'a>(
        &'a self,
        session: &'a str,
        message_id: &'a str,
        retry: bool,
    ) -> Pinned<'a, Option<String>> {
        let (delivery, index) = (self.delivery.clone(), self.index.clone());
        let (session, id) = (session.to_string(), message_id.to_string());
        Box::pin(async move {
            // One model's lock at a time, on the blocking side.
            held_projection::blocking_side::spawn_blocking(move || {
                let message = delivery.delivery().sent(&session, &id).cloned()?;
                let driven = index
                    .index()
                    .find_by_id(&session)
                    .is_some_and(|record| record.owner.is_some());
                let sender = message
                    .sender
                    .as_ref()
                    .map(|sender| index.index().name_of_ref(sender))
                    .unwrap_or_default();
                text_for(driven, message, sender, retry)
            })
            .await
            .ok()
            .flatten()
        })
    }
}

/// What the engine is told, ahead of a message's own text, when the message is a retry of a turn
/// that was lost partway.
const RETRY_LINE: &str = "This message is a retry: the turn that carried it was lost partway, so some of its work may already be done. Check before redoing it.";

/// What a run's client is fed for `message`: its own text for a driven
/// child, a terminal's framed as a hook frames it (`sender` named); none when
/// there is nothing to feed. A `retry` of a lost turn says so ahead of the text.
fn text_for(
    driven: bool,
    message: delivery::PendingMessage,
    sender: String,
    retry: bool,
) -> Option<String> {
    let empty = message.text.is_empty();
    let message = match retry {
        true => delivery::PendingMessage {
            text: format!("{RETRY_LINE}\n\n{}", message.text),
            ..message
        },
        false => message,
    };
    if driven {
        return Some(message.text).filter(|_| !empty);
    }
    let hook = setup_application::HookMessage {
        id: message.message_id,
        delivery: sessions::delivery_word(message.delivery).to_string(),
        text: message.text,
        sender,
        in_reply_to: message.in_reply_to,
    };
    let framed = setup_application::messages_context(
        std::slice::from_ref(&hook),
        &[hook.delivery.as_str()],
        "",
        setup_application::HOOK_CONTEXT_BUDGET,
    );
    Some(framed.context).filter(|context| !context.is_empty())
}

/// The runners of this daemon: the gate that judges their bearers, the
/// registry of those attached, and what a terminal run's client is fed from.
pub(crate) struct Runners {
    pub gate: Arc<RunGate>,
    /// The holder gate the runner service admits its writes by (a run, or a
    /// station acting for one); `gate` is its run view.
    holders: HolderGate,
    pub registry: Arc<Registry>,
    edge: Arc<CoreEdge>,
    feed: Option<(delivery::DeliveryModel, SentTexts)>,
    /// Whether the daemon also hosts its driven children under runners.
    hosting: bool,
    /// The daemon's liveness, which a runner's open stream keeps.
    liveness: Option<Arc<daemon_application::Liveness>>,
}

impl Runners {
    /// The runners of the daemon whose core's edge is `edge`, serving the
    /// terminal runs from `kept`'s delivery model; they also host the driven
    /// children when the switch in `env` says so.
    pub(crate) fn switched(
        env: &process_env::EnvSnapshot,
        edge: &Arc<CoreEdge>,
        kept: &crate::Projectors,
        liveness: &Arc<daemon_application::Liveness>,
    ) -> Runners {
        let mut runners = Runners::over(edge);
        runners.liveness = Some(Arc::clone(liveness));
        runners.hosting = hosting_runners(env);
        runners.feed = match (&kept.delivery, &kept.index) {
            (Some(delivery), Some(index)) => Some((
                delivery.clone(),
                SentTexts {
                    delivery: delivery.clone(),
                    index: index.clone(),
                },
            )),
            _ => None,
        };
        runners
    }

    /// Whether this daemon hosts its driven children under runners.
    pub(crate) fn hosting(&self) -> bool {
        self.hosting
    }

    /// The runners of the daemon whose core's edge is `edge`: their records
    /// read from its store, so a runner is judged by what its run recorded.
    pub(crate) fn over(edge: &Arc<CoreEdge>) -> Runners {
        // The holder gate over the store's records; the run-facing
        // listeners take its run view, which judges a run by the very code
        // the holder gate runs for it.
        let holders = HolderGate::new(
            Arc::new(StoreHolderRecords::new(Arc::clone(edge))),
            Arc::new(NoChildPlans),
            Arc::new(OsTokenSource),
        );
        Runners {
            gate: Arc::new(holders.run_gate()),
            holders,
            registry: Arc::new(Registry::default()),
            edge: Arc::clone(edge),
            feed: None,
            hosting: false,
            liveness: None,
        }
    }

    /// The runner service, beside the daemon's own on its listener, every call
    /// judged by the `ctxloom-api` offer it carries as the daemon API's are
    /// (`calls` hear what was agreed): a runner of another build that does not
    /// offer packages this daemon accepts is refused, typed, on its attach.
    pub(crate) fn served(&self, calls: Arc<dyn daemon_api::Calls>) -> Beside {
        let writes = CoordinatedWrites::new(Arc::clone(&self.edge), self.holders.clone());
        let server = RunnerServer::new(
            Arc::clone(&self.gate),
            Arc::clone(&self.registry),
            Arc::new(Heard {
                liveness: self.liveness.clone(),
            }),
            Arc::new(writes),
        );
        let server = match &self.feed {
            Some((owed, texts)) => {
                server.with_feed(Arc::new(owed.clone()), Arc::new(texts.clone()))
            }
            None => server,
        };
        Beside::new(daemon_api_grpc::negotiated(
            RunnerServiceServer::new(server),
            calls,
        ))
    }

    /// What spawns each child's runner process: the binary `program`'s
    /// runner verb, its directory under `dir`, told to reach the daemon at
    /// `reach`, started with `env`.
    pub(crate) fn hosts(
        self,
        fs: &Arc<dyn Fs>,
        (program, dir): (PathBuf, PathBuf),
        reach: ctxloom_compose::daemon::DaemonReach,
        env: Vec<(OsString, OsString)>,
    ) -> ctxloom_compose::daemon::ProcessHosts {
        ctxloom_compose::daemon::ProcessHosts {
            registry: self.registry,
            fs: Arc::clone(fs),
            program,
            dir,
            reach,
            env,
            outage: ctxloom_compose::daemon::Outage::default(),
        }
    }
}

#[cfg(test)]
#[path = "runner_hosting.test.rs"]
mod tests;
