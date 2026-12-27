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

/// Every event of a seat's stream, in order, as the seat's own type; a stream that does not read is empty.
pub async fn events(shop: &Shop, cover: &Cover) -> Vec<SeatEvent> {
    let Ok(pages) = shop.events(cover).await else {
        return Vec::new();
    };
    pages
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .filter_map(|any| SeatEvent::from_any(any).ok())
        .collect()
}
