//! The settings log over the real settings aggregate in an in-memory store.

use angzarr_embedded::testing::{MemoryStore, Samples};
use angzarr_embedded::v1::{event_page, CommandBook, Cover, EventPage, ReferenceBook};
use angzarr_embedded::{
    Answered, Failure, Kernel, OnRetryable, Payload, Registry, Rejected, Sampled, StoreError,
    StreamRef,
};
use run_ports::{Edge, SettingsFile, SettingsFileKind, Unserved};
use std::sync::Mutex;

use super::observed;

/// An edge over the kernel and an in-memory store with only the settings
/// aggregate registered.
struct SettingsEdge {
    registry: Registry,
    store: MemoryStore,
    samples: Mutex<Samples>,
}

impl SettingsEdge {
    fn new() -> SettingsEdge {
        let mut registry = Registry::new();
        user_settings::register_user_settings(
            &mut registry,
            user_settings::SettingsAggregate::default,
        )
        .unwrap();
        SettingsEdge {
            registry,
            store: MemoryStore::default(),
            samples: Mutex::new(Samples::starting_at(1_000)),
        }
    }
}

impl Edge for SettingsEdge {
    async fn serve(&self, book: CommandBook, _: run_ports::Arrival) -> Result<Answered, Unserved> {
        self.handle(book).await.map_err(Unserved::Failed)
    }

    async fn handle(&self, _: CommandBook) -> Result<Answered, Failure<Rejected>> {
        unreachable!("the settings log records facts only")
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a test fake's own in-memory kernel, never the store"
    )]
    async fn record(&self, book: ReferenceBook) -> Result<Answered, Failure<Rejected>> {
        let sampled: Sampled = self.samples.lock().unwrap().next_sample();
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let cover = book.cover.clone();
        let handled = kernel
            .record_any(&self.store, book, &sampled)
            .await
            .map_err(|failure| match failure {
                Failure::Rejected(never) => match never {},
                Failure::Kernel(error) => Failure::Kernel(error),
                Failure::Downstream(downstream) => Failure::Downstream(downstream),
                Failure::Projection {
                    committed,
                    failures,
                    dead_letters,
                } => Failure::Projection {
                    committed,
                    failures,
                    dead_letters,
                },
            })?;
        let events = handled
            .books()
            .into_iter()
            .find(|book| book.cover == cover)
            .unwrap_or(angzarr_embedded::v1::EventBook {
                cover,
                ..Default::default()
            });
        Ok(Answered::Accepted {
            events: Some(events),
            delivery: handled.delivery(),
        })
    }

    async fn events(&self, cover: &Cover, from: u64) -> Result<Vec<EventPage>, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        Ok(
            angzarr_embedded::angzarr_ports::EventStore::read(&self.store, stream, from, None)
                .await?
                .pages,
        )
    }

    async fn head(&self, cover: &Cover) -> Result<u64, StoreError> {
        let stream = StreamRef::try_from(cover)?;
        Ok(
            angzarr_embedded::angzarr_ports::EventStore::head(&self.store, stream)
                .await?
                .next_sequence,
        )
    }
}

fn claude(bytes: &str) -> SettingsFile {
    SettingsFile {
        kind: SettingsFileKind::Claude,
        path: "/home/u/.claude/settings.json".to_string(),
        bytes: Some(bytes.as_bytes().to_vec()),
    }
}

/// The content ids the stream recorded, oldest first.
async fn recorded(edge: &SettingsEdge) -> Vec<String> {
    let cover = Cover {
        aggregate: user_settings::SETTINGS_DOMAIN.to_string(),
        root: Some(user_settings::settings_root()),
        edition: None,
    };
    edge.events(&cover, 0)
        .await
        .unwrap()
        .iter()
        .filter_map(|page| match &page.body {
            Some(event_page::Body::Event(any)) => Some(any),
            _ => None,
        })
        .filter_map(
            |any| match user_settings::UserSettingsEvent::from_any(any).unwrap() {
                user_settings::UserSettingsEvent::SettingsObserved(seen) => Some(seen.content_id),
                user_settings::UserSettingsEvent::HomeWriteNarrowed(_) => None,
            },
        )
        .collect()
}

async fn scan(edge: &SettingsEdge, bytes: &str) -> Option<u64> {
    observed(edge, &[claude(bytes)]).await.unwrap()
}

/// A file reverted A→B→A is recorded again on its return, and the stream
/// reads A back as the file's content.
#[tokio::test]
async fn a_file_reverted_to_earlier_content_is_recorded_again() {
    let edge = SettingsEdge::new();
    scan(&edge, r#"{"a":1}"#).await;
    scan(&edge, r#"{"b":2}"#).await;
    let last = scan(&edge, r#"{"a":1}"#).await;
    let ids = recorded(&edge).await;
    assert_eq!(ids.len(), 3, "A, B, A: {ids:?}");
    assert_eq!(ids[0], ids[2]);
    assert_ne!(ids[0], ids[1]);
    assert_eq!(last, Some(2), "the sequence read is the return to A");
}

/// Scanning an unchanged file again adds nothing to the stream.
#[tokio::test]
async fn an_unchanged_file_scanned_again_adds_no_event() {
    let edge = SettingsEdge::new();
    scan(&edge, r#"{"a":1}"#).await;
    let again = scan(&edge, r#"{"a":1}"#).await;
    assert_eq!(recorded(&edge).await.len(), 1);
    assert_eq!(again, Some(0));
}

fn gone() -> SettingsFile {
    SettingsFile {
        bytes: None,
        ..claude("")
    }
}

/// A file deleted between two observations is recorded absent, once: the
/// scan that finds it gone records its going, and a scan that finds it gone
/// still adds nothing.
#[tokio::test]
async fn a_file_deleted_between_two_observations_is_recorded_absent() {
    let edge = SettingsEdge::new();
    let id = library_tree::content_id(br#"{"a":1}"#);
    scan(&edge, r#"{"a":1}"#).await;
    let last = observed(&edge, &[gone()]).await.unwrap();
    assert_eq!(recorded(&edge).await, [id, String::new()]);
    assert_eq!(last, Some(1), "the sequence read is the going");
    observed(&edge, &[gone()]).await.unwrap();
    assert_eq!(
        recorded(&edge).await.len(),
        2,
        "absent again records nothing"
    );
}

/// A file that was never there records nothing, and one that returns after
/// it was deleted is recorded again.
#[tokio::test]
async fn a_file_never_there_records_nothing_and_one_that_returns_is_recorded() {
    let edge = SettingsEdge::new();
    let none = observed(&edge, &[gone()]).await.unwrap();
    assert_eq!(none, None);
    scan(&edge, r#"{"a":1}"#).await;
    observed(&edge, &[gone()]).await.unwrap();
    scan(&edge, r#"{"a":1}"#).await;
    assert_eq!(recorded(&edge).await.len(), 3, "present, absent, present");
}

/// The stream holds a file's place, presence and content id and none of its bytes: a secret in
/// its `env` is in no recorded event.
#[tokio::test]
async fn a_scanned_file_is_recorded_without_any_of_its_bytes() {
    let edge = SettingsEdge::new();
    scan(&edge, r#"{"env":{"TOKEN":"SECRET-SETTINGS-VALUE"}}"#).await;
    let cover = Cover {
        aggregate: user_settings::SETTINGS_DOMAIN.to_string(),
        root: Some(user_settings::settings_root()),
        edition: None,
    };
    let pages = edge.events(&cover, 0).await.unwrap();
    assert_eq!(pages.len(), 1);
    for page in pages {
        let Some(event_page::Body::Event(any)) = page.body else {
            panic!("not an event");
        };
        let text = String::from_utf8_lossy(&any.value);
        assert!(!text.contains("SECRET-SETTINGS-VALUE"), "{text}");
        assert!(!text.contains("TOKEN"), "{text}");
    }
}
