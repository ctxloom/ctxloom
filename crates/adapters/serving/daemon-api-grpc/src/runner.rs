//! The daemon's side of the runner protocol's control stream (design 3.2):
//! the `RunnerService`'s `Attach`, and the registry of the runners attached
//! to this daemon. Its Turn stream is [`turn`]'s.
//!
//! A runner is admitted by its attach key alone ([`RunGate`]): the key's
//! digest is on the run's record, so a daemon built after a restart admits
//! the runner that redials it. The registry is per daemon life and holds the
//! one live sender per run, nothing recorded: what a daemon says to a runner
//! cites a recorded fact, and the registry only carries it (a channel sender
//! belongs in a serving adapter, never in the application).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use angzarr_coordinator::{Arrival, Credential, Gate, Unauthenticated};
use angzarr_coordinator_grpc::{bearer, status_of};
use coded_diagnostic::{Arg, Diagnostic};
use daemon_api::{
    Backlogged, HelloMissing, Infrastructure, MessageTexts, NotAttached, OpenMissing, RunOwed,
};
use daemon_proto::runner::service::runner_service_server::RunnerService;
use daemon_proto::runner::{
    attach_request, attach_response, turn_request, Applied, AttachRequest, AttachResponse, Cause,
    Close, Dismiss, DismissReason, LaunchContext, RecordRequest, RecordResponse, SendRequest,
    SendResponse, TurnReady, TurnRef, TurnRequest, TurnResponse, Welcome,
};
use runs_application::{RunGate, Runner};
use tokio::sync::mpsc;
use tonic::codegen::tokio_stream::wrappers::ReceiverStream;
use tonic::codegen::{tokio_stream::StreamExt, BoxStream};
use tonic::{Request, Response, Status, Streaming};

/// How many control messages may wait unread by a runner before the daemon
/// refuses to queue another: it never blocks on a runner.
const CONTROL_BACKLOG: usize = 64;

#[path = "runner_turn.rs"]
mod turn;

#[path = "runner_writes.rs"]
mod writes;

/// How long a terminal client has to end its TUI after a stop is owed.
const STOP_GRACE_SECONDS: i64 = 5;

pub(crate) use writes::denied_status;
pub use writes::{CoordinatedWrites, RunnerWrites};

/// What a runner's control stream tells the daemon, after the daemon has
/// admitted it. Nothing is recorded by receiving it; what the daemon learns
/// durably, the runner wrote as a fact.
pub trait ControlEvents: Send + Sync {
    /// The runner's `Attach` stream is open for `run`: what it returns is
    /// held for as long as the stream lives, and dropped when it ends, so the
    /// daemon's liveness of the run is the stream's. The default holds
    /// nothing.
    fn holding(self: Arc<Self>, run: &str) -> Option<Box<dyn std::any::Any + Send>> {
        let _ = run;
        None
    }
    /// The runner said it is alive (`Alive`).
    fn alive(&self, run: &str);
    /// The runner acted on control message `applied.number`.
    fn applied(&self, run: &str, applied: &Applied);
    /// The runner's outbox emptied.
    fn flushed(&self, run: &str);
}

/// A message could not be sent to a runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsent {
    NotAttached(NotAttached),
    Backlogged(Backlogged),
}

impl Unsent {
    fn inner(&self) -> &dyn Diagnostic {
        match self {
            Unsent::NotAttached(inner) => inner,
            Unsent::Backlogged(inner) => inner,
        }
    }
}

impl fmt::Display for Unsent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for Unsent {}

impl Diagnostic for Unsent {
    fn code(&self) -> &str {
        self.inner().code()
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        self.inner().args()
    }
}

struct Entry {
    epoch: u64,
    /// The number of the last message sent down: control messages are
    /// numbered from 1 per run per daemon life.
    sent: u64,
    sender: mpsc::Sender<AttachResponse>,
}

#[derive(Default)]
struct Table {
    next_epoch: u64,
    runs: BTreeMap<String, Entry>,
    /// The launch context offered for each run: sent to its runner on every
    /// attach whose `Hello` holds another incarnation's, or none.
    contexts: BTreeMap<String, LaunchContext>,
}

impl Table {
    /// Send `kind` down the control stream of the runner of `run`, and the
    /// number it was given.
    fn send_down(&mut self, run: &str, kind: attach_response::Kind) -> Result<u64, Unsent> {
        let entry = self.runs.get_mut(run).ok_or_else(|| {
            Unsent::NotAttached(NotAttached {
                run: run.to_string(),
            })
        })?;
        let number = entry.sent + 1;
        let message = AttachResponse {
            number,
            kind: Some(kind),
        };
        match entry.sender.try_send(message) {
            Ok(()) => {
                entry.sent = number;
                Ok(number)
            }
            Err(mpsc::error::TrySendError::Full(_)) => Err(Unsent::Backlogged(Backlogged {
                run: run.to_string(),
            })),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(Unsent::NotAttached(NotAttached {
                run: run.to_string(),
            })),
        }
    }
}

/// A reserved place on a runner's control stream ([`Registry::reserve`]).
pub(crate) struct Slot {
    permit: mpsc::OwnedPermit<AttachResponse>,
    run: String,
}

impl Slot {
    /// Send `kind` into the reserved place, numbered as a send would.
    pub(crate) fn send(self, registry: &Registry, kind: attach_response::Kind) {
        let mut table = registry.table.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = table.runs.get_mut(&self.run) {
            let number = entry.sent + 1;
            entry.sent = number;
            self.permit.send(AttachResponse {
                number,
                kind: Some(kind),
            });
        }
    }
}

/// The runners attached to this daemon, by run (UUID text), and their turns.
#[derive(Default)]
pub struct Registry {
    table: Mutex<Table>,
}

/// One runner's place in the registry: while it is held the runner is
/// attached, unless a later attach of the same run took its place.
pub struct Attachment {
    registry: Arc<Registry>,
    run: String,
    epoch: u64,
}

impl Drop for Attachment {
    fn drop(&mut self) {
        let mut table = self
            .registry
            .table
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if table
            .runs
            .get(&self.run)
            .is_some_and(|e| e.epoch == self.epoch)
        {
            table.runs.remove(&self.run);
        }
    }
}

impl Registry {
    /// Attach the runner of `run`, replacing an earlier attach of it (the
    /// last to attach holds; the earlier stream ends). The receiver is what
    /// the runner's stream reads.
    pub fn attach(self: &Arc<Self>, run: &str) -> (Attachment, mpsc::Receiver<AttachResponse>) {
        let (sender, receiver) = mpsc::channel(CONTROL_BACKLOG);
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.next_epoch += 1;
        let epoch = table.next_epoch;
        table.runs.insert(
            run.to_string(),
            Entry {
                epoch,
                sent: 0,
                sender,
            },
        );
        let attachment = Attachment {
            registry: Arc::clone(self),
            run: run.to_string(),
            epoch,
        };
        (attachment, receiver)
    }

    /// Offer `context` to the runner of `run`, the context of the
    /// incarnation it hosts: sent on each attach whose `Hello` does not hold
    /// it, replacing an earlier offer.
    pub fn offer(&self, run: &str, context: LaunchContext) {
        self.table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contexts
            .insert(run.to_string(), context);
    }

    /// The context offered to `run`'s runner, unless its runner holds that
    /// incarnation's already (`held`, from its `Hello`).
    fn owed(&self, run: &str, held: &str) -> Option<LaunchContext> {
        self.table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contexts
            .get(run)
            .filter(|context| context.incarnation != held)
            .cloned()
    }

    /// Whether the runner of `run` is attached.
    pub fn is_attached(&self, run: &str) -> bool {
        self.table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .runs
            .contains_key(run)
    }

    /// Reserve a place on the control stream of the runner of `run`, so what
    /// is sent into it later cannot be refused: for a message the daemon may
    /// only record after it is sure to tell it (a clear is recorded handed
    /// before it is told, and a record whose tell failed is lost for good).
    /// Never waits: a runner that is not attached, or has not read what it was
    /// sent, is refused.
    pub(crate) fn reserve(&self, run: &str) -> Result<Slot, Unsent> {
        let table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        let entry = table.runs.get(run).ok_or_else(|| {
            Unsent::NotAttached(NotAttached {
                run: run.to_string(),
            })
        })?;
        match entry.sender.clone().try_reserve_owned() {
            Ok(permit) => Ok(Slot {
                permit,
                run: run.to_string(),
            }),
            Err(mpsc::error::TrySendError::Full(_)) => Err(Unsent::Backlogged(Backlogged {
                run: run.to_string(),
            })),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(Unsent::NotAttached(NotAttached {
                run: run.to_string(),
            })),
        }
    }

    /// Send `kind` down the control stream of the runner of `run`, and the
    /// number it was given. Never waits: a runner that is not attached, or has
    /// not read what it was sent, is refused and the caller keeps the work.
    pub fn send(&self, run: &str, kind: attach_response::Kind) -> Result<u64, Unsent> {
        self.table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send_down(run, kind)
    }
}

/// The `RunnerService` of the daemon: the runners' bearers behind
/// [`RunGate`], the attached runners in [`Registry`], their writes through
/// [`RunnerWrites`].
pub struct RunnerServer {
    gate: Arc<RunGate>,
    registry: Arc<Registry>,
    events: Arc<dyn ControlEvents>,
    writes: Arc<dyn RunnerWrites>,
    feeding: Option<Feeding>,
}

/// What serves a terminal run from the run feed projection: what the run
/// owes its client, and the text of the messages a turn names.
#[derive(Clone)]
pub(crate) struct Feeding {
    pub(crate) owed: Arc<dyn RunOwed>,
    pub(crate) texts: Arc<dyn MessageTexts>,
    /// The turns whose fed record failed, to be told to their runner again.
    pub(crate) retell: Arc<turn::Retell>,
}

/// The attach key a request presents, as the gate's credential; none when
/// it presents no bearer.
fn presented(metadata: &tonic::metadata::MetadataMap) -> Result<Credential, Status> {
    let presented = bearer(metadata)
        .ok()
        .flatten()
        .ok_or_else(|| status_of(&Unauthenticated.coded()))?;
    Ok(Credential::bearer(presented.secret().as_bytes()))
}

/// The run a station says it acts for ([`runs_application::ACTING_FOR_METADATA`]):
/// request metadata the gate reads, never the body; none when absent. A value
/// that is not text is unauthenticated, as a bearer that is not.
fn acting_for(metadata: &tonic::metadata::MetadataMap) -> Result<Option<String>, Status> {
    metadata
        .get(runs_application::ACTING_FOR_METADATA)
        .map(|value| {
            value
                .to_str()
                .map(str::to_string)
                .map_err(|_| status_of(&Unauthenticated.coded()))
        })
        .transpose()
}

impl RunnerServer {
    pub fn new(
        gate: Arc<RunGate>,
        registry: Arc<Registry>,
        events: Arc<dyn ControlEvents>,
        writes: Arc<dyn RunnerWrites>,
    ) -> RunnerServer {
        RunnerServer {
            gate,
            registry,
            events,
            writes,
            feeding: None,
        }
    }

    /// Serve the terminal runs from the run feed: a client attaching is told
    /// what its run owes it after its `Hello.resume_after`, as the feed
    /// moves, and each turn it opens is fed message by message; what it
    /// answers is recorded fed, keyed by the turn's sequence. A run the feed
    /// does not know as terminal is served as before.
    pub fn with_feed(
        mut self,
        owed: Arc<dyn RunOwed>,
        texts: Arc<dyn MessageTexts>,
    ) -> RunnerServer {
        self.feeding = Some(Feeding {
            owed,
            texts,
            retell: Arc::default(),
        });
        self
    }

    /// Who the request presents: the runner its attach key admits, or the
    /// runner its not yet exchanged bootstrap token is of.
    async fn admitted(
        &self,
        request: &Request<Streaming<AttachRequest>>,
    ) -> Result<(Runner, Credential, bool), Status> {
        let unauthenticated = || status_of(&Unauthenticated.coded());
        let credential = presented(request.metadata())?;
        if let Ok(principal) = self
            .gate
            .identify(Arrival::Loopback, Some(&credential))
            .await
        {
            return Ok((principal.identity().clone(), credential, false));
        }
        let runner = self
            .gate
            .bootstrap(&credential)
            .await
            .map_err(|_| unauthenticated())?;
        Ok((runner, credential, true))
    }
}

/// Resolves once the feed moved past `since`; never, with no feed.
async fn moved(feeding: &Option<Feeding>, since: Option<u64>) {
    match (feeding, since) {
        (Some(feeding), Some(since)) => {
            feeding.owed.changed(since).await;
        }
        _ => std::future::pending().await,
    }
}

/// The retell of a run's control stream: the shared one, and the wake of this stream.
type Retelling = Option<(Arc<turn::Retell>, Arc<tokio::sync::Notify>)>;

/// One attached runner's control stream, followed until it ends: what it says is heard, and what
/// the run owes is told as the feed moves.
struct Following {
    events: Arc<dyn ControlEvents>,
    feeding: Option<Feeding>,
    registry: Arc<Registry>,
    run: String,
    told: Told,
    acting: Acting,
    retell: Retelling,
    incoming: Streaming<AttachRequest>,
    attachment: Attachment,
}

impl Following {
    async fn follow(self) {
        let Following {
            events,
            feeding,
            registry,
            run,
            mut told,
            acting,
            retell,
            mut incoming,
            attachment,
        } = self;
        // The stream is the runner's liveness: held until this task, which
        // reads it, ends.
        let _alive = Arc::clone(&events).holding(&run);
        loop {
            // Read before the list: a change between them is not lost.
            let position = feeding.as_ref().map(|feeding| feeding.owed.position());
            if let Some((retell, _)) = &retell {
                told.again(retell.take(&run));
            }
            if let Some(feeding) = &feeding {
                if tell_owed(feeding, &acting, &registry, &run, &mut told)
                    .await
                    .is_err()
                {
                    break;
                }
            }
            tokio::select! {
                message = incoming.message() => match message {
                    Ok(Some(message)) => match message.kind {
                        Some(attach_request::Kind::Alive(_)) => events.alive(&run),
                        Some(attach_request::Kind::Applied(applied)) => {
                            events.applied(&run, &applied);
                        }
                        Some(attach_request::Kind::Flushed(_)) => events.flushed(&run),
                        Some(attach_request::Kind::Hello(_)) | None => {}
                    },
                    _ => break,
                },
                () = moved(&feeding, position) => {}
                () = retold(&retell) => {}
            }
        }
        if let Some((retell, wake)) = &retell {
            retell.forget(&run, wake);
        }
        drop(attachment);
    }
}

/// Resolves when a turn of the run is due to be told again; never, with no feed.
async fn retold(retell: &Retelling) {
    match retell {
        Some((_, wake)) => wake.notified().await,
        None => std::future::pending().await,
    }
}

/// What the control stream acts with: the runner's own write path and its
/// attach key, the credential its records are made under.
pub(crate) struct Acting {
    pub(crate) writes: Arc<dyn RunnerWrites>,
    pub(crate) credential: Credential,
}

/// What a client was told of its run: where it resumed, the last sequence told, and the count of
/// refusals each turn was told at. An item the engine refused is owed again at its own sequence,
/// below the last told, with one more refusal: that is told again, once for each refusal.
#[derive(Default)]
pub(crate) struct Told {
    after: u64,
    last: u64,
    at: std::collections::BTreeMap<u64, u32>,
    /// The turns to tell again whatever was told: their fed record failed, so nothing was handed
    /// and the feed still owes them.
    again: std::collections::BTreeSet<u64>,
}

impl Told {
    /// A client that handled everything up to `after` (0: nothing).
    pub(crate) fn after(after: u64) -> Told {
        Told {
            after,
            last: after,
            at: std::collections::BTreeMap::new(),
            again: std::collections::BTreeSet::new(),
        }
    }

    /// `turns` are to be told again, though they were told.
    pub(crate) fn again(&mut self, turns: impl IntoIterator<Item = u64>) {
        self.again.extend(turns);
    }

    fn owes(&self, sequence: u64, attempts: u32) -> bool {
        if self.again.contains(&sequence) {
            return true;
        }
        match self.at.get(&sequence) {
            Some(told) => attempts > *told,
            // Not told on this attach: new, or refused before it and owed again.
            None => sequence > self.last || attempts > 0,
        }
    }

    fn mark(&mut self, sequence: u64, attempts: u32) {
        self.again.remove(&sequence);
        self.last = self.last.max(sequence);
        self.at.insert(sequence, attempts);
    }
}

/// How many times the engine refused the turn `due` is, 0 for anything else.
fn attempts_of(due: &daemon_api::Due) -> u32 {
    match due {
        daemon_api::Due::Turn { attempts, .. } => *attempts,
        _ => 0,
    }
}

/// Tell the runner of `run` what its run owes after `told` (0: nothing
/// handled), oldest first, and note in `told` what was told: a turn as `TurnReady` naming it by its
/// sequence, a stop as `Close`, the run's end as `Dismiss`. A run the feed
/// does not know as terminal is told nothing. A runner whose control stream
/// is backed up is told the rest at the feed's next move; one that is gone
/// is an error, and ends the task.
pub(crate) async fn tell_owed(
    feeding: &Feeding,
    acting: &Acting,
    registry: &Registry,
    run: &str,
    told: &mut Told,
) -> Result<(), ()> {
    let Some(owed) = feeding.owed.owed(run, told.after).await else {
        return Ok(());
    };
    for due in owed {
        let sequence = due.sequence();
        let attempts = attempts_of(&due);
        if !told.owes(sequence, attempts) {
            continue;
        }
        let cause = Cause {
            stream: format!("runs/{run}"),
            sequence,
        };
        let kind = match due {
            // Every hand, of whatever kind, is fed as a turn named by the
            // sequence that owes it; its kind rides the feed, and the engine's
            // adapter applies it (an interrupt's cut rides its message).
            daemon_api::Due::Turn { .. } => attach_response::Kind::TurnReady(TurnReady {
                turn: Some(TurnRef {
                    run: run.to_string(),
                    turn: sequence.to_string(),
                }),
            }),
            // A clear is handed at most once: recorded handed first (a DUPLICATE
            // answer says it was handed already, and nothing is handed), then
            // told, then recorded fed so the feed owes it no more and what was
            // queued behind it is told.
            daemon_api::Due::Clear {
                clear_id, session, ..
            } => {
                let Some(handed) = turn::clear_handed_record(&session, &clear_id) else {
                    told.mark(sequence, attempts);
                    continue;
                };
                // A place on the control stream first: a clear recorded handed
                // and then not told is lost, its retry answered DUPLICATE, and
                // the messages held behind it would be fed into the
                // conversation that was not cleared.
                let slot = match registry.reserve(run) {
                    Ok(slot) => slot,
                    Err(Unsent::Backlogged(_)) => return Ok(()),
                    Err(Unsent::NotAttached(_)) => return Err(()),
                };
                let Ok(answered) = acting.writes.record(&acting.credential, None, handed).await
                else {
                    return Ok(());
                };
                let applied = answered.accepted.is_some_and(|accepted| {
                    accepted.delivery == i32::from(daemon_proto::runner::WriteDelivery::Applied)
                });
                if applied {
                    let clear = attach_response::Kind::Clear(daemon_proto::runner::Clear {
                        clear_id: clear_id.clone(),
                        cause: Some(cause),
                    });
                    slot.send(registry, clear);
                }
                if let Some(fed) = turn::clear_fed_record(run, &clear_id) {
                    let _ = acting.writes.record(&acting.credential, None, fed).await;
                }
                told.mark(sequence, attempts);
                continue;
            }
            daemon_api::Due::Stop { .. } => attach_response::Kind::Close(Close {
                cause: Some(cause),
                grace: Some(daemon_proto::google::protobuf::Duration {
                    seconds: STOP_GRACE_SECONDS,
                    nanos: 0,
                }),
            }),
            daemon_api::Due::End { .. } => attach_response::Kind::Dismiss(Dismiss {
                why: DismissReason::Closed.into(),
            }),
        };
        match registry.send(run, kind) {
            Ok(_) => told.mark(sequence, attempts),
            Err(Unsent::Backlogged(_)) => return Ok(()),
            Err(Unsent::NotAttached(_)) => return Err(()),
        }
    }
    Ok(())
}

/// Record `record` (a fact of the runner's attach number `attach`), then,
/// only when this is its first recording, tell the runner the page it cites
/// with the message `told` makes of it: the right to the model input is
/// recorded first (rule 6). A DUPLICATE answer (the same attach's, resent) and
/// a record that failed tell nothing, so the runner holds no right.
async fn record_then_tell(
    (acting, registry, run): (&Acting, &Registry, &str),
    record: Option<daemon_proto::runner::RecordRequest>,
    attach: u64,
    told: fn(Cause) -> attach_response::Kind,
) {
    let Some(record) = record else {
        return;
    };
    let Ok(answered) = acting.writes.record(&acting.credential, None, record).await else {
        return;
    };
    let applied = answered.accepted.is_some_and(|accepted| {
        accepted.delivery == i32::from(daemon_proto::runner::WriteDelivery::Applied)
    });
    if applied {
        let cause = Cause {
            stream: format!("runs/{run}"),
            sequence: attach,
        };
        let _ = registry.send(run, told(cause));
    }
}

/// The records of a runner's attach number `hello.attach` that gate what its
/// engine is told while the daemon is gone and when it is back, each made
/// while the daemon is up. One of the outage warning's grant, for the next
/// outage. Another, that the daemon is back, when the hello says the last
/// outage warned the engine (the withdrawal's right). A runner that counts no
/// attach (zero) is granted nothing.
async fn record_outage_rights(
    acting: &Acting,
    registry: &Registry,
    run: &str,
    hello: &daemon_proto::runner::Hello,
) {
    let attach = hello.attach;
    if attach == 0 {
        return;
    }
    let at = (acting, registry, run);
    record_then_tell(at, turn::outage_warn_record(run, attach), attach, |cause| {
        attach_response::Kind::OutageWarnGrant(daemon_proto::runner::OutageWarnGrant {
            cause: Some(cause),
        })
    })
    .await;
    let warned = matches!(
        hello.state.as_ref().and_then(|state| state.outage.as_ref()),
        Some(daemon_proto::runner::runner_state::Outage::Grace(_))
    );
    if warned {
        record_then_tell(at, turn::outage_back_record(run, attach), attach, |cause| {
            attach_response::Kind::OutageBack(daemon_proto::runner::OutageBack {
                cause: Some(cause),
            })
        })
        .await;
    }
}

/// A control message that is only an answer, with its number.
fn answer(kind: attach_response::Kind) -> AttachResponse {
    AttachResponse {
        number: 1,
        kind: Some(kind),
    }
}

#[tonic::async_trait]
impl RunnerService for RunnerServer {
    async fn attach(
        &self,
        request: Request<Streaming<AttachRequest>>,
    ) -> Result<Response<BoxStream<AttachResponse>>, Status> {
        let (runner, credential, first) = self.admitted(&request).await?;
        let run = runner.run_id();
        let mut incoming = request.into_inner();
        let hello = match incoming.message().await {
            Ok(Some(AttachRequest {
                kind: Some(attach_request::Kind::Hello(hello)),
            })) => hello,
            _ => {
                let missing = HelloMissing { run };
                return Err(crate::infrastructure(
                    Infrastructure::Malformed,
                    missing.code(),
                ));
            }
        };
        if hello.session != runner.session_id() {
            let dismissed = answer(attach_response::Kind::Dismiss(Dismiss {
                why: DismissReason::UnknownSession.into(),
            }));
            let one = tonic::codegen::tokio_stream::once(Ok(dismissed));
            return Ok(Response::new(Box::pin(one)));
        }
        let attach_key = match first {
            true => self
                .gate
                .exchange(&credential)
                .await
                .map_err(|_| status_of(&Unauthenticated.coded()))?
                .expose()
                .to_string(),
            false => String::new(),
        };
        let (attachment, receiver) = self.registry.attach(&run);
        self.registry
            .send(
                &run,
                attach_response::Kind::Welcome(Welcome {
                    resume_after: 0,
                    attach_key: attach_key.clone(),
                }),
            )
            .map_err(|unsent| crate::infrastructure(Infrastructure::Unavailable, unsent.code()))?;
        let held = hello.state.as_ref().map_or("", |state| &state.incarnation);
        if let Some(context) = self.registry.owed(&run, held) {
            self.registry
                .send(&run, attach_response::Kind::LaunchContext(context))
                .map_err(|unsent| {
                    crate::infrastructure(Infrastructure::Unavailable, unsent.code())
                })?;
        }
        let events = Arc::clone(&self.events);
        let feeding = self.feeding.clone();
        let registry = Arc::clone(&self.registry);
        let told = Told::after(hello.resume_after);
        let retell = self.feeding.as_ref().map(|feeding| {
            let retell = Arc::clone(&feeding.retell);
            let wake = retell.wake(&run);
            (retell, wake)
        });
        let acting = Acting {
            writes: Arc::clone(&self.writes),
            // The bootstrap token is spent by its exchange: what follows acts
            // under the attach key.
            credential: match first {
                true => Credential::bearer(attach_key.as_bytes()),
                false => credential.clone(),
            },
        };
        record_outage_rights(&acting, &self.registry, &run, &hello).await;
        tokio::spawn(
            Following {
                events,
                feeding,
                registry,
                run,
                told,
                acting,
                retell,
                incoming,
                attachment,
            }
            .follow(),
        );
        Ok(Response::new(Box::pin(
            ReceiverStream::new(receiver).map(Ok),
        )))
    }

    /// A turn of the runner's own run, opened with its attach key alone:
    /// the bootstrap token is exchanged on the control stream, never here.
    async fn turn(
        &self,
        request: Request<Streaming<TurnRequest>>,
    ) -> Result<Response<BoxStream<TurnResponse>>, Status> {
        let unauthenticated = || status_of(&Unauthenticated.coded());
        let credential = presented(request.metadata())?;
        let principal = self
            .gate
            .identify(Arrival::Loopback, Some(&credential))
            .await
            .map_err(|_| unauthenticated())?;
        let run = principal.identity().run_id();
        let mut incoming = request.into_inner();
        let turn = match incoming.message().await {
            Ok(Some(TurnRequest {
                kind: Some(turn_request::Kind::Open(open)),
            })) => open.turn.unwrap_or_default(),
            _ => {
                let missing = OpenMissing { run };
                return Err(crate::infrastructure(
                    Infrastructure::Malformed,
                    missing.code(),
                ));
            }
        };
        if turn.run != run {
            return Err(unauthenticated());
        }
        if let Some(feeding) = &self.feeding {
            if feeding.owed.owed(&run, 0).await.is_some() {
                let receiver = turn::fed_from_feed(
                    feeding,
                    Arc::clone(&self.writes),
                    credential,
                    &run,
                    &turn.turn,
                    incoming,
                )
                .await;
                return Ok(Response::new(Box::pin(
                    ReceiverStream::new(receiver).map(Ok),
                )));
            }
        }
        // A run the feed does not know owes no turn.
        Ok(Response::new(Box::pin(
            ReceiverStream::new(mpsc::channel(1).1).map(Ok),
        )))
    }

    /// A fact of the runner's own, with its attach key.
    async fn record(
        &self,
        request: Request<RecordRequest>,
    ) -> Result<Response<RecordResponse>, Status> {
        let credential = presented(request.metadata())?;
        let acting_for = acting_for(request.metadata())?;
        let answered = self
            .writes
            .record(&credential, acting_for.as_deref(), request.into_inner())
            .await?;
        Ok(Response::new(answered))
    }

    /// A command of the runner's, with its attach key.
    async fn send(&self, request: Request<SendRequest>) -> Result<Response<SendResponse>, Status> {
        let credential = presented(request.metadata())?;
        let acting_for = acting_for(request.metadata())?;
        let answered = self
            .writes
            .send(&credential, acting_for.as_deref(), request.into_inner())
            .await?;
        Ok(Response::new(answered))
    }
}

#[cfg(test)]
#[path = "runner.test.rs"]
mod tests;
