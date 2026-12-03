//! Where the threads that host the daemon's runs record the stop a frontend
//! is to be told (`RequestStop`): on the run's own stream, through the
//! daemon's edge. A watch tails it from there (`daemon_api::StreamRunLog`).

use std::sync::Arc;

use angzarr_embedded::v1::{Cover, Uuid};
use daemon_application::RunRecord;
use run_ports::Edge;

/// The run's cover: its stream is rooted on its id.
fn cover(run: &str) -> Cover {
    let root = uuid::Uuid::parse_str(run).unwrap_or_default();
    Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    }
}

/// Records through `edge`, driven on `runtime` (the hosting thread waits for
/// the answer: it is the run's last act).
pub(crate) struct EdgeRunRecord<E> {
    pub(crate) edge: Arc<E>,
    pub(crate) runtime: tokio::runtime::Handle,
}

impl<E: Edge + 'static> EdgeRunRecord<E> {
    fn send(&self, book: angzarr_embedded::v1::CommandBook) {
        let edge = Arc::clone(&self.edge);
        let (tell, heard) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            let _ = tell.send(edge.handle(book).await.is_ok());
        });
        let _ = heard.recv();
    }
}

impl<E: Edge + 'static> RunRecord for EdgeRunRecord<E> {
    fn noticed(&self, run: &str, notices: &[&library_application::Notice]) {
        let fact = runs::RecordRunNoticed {
            notices: run_application::client::diagnosis_of(None, notices.iter().copied()).notices,
        };
        self.send(sessions::fact_book(
            cover(run),
            &fact,
            &format!("noticed:{run}"),
        ));
    }

    fn stop(&self, run: &str, reason: &str) {
        let command = runs::RequestStop {
            reason: reason.to_string(),
            requester: None,
            cause: String::new(),
        };
        self.send(sessions::keyed_book(
            cover(run),
            &command,
            &format!("stop:{run}"),
        ));
    }
}
