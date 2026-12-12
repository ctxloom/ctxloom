//! The run records a [`crate::RunGate`] reads, read from the store: a run's
//! record is folded from its own stream and its session's each time it is
//! asked, so a gate built after a daemon restart admits what the earlier one
//! did. An attach key's issue is the `RecordRunCredential` fact, keyed per run
//! and kind: the first is recorded, every later one is a DUPLICATE.

use std::sync::Arc;

use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_embedded::v1::{event_page, Cover, DeliveryOutcome, EventPage, Uuid};
use angzarr_embedded::Payload;
use run_ports::{Edge, TokenDigest};
use runs::RunEvent;
use sessions::SessionEvent;

use crate::facts::{credential_book, library_fact_urls, runner_fact_urls};
use crate::identity::Identity;
use crate::run_gate::{Issued, RunFacts, RunRecord, RunRecords};

/// The run records of the store `edge` writes and reads.
pub struct StoreRunRecords<E: Edge> {
    edge: Arc<E>,
}

impl<E: Edge> StoreRunRecords<E> {
    pub fn new(edge: Arc<E>) -> StoreRunRecords<E> {
        StoreRunRecords { edge }
    }

    async fn pages(&self, domain: &str, root: &Uuid) -> Vec<EventPage> {
        let cover = Cover {
            domain: domain.to_string(),
            root: Some(root.clone()),
            edition: None,
        };
        self.edge.events(&cover, 0).await.unwrap_or_default()
    }

    /// The record of the run `root`: none when its stream holds no run, no
    /// bootstrap token was minted for its runner, or it ended.
    async fn read(&self, root: Uuid) -> Option<RunRecord> {
        let run = folded_run(&self.pages(runs::RUN_DOMAIN, &root).await);
        if run.ended.is_some() {
            return None;
        }
        let bootstrap = TokenDigest::from_slice(run.bootstrap_digest.as_deref()?)?;
        let attach = run
            .attach_digest
            .as_deref()
            .and_then(TokenDigest::from_slice);
        let session_root = uuid_of(&run.session)?;
        let session = folded_session(&self.pages(sessions::SESSION_DOMAIN, &session_root).await);
        let grant = session.grant.clone();
        // What the enqueue recorded, and every answered grant ask added.
        let footprint = run.grant.as_ref().and_then(|grant| grant.footprint.clone());
        Some(RunRecord {
            facts: RunFacts {
                identity: Identity {
                    run: root,
                    session: session_root,
                    incarnation: run.incarnation,
                    harp: session.harp,
                    depth: session.depth,
                },
                project_id: session.project_id,
            },
            // The grant the session's launch recorded: none (a primary's, or
            // a launch from before grants) grants no child and no fact
            // beyond what every run may send, and the fed record of a
            // terminal run.
            delegation_limit: grant.as_ref().map_or(0, |grant| grant.delegation_limit),
            fact_urls: fact_urls_of(
                grant.is_some(),
                run.face,
                footprint.as_ref(),
                run.distill.is_some(),
            ),
            bootstrap,
            attach,
            footprint,
        })
    }

    async fn record_attach(&self, root: Uuid, digest: TokenDigest) -> Issued {
        let book = credential_book(&root, runs::CredentialKind::Attach, digest.as_bytes());
        match self.edge.handle(book).await {
            Ok(answered) if answered.delivery == DeliveryOutcome::Applied => {
                let issued = answered
                    .events
                    .iter()
                    .flat_map(|book| &book.pages)
                    .any(|page| {
                        matches!(
                            event_of(page),
                            Some(RunEvent::RunCredentialIssued(issued))
                                if issued.kind == runs::CredentialKind::Attach
                        )
                    });
                match issued {
                    true => Issued::Recorded,
                    false => Issued::Already,
                }
            }
            // A DUPLICATE (a key was issued before), a refusal, or a store
            // that did not answer: no key is issued by this call.
            _ => Issued::Already,
        }
    }
}

impl<E: Edge + 'static> RunRecords for StoreRunRecords<E> {
    fn record<'a>(&'a self, run: &'a str) -> BoxFuture<'a, Option<RunRecord>> {
        Box::pin(async move { self.read(uuid_of(run)?).await })
    }

    fn issue<'a>(&'a self, run: &'a str, digest: TokenDigest) -> BoxFuture<'a, Issued> {
        Box::pin(async move {
            match uuid_of(run) {
                Some(root) => self.record_attach(root, digest).await,
                None => Issued::Already,
            }
        })
    }
}

fn uuid_of(text: &str) -> Option<Uuid> {
    let parsed = uuid::Uuid::parse_str(text).ok()?;
    Some(Uuid::from_bytes(*parsed.as_bytes()))
}

fn event_of(page: &EventPage) -> Option<RunEvent> {
    match &page.body {
        Some(event_page::Body::Event(any)) => RunEvent::from_any(any).ok(),
        _ => None,
    }
}

/// The run as its aggregate folds it.
fn folded_run(pages: &[EventPage]) -> runs::RunState {
    let mut state = runs::RunState::default();
    for page in pages {
        let Some(event) = event_of(page) else {
            continue;
        };
        let recorded = page.meta.as_ref().and_then(|meta| meta.recorded_at);
        runs::apply(&mut state, &event, page.sequence, recorded);
    }
    state
}

fn folded_session(pages: &[EventPage]) -> sessions::SessionState {
    let mut state = sessions::SessionState::default();
    for page in pages {
        let Some(event_page::Body::Event(any)) = &page.body else {
            continue;
        };
        let Ok(event) = SessionEvent::from_any(any) else {
            continue;
        };
        let recorded = page
            .meta
            .as_ref()
            .and_then(|meta| meta.recorded_at)
            .unwrap_or_default();
        sessions::apply(&mut state, &event, recorded);
    }
    state
}

/// The facts the run's runner may record: what the session's grant gives it
/// (every runner fact), or a terminal primary's fed turns alone; the library
/// facts of its steps when its footprint writes a tree; and its distill's
/// outcome when it is a distill's.
fn fact_urls_of(
    granted: bool,
    face: Option<runs::Face>,
    footprint: Option<&runs::Footprint>,
    distilling: bool,
) -> Vec<String> {
    let mut urls = match (granted, face) {
        (true, _) => runner_fact_urls(),
        // A terminal primary has no grant, yet its client records the
        // turns it fed: that fact alone.
        (false, Some(runs::Face::Terminal)) => vec![crate::gate::url::<runs::RecordTurnFed>()],
        (false, _) => Vec::new(),
    };
    let writes = footprint
        .iter()
        .flat_map(|footprint| &footprint.trees)
        .any(|grant| grant.access == runs::GrantAccess::Write);
    if writes {
        urls.extend(library_fact_urls());
    }
    if distilling {
        urls.push(crate::gate::url::<runs::RecordDistillWritten>());
    }
    urls
}

#[cfg(test)]
#[path = "store_records.test.rs"]
mod tests;
