//! The test doubles the use cases share: an [`Edge`] over the kernel and an
//! in-memory store (so a fact is APPLIED, DUPLICATE or PARKED by the kernel's
//! own rules, not the double's), and a counting token
//! source. The real edge over `App::serve_in` is `ctxloom-wiring`'s `core_link`
//! test.
//!
//! The doubles do NOT stand in for the domains: the world is built through the
//! real `sessions` and `runs` aggregates.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::angzarr_ports::{DeadLetter, DeadLetterStore};
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{Fault, FaultyStore, MemoryStore, Samples};
use angzarr_embedded::v1::{
    fact_page, CommandBook, Cover, EventBook, EventPage, FactOrigin, FactPage, ReferenceBook, Uuid,
};
use angzarr_embedded::{
    Answer, Answered, Any, CommandBookExt, Failure, Handled, Kernel, OnRetryable, ReferenceBookExt,
    Registry, Rejected, Sampled, StoreError, StreamRef,
};
use run_ports::{Arrival, Edge, Unserved};

use crate::Identity;

/// The kernel's race re-run cap in these tests, and so how many lost races
/// `lose_every_race` scripts: the kernel parks a fact at the cap by writing its
/// dead letter, and that write is a store write too, so it must find the
/// script spent (a script longer than the cap fails the letter's write, and the
/// fact is then an error, not parked). No backoff: nothing here waits.
const RACE_RUNS: std::num::NonZeroU32 = match std::num::NonZeroU32::new(3) {
    Some(runs) => runs,
    None => std::num::NonZeroU32::MIN,
};

/// How far a domain is exposed (the host's `Expose`); absent is none. Only the network is faked: every domain the fake serves is on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    Ip,
}

pub(crate) struct KernelEdge {
    registry: Registry,
    store: FaultyStore<MemoryStore>,
    samples: Mutex<Samples>,
    reach: BTreeMap<&'static str, Reach>,
    served: AtomicU32,
}

impl KernelEdge {
    /// `runs` and `sessions` exposed to the network (the container bridge
    /// reaches what the agent needs).
    pub(crate) fn new() -> KernelEdge {
        let mut registry = Registry::new();
        sessions::register_session(&mut registry, sessions::SessionAggregate::default).unwrap();
        runs::register_run(&mut registry, runs::RunAggregate::default).unwrap();
        user_settings::register_user_settings(
            &mut registry,
            user_settings::SettingsAggregate::default,
        )
        .unwrap();
        KernelEdge {
            registry,
            store: FaultyStore::default(),
            samples: Mutex::new(Samples::starting_at(1_000)),
            reach: BTreeMap::from([
                (runs::RUN_DOMAIN, Reach::Ip),
                (sessions::SESSION_DOMAIN, Reach::Ip),
                (user_settings::SETTINGS_DOMAIN, Reach::Ip),
            ]),
            served: AtomicU32::new(0),
        }
    }

    /// Every write from now on loses its race to another writer.
    pub(crate) fn lose_every_race(&self) {
        self.store.fail(std::iter::repeat_n(
            Fault::Conflict,
            RACE_RUNS.get() as usize,
        ));
    }

    /// How many requests reached the exposure seam.
    pub(crate) fn served(&self) -> u32 {
        self.served.load(Ordering::SeqCst)
    }

    /// Every page of a stream, as the store holds it.
    pub(crate) async fn pages(&self, cover: &Cover) -> Vec<EventPage> {
        self.events(cover, 0).await.unwrap()
    }

    /// The dead letters the kernel kept about `cover`'s stream, in the store.
    pub(crate) async fn dead_letters(&self, cover: &Cover) -> Vec<DeadLetter> {
        let stream = StreamRef::try_from(cover).unwrap();
        DeadLetterStore::dead_letters(&self.store, stream)
            .await
            .unwrap()
    }

    fn admits(&self, domain: &str, arrival: Arrival) -> bool {
        matches!(
            (self.reach.get(domain), arrival),
            (Some(_), Arrival::Loopback) | (Some(Reach::Ip), Arrival::Ip)
        )
    }

    fn sample(&self) -> Sampled {
        self.samples.lock().unwrap().next_sample()
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn kernel(&self) -> Kernel<'_> {
        Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            max_race_runs: RACE_RUNS,
            initial_backoff: std::time::Duration::ZERO,
            max_backoff: std::time::Duration::ZERO,
            ..OnRetryable::default()
        })
    }

    async fn run(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        let sampled = self.sample();
        let cover = book.cover.clone();
        let handled = match self.kernel().handle_any(&self.store, book, &sampled).await {
            Ok(Answer::Accepted(handled)) => handled,
            Ok(Answer::Refused(rejected)) => return Err(Failure::Rejected(rejected)),
            Err(failure) => return Err(widen(failure)),
        };
        Ok(answered(handled, cover))
    }

    async fn fact(&self, book: ReferenceBook) -> Result<Answered, Failure<Rejected>> {
        let sampled = self.sample();
        let cover = book.cover.clone();
        let handled = self
            .kernel()
            .record_any(&self.store, book, &sampled)
            .await
            .map_err(widen)?;
        Ok(answered(handled, cover))
    }
}

/// A failure that cannot be a refusal, as one that may.
fn widen(failure: Failure<std::convert::Infallible>) -> Failure<Rejected> {
    match failure {
        Failure::Rejected(never) => match never {},
        Failure::Downstream {
            path,
            error,
            dead_letters,
        } => Failure::Downstream {
            path,
            error,
            dead_letters,
        },
        Failure::Kernel(error) => Failure::Kernel(error),
        Failure::Projection {
            committed,
            failures,
            dead_letters,
        } => Failure::Projection {
            committed,
            failures,
            dead_letters,
        },
    }
}

fn answered(handled: Handled, cover: Option<Cover>) -> Answered {
    let events = handled
        .books()
        .into_iter()
        .find(|book| book.cover == cover)
        .unwrap_or(EventBook {
            cover,
            ..EventBook::default()
        });
    Answered::Accepted {
        events: Some(events),
        delivery: handled.delivery(),
    }
}

impl Edge for KernelEdge {
    async fn serve(&self, book: CommandBook, arrival: Arrival) -> Result<Answered, Unserved> {
        self.served.fetch_add(1, Ordering::SeqCst);
        let domain = book
            .cover
            .as_ref()
            .map(|c| c.aggregate.clone())
            .unwrap_or_default();
        if !self.admits(&domain, arrival) {
            return Err(Unserved::Hidden { domain });
        }
        self.run(book).await.map_err(Unserved::Failed)
    }

    async fn handle(&self, book: CommandBook) -> Result<Answered, Failure<Rejected>> {
        self.run(book).await
    }

    async fn record(&self, book: ReferenceBook) -> Result<Answered, Failure<Rejected>> {
        self.fact(book).await
    }

    async fn serve_record(
        &self,
        book: ReferenceBook,
        arrival: Arrival,
    ) -> Result<Answered, Unserved> {
        let domain = book
            .cover
            .as_ref()
            .map(|c| c.aggregate.clone())
            .unwrap_or_default();
        if !self.admits(&domain, arrival) {
            return Err(Unserved::Hidden { domain });
        }
        self.fact(book).await.map_err(Unserved::Failed)
    }

    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        let slice = angzarr_embedded::angzarr_ports::EventStore::read(
            self.store.inner(),
            stream,
            from,
            None,
        )
        .await?;
        Ok(slice.pages)
    }

    async fn head(&self, cover: &Cover) -> Result<u64, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        Ok(
            angzarr_embedded::angzarr_ports::EventStore::head(self.store.inner(), stream)
                .await?
                .next_sequence,
        )
    }
}

pub(crate) const SESSION_ME: &str = "5f0c7a52-1111-5111-8111-000000000001";
pub(crate) const SESSION_OTHER: &str = "5f0c7a52-2222-5222-8222-000000000002";

pub(crate) fn uuid(text: &str) -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::parse_str(text).unwrap().as_bytes())
}

/// A command as the core sends its own.
pub(crate) fn command_book(cover: Cover, message: impl DomainMessage) -> CommandBook {
    CommandBook::command(cover, Any::from_msg(&message.to_wire()).unwrap())
}

/// A fact as the listener delivers one, built here and not by `RunnerFact`, so a
/// fixture never depends on the code under test.
pub(crate) fn fact_book(
    cover: Cover,
    message: impl DomainMessage,
    external_id: &str,
) -> ReferenceBook {
    ReferenceBook::fact(
        cover,
        Any::from_msg(&message.to_wire()).unwrap(),
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

/// The origin of an external fact's page.
pub(crate) fn origin_of(page: &FactPage) -> &FactOrigin {
    match page.provenance.as_ref() {
        Some(fact_page::Provenance::External(origin)) => origin,
        other => panic!("an external fact: {other:?}"),
    }
}

/// One caller: a session with one live run.
pub(crate) struct Party {
    pub(crate) identity: Identity,
}

pub(crate) struct World {
    pub(crate) edge: Arc<KernelEdge>,
    pub(crate) me: Party,
    pub(crate) other: Party,
}

impl World {
    /// Two sessions, each with its first run enqueued: `me`
    /// an owner (depth 0), `other` another session's owner.
    pub(crate) async fn new() -> World {
        let edge = Arc::new(KernelEdge::new());
        let me = World::party(&edge, SESSION_ME, "amber-swift-owl", 0).await;
        let other = World::party(&edge, SESSION_OTHER, "calm-otter-dawn", 0).await;
        World { edge, me, other }
    }

    async fn party(edge: &Arc<KernelEdge>, session: &str, harp: &str, depth: u32) -> Party {
        let session_root = uuid(session);
        let session_cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(session_root.clone()),
            edition: None,
        };
        edge.handle(command_book(
            session_cover,
            sessions::MintSession {
                harp: harp.to_string(),
                project_id: "calm-otter".to_string(),
                project_dir: "/work/proj".to_string(),
                output_dir: format!("/out/{harp}"),
                engine: "claude-code".to_string(),
                origin: sessions::Origin::Session,
                started_at: None,
                depth,
                owner: None,
                workspace: String::new(),
                title: None,
                runtime: String::new(),
            },
        ))
        .await
        .unwrap();
        let run_root = runs::run_root(session, 1);
        let run_cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(run_root.clone()),
            edition: None,
        };
        edge.handle(command_book(
            run_cover,
            runs::EnqueueRun {
                face: None,
                session: session.to_string(),
                incarnation: 1,
                mode: runs::RunMode::Interactive,
                prompt_given: true,
                engine: "claude-code".to_string(),
                drivable_engines: vec!["claude-code".to_string()],
                credential: runs::CredentialEvidence {
                    file_only: false,
                    builtin_variables: Vec::new(),
                    accepted_variables: Vec::new(),
                    accepted_set: false,
                },
                fatal_findings: 0,
                fatal: Vec::new(),
                grant: None,
                untrusted_settings: Vec::new(),
                spec: None,
                session_runtime: String::new(),
                owner: None,
                harp: String::new(),
                open_incarnation: None,
                location: None,
            },
        ))
        .await
        .unwrap();
        let identity = Identity {
            run: run_root.clone(),
            session: session_root,
            incarnation: 1,
            harp: harp.to_string(),
            depth,
        };
        Party { identity }
    }

    /// End `party`'s run, as its runner exiting would.
    pub(crate) async fn end(&self, party: &Party) {
        let book = fact_book(
            party.identity.run_cover(),
            runs::RecordRunExited {
                code: 0,
                signal: 0,
                diagnosis: Default::default(),
            },
            "exit:fixture",
        );
        self.edge.record(book).await.unwrap();
    }
}
