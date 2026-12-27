//! The daemon's application, as the parts of it reach it: through a cell that is filled once the application has started
//! (the registry is built before the application exists), and the seat's commands and facts through its typed client.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::Payload as _;
use angzarr_embedded_host::App;
use angzarr_store_sqlite::SqliteStore;
use seat::domain::{SeatEvent, SeatRoot};
use seat_rules::seat_root;

use crate::domain::Bug;

pub type Shop = App<Arc<SqliteStore>>;

/// How long a call to the application may take before it is given up: the same as angzarr's own limit of a handler.
pub const LIMIT: Duration = Duration::from_secs(30);

/// The application, when it has started.
#[derive(Clone, Default)]
pub struct Handle(Arc<OnceLock<Arc<Shop>>>);

impl Handle {
    /// Says that the application is there. Once: the first stays.
    pub fn fill(&self, shop: Arc<Shop>) {
        let _ = self.0.set(shop);
    }

    pub fn shop(&self) -> Option<Arc<Shop>> {
        self.0.get().cloned()
    }

    /// The application, or a bug that is retried: what asks before it started asks again.
    pub fn need(&self) -> Result<Arc<Shop>, Bug> {
        self.shop().ok_or_else(|| {
            Bug::new("daemon-app-not-started")
                .retryable(angzarr_embedded::markup::RetryableStatus::Unavailable)
        })
    }
}

/// The root of a seat's stream, as the application names it.
pub fn root(name: &str) -> SeatRoot {
    SeatRoot::of(Uuid::from_bytes(seat_root(name)))
}

/// The cover of a seat's stream.
pub fn cover(name: &str) -> Cover {
    Cover {
        aggregate: "seat".to_owned(),
        root: Some(Uuid::from_bytes(seat_root(name))),
        edition: None,
    }
}

/// The cover of the stream with this root.
pub fn cover_of(root: &Uuid) -> Cover {
    Cover {
        aggregate: "seat".to_owned(),
        root: Some(root.clone()),
        edition: None,
    }
}

/// A record that cannot be read: the store failed, or an event of it does not decode. Never an empty record, which is a record that
/// has nothing in it: a reader that took the one for the other would decide on a seat that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub why: String,
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a record cannot be read: {}", self.why)
    }
}

impl std::error::Error for Unreadable {}

impl From<Unreadable> for Bug {
    /// In a reactor: told again after a while, since the store may be there again, and then dead-lettered.
    fn from(unreadable: Unreadable) -> Bug {
        Bug::new("daemon-app-unreadable")
            .arg("why", unreadable.why)
            .retryable(angzarr_embedded::markup::RetryableStatus::Unavailable)
    }
}

/// Every event of a seat's stream, in order, as the seat's own type. A stream with no event is empty; one that cannot be read, or
/// holds an event that does not decode, is [`Unreadable`].
pub async fn events(shop: &Shop, cover: &Cover) -> Result<Vec<SeatEvent>, Unreadable> {
    let pages = shop
        .events(cover)
        .await
        .map_err(|e| Unreadable { why: e.to_string() })?;
    let mut events = Vec::new();
    for any in pages
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
    {
        events.push(SeatEvent::from_any(any).map_err(|e| Unreadable {
            why: format!("an event does not decode: {e}"),
        })?);
    }
    Ok(events)
}
