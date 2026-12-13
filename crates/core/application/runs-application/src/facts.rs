//! The inbound fact port (plan 4.2): narrow by construction.
//!
//! S5 carries the facts whose aggregates exist: the run's (attached, started,
//! turn started / completed / failed, exited) and the session's bind. The
//! session has no inbox (owner ruling 101): mail's delivery is angzarr's
//! transport. The plan's other variants (`RunPaused`, `RunResumed`,
//! `ArtifactPublished`, `ApprovalAsked`) arrive with their aggregates (S6, S9,
//! S10). `EngineSessionBound` is in: S4's bind became a fact (item 8, RULED).

use std::sync::Arc;

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{
    command_page, CommandBook, CommandPage, Cover, DeliveryOutcome, Fact as AFact, FactOrigin, Uuid,
};
use angzarr_embedded::{Answered, Any, Failure, KernelError};
use run_ports::{Arrival, Edge, Unserved};

use crate::error::AppError;
use crate::identity::Identity;

/// A fact of a run: what [`Facts::record`] takes. Implemented by
/// [`RunnerFact`] (what the runner observed) and [`ModelFact`] (what the
/// model claimed): a provenance, not a permission (one principal, the user,
/// since slice 2).
pub trait Fact: Clone + std::fmt::Debug + Send + Sync {
    /// The fact as the `CommandBook` the edge takes.
    fn book(&self, who: &Identity) -> CommandBook;
}

/// What the RUNNER observes and may record: authoritative facts. Closed: no
/// command in it. Every variant must apply in every state: a fact handler
/// never rejects.
#[derive(Clone, Debug, PartialEq)]
pub enum RunnerFact {
    RunnerAttached(runs::RecordRunnerAttached),
    /// The launcher made the runner's process: `started:<run>`.
    RunnerStarted(runs::RecordRunnerStarted),
    TurnStarted(runs::RecordTurnStarted),
    TurnCompleted(runs::RecordTurnCompleted),
    TurnFailed(runs::RecordTurnFailed),
    /// The engine cut the turn: the run decides whether anyone asked.
    TurnCut(runs::RecordTurnCut),
    RunExited(runs::RecordRunExited),
    /// The engine could not be started at all: the run's end as a failed
    /// launch, `launch-failed:<run>` (the key the daemon's own record of one
    /// has, so the two are one fact).
    LaunchFailed(runs::RecordLaunchFailed),
    /// The SessionStart hook's bind, a fact since the owner ruling of
    /// 2026-11-04 (S5 review item 8): `bind:<session>:<native_id>`. The hook
    /// holds the RUNNER's credential (it is launched by the runner; owner
    /// ruling 2026-11-04), so it can emit this and no model claim.
    EngineSessionBound(sessions::BindEngineSession),
}

/// What the MODEL claims and may record: advisory evidence, nothing the
/// runner observed. The turn and ordinal are the listener's references (the
/// runner side derives them; the model supplies none, owner ruling
/// 2026-11-04), so the id is never a counter the model chooses.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelFact {
    /// A model's summary or progress report: `report:<run>:<turn>:<ordinal>`.
    SummaryReported(runs::RecordSummaryReported),
    /// A model's "my work is done": a CLAIM that notifies the parent and
    /// transitions nothing. `final:<run>:<turn>`.
    FinalReported(runs::RecordFinalReported),
}

/// The stream a fact addresses.
enum Stream {
    Run,
    Session,
}

/// A wire message's `Any`, for a book's fact body.
fn any_of<M: DomainMessage>(message: &M) -> Any {
    Any::from_msg(&message.to_wire()).expect("a wire message encodes")
}

/// `uuid`'s hyphenated lowercase text, as the external ids spell a run or
/// session.
fn text(uuid: &Uuid) -> String {
    uuid::Uuid::from_slice(&uuid.value)
        .map(|u| u.hyphenated().to_string())
        .unwrap_or_default()
}

/// What a turn's facts are keyed by (D28 S-b): the first of its messages,
/// else (a turn of no message, the one-shot's) its number.
fn turn_key(turn: u64, message_ids: &[String]) -> String {
    message_ids
        .first()
        .cloned()
        .unwrap_or_else(|| turn.to_string())
}

/// The book of the core's `RecordLaunchFailed` of `run`, keyed as
/// [`Facts::launch_failed`] records it (`launch-failed:<run>`): what a
/// frontend reports of a terminal launch it never started (U5), so the
/// frontend's report and the daemon's own record are one fact.
pub fn launch_failed_book(run: &Uuid, deterministic: bool, detail: &str) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let fact = runs::RecordLaunchFailed {
        deterministic,
        detail: detail.to_string(),
        diagnosis: Default::default(),
    };
    book_of(cover, any_of(&fact), format!("launch-failed:{}", text(run)))
}

/// The book of the lease fact `fact` on `run`'s stream, keyed
/// `lease:<run>:<key>`: what a holder (a frontend, over the wire; the
/// daemon, over its edge) says of the run it looks after.
pub fn lease_book<M: DomainMessage>(run: &Uuid, fact: &M, key: &str) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    book_of(cover, any_of(fact), format!("lease:{}:{key}", text(run)))
}

/// The take of `run`'s lease by `holder` for `ttl_seconds`
/// (`lease:<run>:<holder>:take`).
pub fn lease_taken_book(run: &Uuid, holder: &str, ttl_seconds: u32) -> CommandBook {
    let fact = runs::RecordLeaseTaken {
        holder: holder.to_string(),
        ttl_seconds,
    };
    lease_book(run, &fact, &format!("{holder}:take"))
}

/// The daemon's record that it issued `run`'s runner a credential of `kind`
/// whose SHA-256 is `digest` (`credential:<run>:<kind>`): keyed per kind, so
/// a second issue is a DUPLICATE.
pub fn credential_book(run: &Uuid, kind: runs::CredentialKind, digest: &[u8]) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let word = match kind {
        runs::CredentialKind::Bootstrap => "bootstrap",
        runs::CredentialKind::Attach => "attach",
    };
    let fact = runs::RecordRunCredential {
        kind,
        digest: digest.to_vec(),
    };
    book_of(
        cover,
        any_of(&fact),
        format!("credential:{}:{word}", text(run)),
    )
}

/// The lapse of `holder`'s lease on `run`, which the daemon's liveness watch
/// found silent (`lease:<run>:<holder>:lapsed`).
pub fn lease_lapsed_book(
    run: &Uuid,
    holder: &str,
    daemon_started: Option<angzarr_embedded::Timestamp>,
) -> CommandBook {
    let fact = runs::RecordLeaseLapsed {
        holder: holder.to_string(),
        daemon_started,
    };
    lease_book(run, &fact, &format!("{holder}:lapsed"))
}

/// The book of the daemon's fact that `message_ids` of `run` were fed to the
/// child's LLM (`runs::turn_fed_key`), from the queueing page `turn`.
pub fn turn_fed_book(run: &Uuid, turn: u64, message_ids: &[String]) -> CommandBook {
    turn_fed_book_attempt(run, turn, message_ids, 0)
}

/// [`turn_fed_book`] for the `attempt`th hand-over of the messages
/// (`runs::turn_fed_key_attempt`).
pub fn turn_fed_book_attempt(
    run: &Uuid,
    turn: u64,
    message_ids: &[String],
    attempt: u32,
) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let fact = runs::RecordTurnFed {
        turn,
        message_ids: message_ids.to_vec(),
    };
    book_of(
        cover,
        any_of(&fact),
        runs::turn_fed_key_attempt(&text(run), turn, message_ids, attempt),
    )
}

/// The book of the daemon's fact that `message_ids` of `run`, recorded fed and
/// then refused, were handed to the child after all (`runs::turn_refed_key`).
pub fn turn_refed_book(run: &Uuid, turn: u64, message_ids: &[String]) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let fact = runs::RecordTurnFed {
        turn,
        message_ids: message_ids.to_vec(),
    };
    book_of(
        cover,
        any_of(&fact),
        runs::turn_refed_key(&text(run), turn, message_ids),
    )
}

/// The book of the daemon's fact that the clear `clear_id` was handed to the
/// runner of `run` and its feed owes it no more (`runs::clear_fed_key`).
pub fn clear_fed_book(run: &Uuid, clear_id: &str) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let fact = runs::RecordClearFed {
        clear_id: clear_id.to_string(),
    };
    book_of(
        cover,
        any_of(&fact),
        runs::clear_fed_key(&text(run), clear_id),
    )
}

/// The book of the fact that the clear `clear_id` is about to be handed to the
/// engine of `session` (rule 6: recorded before the hand, keyed
/// `sessions::clear_handed_key`): a DUPLICATE answer means it was handed
/// already, and nothing is handed.
pub fn clear_handed_book(session: &Uuid, session_text: &str, clear_id: &str) -> CommandBook {
    let cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(session.clone()),
        edition: None,
    };
    let fact = sessions::RecordClearHanded {
        clear_id: clear_id.to_string(),
    };
    book_of(
        cover,
        any_of(&fact),
        sessions::clear_handed_key(session_text, clear_id),
    )
}

/// The book of the fact that the engine of `run`, exiting for the `ordinal`th
/// time with `message_ids` still held, lost them: they were never handed over
/// (`runs::held_lost_attempt` keys it).
pub fn held_lost_book(run: &Uuid, turn: u64, message_ids: &[String], ordinal: u32) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let fact = runs::RecordFeedRefused {
        turn,
        message_ids: message_ids.to_vec(),
        held_lost: true,
    };
    book_of(
        cover,
        any_of(&fact),
        runs::feed_refused_key(
            &text(run),
            turn,
            message_ids,
            runs::held_lost_attempt(ordinal),
        ),
    )
}

/// The book of the daemon's fact that the engine of `run` refused
/// `message_ids` of the turn `turn` the feed gave it
/// (`runs::feed_refused_key`).
pub fn feed_refused_book(
    run: &Uuid,
    turn: u64,
    message_ids: &[String],
    attempt: u32,
) -> CommandBook {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(run.clone()),
        edition: None,
    };
    let fact = runs::RecordFeedRefused {
        turn,
        message_ids: message_ids.to_vec(),

        held_lost: false,
    };
    book_of(
        cover,
        any_of(&fact),
        runs::feed_refused_key(&text(run), turn, message_ids, attempt),
    )
}

/// The book of a fact on `cover`.
fn book_of(cover: Cover, payload: Any, external_id: String) -> CommandBook {
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(AFact {
                payload: Some(payload),
                origin: Some(FactOrigin {
                    external_id,
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

fn cover_of(stream: Stream, who: &Identity) -> Cover {
    match stream {
        Stream::Run => who.run_cover(),
        Stream::Session => who.session_cover(),
    }
}

impl RunnerFact {
    fn payload(&self) -> Any {
        match self {
            RunnerFact::RunnerAttached(m) => any_of(m),
            RunnerFact::RunnerStarted(m) => any_of(m),
            RunnerFact::TurnStarted(m) => any_of(m),
            RunnerFact::TurnCompleted(m) => any_of(m),
            RunnerFact::TurnFailed(m) => any_of(m),
            RunnerFact::TurnCut(m) => any_of(m),
            RunnerFact::RunExited(m) => any_of(m),
            RunnerFact::LaunchFailed(m) => any_of(m),
            RunnerFact::EngineSessionBound(m) => any_of(m),
        }
    }

    /// The type URL of the fact's wire message.
    pub fn type_url(&self) -> String {
        self.payload().type_url
    }

    /// The `external_id`, derived from the fact's cause, never from a counter
    /// (plan 4.3): the run and session are `who`'s, in hyphenated lowercase.
    pub fn external_id(&self, who: &Identity) -> String {
        let (run, session) = (text(&who.run), text(&who.session));
        match self {
            RunnerFact::RunnerAttached(m) => format!("attach:{run}:{}", m.runner_id),
            RunnerFact::RunnerStarted(_) => format!("started:{run}"),
            RunnerFact::TurnStarted(m) => {
                format!("turn:{run}:{}:started", turn_key(m.turn, &m.message_ids))
            }
            RunnerFact::TurnCompleted(m) => {
                format!("turn:{run}:{}:completed", turn_key(m.turn, &m.message_ids))
            }
            RunnerFact::TurnFailed(m) => {
                format!("turn:{run}:{}:failed", turn_key(m.turn, &m.message_ids))
            }
            RunnerFact::TurnCut(m) => {
                format!("turn:{run}:{}:cut", turn_key(m.turn, &m.message_ids))
            }
            RunnerFact::RunExited(_) => format!("exit:{run}"),
            RunnerFact::LaunchFailed(_) => format!("launch-failed:{run}"),
            RunnerFact::EngineSessionBound(m) => format!("bind:{session}:{}", m.native_id),
        }
    }

    /// The one stream this fact may address: `who`'s own run or session.
    pub fn cover(&self, who: &Identity) -> Cover {
        cover_of(
            match self {
                RunnerFact::RunnerAttached(_)
                | RunnerFact::RunnerStarted(_)
                | RunnerFact::TurnStarted(_)
                | RunnerFact::TurnCompleted(_)
                | RunnerFact::TurnFailed(_)
                | RunnerFact::TurnCut(_)
                | RunnerFact::RunExited(_)
                | RunnerFact::LaunchFailed(_) => Stream::Run,
                RunnerFact::EngineSessionBound(_) => Stream::Session,
            },
            who,
        )
    }

    /// The fact as the `CommandBook` the edge takes: a Fact body with its
    /// `fact_origin`.
    pub fn book(&self, who: &Identity) -> CommandBook {
        book_of(self.cover(who), self.payload(), self.external_id(who))
    }

    /// One fact of every variant (a test's way to enumerate the allowlist).
    #[cfg(any(test, feature = "test-support"))]
    pub fn samples() -> Vec<RunnerFact> {
        vec![
            RunnerFact::RunnerAttached(runs::RecordRunnerAttached {
                runner_id: "runner-1".to_string(),
                protocol: "v1".to_string(),
            }),
            RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "claude-code".to_string(),
                workspace: "/w".to_string(),
                pid: 7,
            }),
            RunnerFact::TurnStarted(runs::RecordTurnStarted {
                turn: 1,
                message_ids: Vec::new(),
            }),
            RunnerFact::TurnCompleted(runs::RecordTurnCompleted {
                turn: 1,
                native_key: String::new(),
                exit_code: 0,
                message_ids: Vec::new(),
                answer: String::new(),
            }),
            RunnerFact::TurnFailed(runs::RecordTurnFailed {
                turn: 1,
                class: runs::TurnFailureClass::EngineError,
                detail: String::new(),
                message_ids: Vec::new(),
            }),
            RunnerFact::TurnCut(runs::RecordTurnCut {
                turn: 1,
                message_ids: Vec::new(),
                output: String::new(),
                engine_exited: false,
            }),
            RunnerFact::RunExited(runs::RecordRunExited {
                code: 0,
                signal: 0,
                diagnosis: Default::default(),
            }),
            RunnerFact::LaunchFailed(runs::RecordLaunchFailed {
                deterministic: false,
                detail: String::new(),
                diagnosis: Default::default(),
            }),
            RunnerFact::EngineSessionBound(sessions::BindEngineSession {
                native_id: "native-1".to_string(),
                transcript_path: "/t".to_string(),
                engine_version: None,
            }),
        ]
    }
}

impl ModelFact {
    fn payload(&self) -> Any {
        match self {
            ModelFact::SummaryReported(m) => any_of(m),
            ModelFact::FinalReported(m) => any_of(m),
        }
    }

    /// The type URL of the fact's wire message.
    pub fn type_url(&self) -> String {
        self.payload().type_url
    }

    /// The `external_id`: the run and the runner-side references (plan 4.3).
    pub fn external_id(&self, who: &Identity) -> String {
        let run = text(&who.run);
        match self {
            ModelFact::SummaryReported(m) => format!("report:{run}:{}:{}", m.turn, m.ordinal),
            ModelFact::FinalReported(m) => format!("final:{run}:{}", m.turn),
        }
    }

    /// A claim addresses the caller's own run.
    pub fn cover(&self, who: &Identity) -> Cover {
        who.run_cover()
    }

    pub fn book(&self, who: &Identity) -> CommandBook {
        book_of(self.cover(who), self.payload(), self.external_id(who))
    }

    /// One claim of every variant.
    #[cfg(any(test, feature = "test-support"))]
    pub fn samples() -> Vec<ModelFact> {
        vec![
            ModelFact::SummaryReported(runs::RecordSummaryReported {
                turn: 1,
                ordinal: 0,
                scope: "progress".to_string(),
                text_ref: "t:1".to_string(),
            }),
            ModelFact::FinalReported(runs::RecordFinalReported {
                turn: 1,
                text_ref: "t:final".to_string(),
            }),
        ]
    }
}

/// The type URLs of the facts a granted runner may write: every
/// [`RunnerFact`], its record of what it fed ([`turn_fed_book`]) and of a
/// clear its engine made (design 4.2 A). One list, held to the runner facts
/// by a test, and to what a runner's facts are written as by runner-core's.
pub fn runner_fact_urls() -> Vec<String> {
    use crate::gate::url;
    vec![
        url::<runs::RecordRunnerAttached>(),
        url::<runs::RecordRunnerStarted>(),
        url::<runs::RecordTurnStarted>(),
        url::<runs::RecordTurnCompleted>(),
        url::<runs::RecordTurnFailed>(),
        url::<runs::RecordTurnCut>(),
        url::<runs::RecordRunExited>(),
        url::<runs::RecordLaunchFailed>(),
        url::<sessions::BindEngineSession>(),
        url::<runs::RecordTurnFed>(),
        url::<runs::RecordFeedRefused>(),
        url::<runs::RecordClearFed>(),
        url::<sessions::RecordClearHanded>(),
        url::<runs::RecordConversationCleared>(),
    ]
}

impl Fact for RunnerFact {
    fn book(&self, who: &Identity) -> CommandBook {
        RunnerFact::book(self, who)
    }
}

impl Fact for ModelFact {
    fn book(&self, who: &Identity) -> CommandBook {
        ModelFact::book(self, who)
    }
}

/// What the kernel did with a fact (the spec's `DeliveryOutcome`). Not the
/// host's `Recorded`/`Handled`: the two never meet in one module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    Applied,
    Duplicate,
    /// Dead-lettered by the kernel (a handler bug, or the race cap, D13): the
    /// sender is answered `ANGZARR_REASON_FACT_DEAD_LETTERED`, nothing is
    /// persisted. The caller treats it as FINAL for that fact and never
    /// retries it.
    Parked,
}

/// Records facts on the caller's own streams.
pub struct Facts<E: Edge> {
    edge: Arc<E>,
}

impl<E: Edge> Facts<E> {
    pub fn new(edge: Arc<E>) -> Facts<E> {
        Facts { edge }
    }

    /// Record `fact` on a stream `who` owns. The answer is the kernel's: a
    /// fact it dead-letters (a handler bug, a race lost to the cap, or a
    /// rejection, which the kernel since 7873207 treats as its handler's bug)
    /// is `Parked`, and the letter is the kernel's, kept in the store; this
    /// crate files none.
    pub async fn record<F: Fact>(&self, who: &Identity, fact: F) -> Result<Recorded, AppError> {
        let book = fact.book(who);
        match self.edge.serve(book, Arrival::Loopback).await {
            Ok(answered) => Recorded::of(&answered).ok_or_else(|| AppError::Failed {
                reason: "the kernel gave no delivery outcome".to_string(),
            }),
            // A fact the kernel dead-letters is answered so, and is final.
            Err(Unserved::Failed(Failure::Kernel(KernelError::FactDeadLettered { .. }))) => {
                Ok(Recorded::Parked)
            }
            Err(unserved) => Err(AppError::from_unserved(unserved)),
        }
    }
}

impl<E: Edge> Facts<E> {
    /// Record what the engine's hooks observed (or the launcher, standing in
    /// for them on a run it drives itself) on `who`'s own run stream (the bind
    /// and the outbox signals on its session's).
    pub async fn observe(
        &self,
        who: &Identity,
        observation: &crate::Observation,
    ) -> Result<Recorded, AppError> {
        let book = observation.book(&who.session, &who.run);
        match self.edge.serve(book, Arrival::Loopback).await {
            Ok(answered) => Recorded::of(&answered).ok_or_else(|| AppError::Failed {
                reason: "the kernel gave no delivery outcome".to_string(),
            }),
            Err(Unserved::Failed(Failure::Kernel(KernelError::FactDeadLettered { .. }))) => {
                Ok(Recorded::Parked)
            }
            Err(unserved) => Err(AppError::from_unserved(unserved)),
        }
    }

    /// The launch of `run` that never started, as the core's own launcher
    /// observed it: `deterministic` says a retry would fail the same way. It
    /// is not an agent's fact (no runner existed to send it), so it is not on
    /// the runner's allowlist and goes the unexposed path, keyed by the run.
    pub async fn launch_failed(
        &self,
        run: &Uuid,
        deterministic: bool,
        detail: &str,
    ) -> Result<Recorded, AppError> {
        self.launch_failed_as(run, deterministic, detail, runs::RunDiagnosis::default())
            .await
    }

    /// As [`Facts::launch_failed`], the end saying how its host tells it
    /// (`diagnosis`): a hosted one-shot's end carries its diagnostic.
    pub async fn launch_failed_as(
        &self,
        run: &Uuid,
        deterministic: bool,
        detail: &str,
        diagnosis: runs::RunDiagnosis,
    ) -> Result<Recorded, AppError> {
        let fact = runs::RecordLaunchFailed {
            deterministic,
            detail: detail.to_string(),
            diagnosis,
        };
        self.of_the_core(run, &fact, "launch-failed").await
    }

    /// The end of the started `run` whose owner is gone (its session's lock
    /// free, rulings 93, 95), as a sweeping process found it: runner loss.
    /// The core's fact, the unexposed path; keyed `runner-lost:<run>`, so a
    /// second sweeper's is a DUPLICATE.
    pub async fn runner_lost(
        &self,
        run: &Uuid,
        unfinished: Vec<runs::OwedMessage>,
    ) -> Result<Recorded, AppError> {
        self.of_the_core(run, &runs::RecordRunnerLost { unfinished }, "runner-lost")
            .await
    }

    /// The end of `run`, still owed a runner, whose launcher died before
    /// starting one (its run lock free, rulings 92, 100): orphaned, no launch
    /// failure. Keyed `launch-orphaned:<run>`.
    pub async fn launch_orphaned(&self, run: &Uuid) -> Result<Recorded, AppError> {
        self.of_the_core(run, &runs::RecordLaunchOrphaned {}, "launch-orphaned")
            .await
    }

    /// Record `fact`, the core's own (no principal's), on `run`'s stream,
    /// keyed `<key>:<run>`.
    async fn of_the_core<M: DomainMessage>(
        &self,
        run: &Uuid,
        fact: &M,
        key: &str,
    ) -> Result<Recorded, AppError> {
        let cover = Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(run.clone()),
            edition: None,
        };
        let book = book_of(cover, any_of(fact), format!("{key}:{}", text(run)));
        match self.edge.handle(book).await {
            Ok(answered) => Recorded::of(&answered).ok_or_else(|| AppError::Failed {
                reason: "the kernel gave no delivery outcome".to_string(),
            }),
            Err(Failure::Kernel(KernelError::FactDeadLettered { .. })) => Ok(Recorded::Parked),
            Err(failure) => Err(AppError::from_failure(failure)),
        }
    }

    /// Say `book`, a lease fact of the core's own (a daemon's: it is no
    /// principal's), through the unexposed path.
    pub async fn lease(&self, book: CommandBook) -> Result<Recorded, AppError> {
        self.unexposed(book).await
    }

    /// The record that `message_ids` of `run`, queued by its page `turn`,
    /// were fed to the child's LLM ([`turn_fed_book`]), through the unexposed
    /// path: a runner's record of what its engine took is the daemon's own
    /// fact, under the same key.
    pub async fn turn_fed(
        &self,
        run: &Uuid,
        turn: u64,
        message_ids: &[String],
    ) -> Result<Recorded, AppError> {
        self.unexposed(turn_fed_book(run, turn, message_ids)).await
    }

    /// The record that `message_ids` of `run`, queued by the page `turn`, were
    /// lost unhanded with an engine that exited holding them
    /// ([`feed_refused_book`] under `runs::HELD_LOST_ATTEMPT`), through the
    /// unexposed path.
    pub async fn held_lost(
        &self,
        run: &Uuid,
        turn: u64,
        message_ids: &[String],
        ordinal: u32,
    ) -> Result<Recorded, AppError> {
        self.unexposed(held_lost_book(run, turn, message_ids, ordinal))
            .await
    }

    /// Say `book`, a fact of the core's own, through the unexposed path.
    async fn unexposed(&self, book: CommandBook) -> Result<Recorded, AppError> {
        match self.edge.handle(book).await {
            Ok(answered) => Recorded::of(&answered).ok_or_else(|| AppError::Failed {
                reason: "the kernel gave no delivery outcome".to_string(),
            }),
            Err(Failure::Kernel(KernelError::FactDeadLettered { .. })) => Ok(Recorded::Parked),
            Err(failure) => Err(AppError::from_failure(failure)),
        }
    }

    /// The end of `session`'s (its id's text) `incarnation`, told to the
    /// session when its run ends, however it ends (ruling 85), so no
    /// incarnation stays open. `cause` is Go's text (`runner-exit`,
    /// `launch-failed`, `orphaned`). Keyed `incarnation-ended:<session>:<n>`,
    /// so a second telling (the owner's and a sweeper's) is a DUPLICATE; the
    /// session records the end of its open incarnation only.
    pub async fn incarnation_ended(
        &self,
        session: &str,
        incarnation: u32,
        cause: &str,
    ) -> Result<Recorded, AppError> {
        self.incarnation_ended_owing(session, incarnation, cause, Vec::new())
            .await
    }

    /// [`Facts::incarnation_ended`] for a run's end the run-end policy does not
    /// tell (a lease's lapse): `unfinished` is what the run's turns left, the
    /// messages the session owes a run again.
    pub async fn incarnation_ended_owing(
        &self,
        session: &str,
        incarnation: u32,
        cause: &str,
        unfinished: Vec<runs::OwedMessage>,
    ) -> Result<Recorded, AppError> {
        let root = uuid::Uuid::parse_str(session).map_err(|e| AppError::Failed {
            reason: e.to_string(),
        })?;
        let cover = Cover {
            domain: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        };
        let fact = sessions::RecordIncarnationEnded {
            incarnation,
            cause: cause.to_string(),
            unfinished: unfinished.iter().map(|m| m.message_id.clone()).collect(),
            unfinished_messages: unfinished
                .iter()
                .map(|m| sessions::UnhandedMessage {
                    message_id: m.message_id.clone(),
                    delivery: match m.delivery {
                        runs::TurnDelivery::Wake => sessions::Delivery::Wake,
                        runs::TurnDelivery::Steer => sessions::Delivery::Steer,
                        runs::TurnDelivery::Interrupt => sessions::Delivery::Interrupt,
                        runs::TurnDelivery::Urgent => sessions::Delivery::Urgent,
                    },
                    sender: m.requester.as_ref().map(|r| sessions::SessionRef {
                        project_id: r.project_id.clone(),
                        session: r.session.clone(),
                    }),
                })
                .collect(),
        };
        let book = book_of(
            cover,
            any_of(&fact),
            format!("incarnation-ended:{session}:{incarnation}"),
        );
        match self.edge.handle(book).await {
            Ok(answered) => Recorded::of(&answered).ok_or_else(|| AppError::Failed {
                reason: "the kernel gave no delivery outcome".to_string(),
            }),
            Err(Failure::Kernel(KernelError::FactDeadLettered { .. })) => Ok(Recorded::Parked),
            Err(failure) => Err(AppError::from_failure(failure)),
        }
    }
}

impl Recorded {
    /// The spec's delivery outcome of `answered`, if it names one.
    pub(crate) fn of(answered: &Answered) -> Option<Recorded> {
        match answered.delivery {
            DeliveryOutcome::Applied => Some(Recorded::Applied),
            DeliveryOutcome::Duplicate => Some(Recorded::Duplicate),
            DeliveryOutcome::Unspecified => None,
        }
    }
}

#[cfg(test)]
#[path = "facts.test.rs"]
mod tests;
