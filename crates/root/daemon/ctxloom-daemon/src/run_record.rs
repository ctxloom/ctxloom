//! Where the threads that host the daemon's runs record the stop a frontend
//! is to be told (`RequestStop`): on the run's own stream, through the
//! daemon's edge. A watch tails it from there (`daemon_api::StreamRunLog`).

use std::sync::Arc;

use angzarr_embedded::v1::{Cover, Uuid};
use daemon_application::RunRecord;
use run_ports::Edge;

/// The run's cover: its stream is rooted on its id; [`sessions::IdInvalid`]
/// for a run id that names none.
fn cover(run: &str) -> Result<Cover, sessions::IdInvalid> {
    let root = sessions::parse_id(run)?;
    Ok(Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    })
}

/// Records through `edge`, driven on `runtime` (the hosting thread waits for
/// the answer: it is the run's last act).
pub(crate) struct EdgeRunRecord<E> {
    pub(crate) edge: Arc<E>,
    pub(crate) runtime: tokio::runtime::Handle,
}

impl<E: Edge + 'static> EdgeRunRecord<E> {
    fn send(&self, book: impl Into<run_ports::Book>) {
        let book = book.into();
        let edge = Arc::clone(&self.edge);
        let (tell, heard) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            let _ = tell.send(edge.send(book).await.is_ok());
        });
        let _ = heard.recv();
    }
}

impl<E: Edge + 'static> RunRecord for EdgeRunRecord<E> {
    fn noticed(&self, run: &str, notices: &[&library_application::Notice]) {
        let fact = runs::RecordRunNoticed {
            notices: run_application::diagnosis_of(None, notices.iter().copied()).notices,
        };
        let Ok(cover) = cover(run) else { return };
        self.send(sessions::fact_book(cover, &fact, &format!("noticed:{run}")));
    }

    fn stop(&self, run: &str, reason: &str) {
        if let Some(book) = stop_book(run, reason) {
            self.send(book);
        }
    }
}

/// A terminal run's bootstrap token, minted and recorded through `edge` by
/// the one mechanism a driven child's runner is given its token by
/// ([`daemon_application::record_bootstrap`]), run on `runtime` while the
/// hosting thread waits.
pub(crate) struct EdgeCredentials<E> {
    pub(crate) edge: Arc<E>,
    pub(crate) tokens: Arc<dyn run_ports::TokenSource>,
    pub(crate) runtime: tokio::runtime::Handle,
}

impl<E: Edge + 'static> daemon_application::RunCredentials for EdgeCredentials<E> {
    fn bootstrap(&self, run: &str) -> Result<run_ports::Token, String> {
        let root = sessions::parse_id(run).map_err(|e| format!("{e:?}"))?;
        let root = Uuid::from_bytes(*root.as_bytes());
        let (edge, tokens) = (Arc::clone(&self.edge), Arc::clone(&self.tokens));
        let (tell, heard) = std::sync::mpsc::channel();
        self.runtime.spawn(async move {
            let _ = tell.send(daemon_application::record_bootstrap(&*edge, &*tokens, &root).await);
        });
        heard
            .recv()
            .unwrap_or_else(|_| Err("the daemon's runtime ended".to_string()))
    }
}

/// `RequestStop` for `reason` on `run`'s stream, keyed by the run so a second
/// is a duplicate; none for a run id that names no run.
pub(crate) fn stop_book(run: &str, reason: &str) -> Option<angzarr_embedded::v1::CommandBook> {
    let command = runs::RequestStop {
        reason: reason.to_string(),
        requester: None,
        cause: String::new(),
    };
    let cover = cover(run).ok()?;
    Some(sessions::keyed_book(
        cover,
        &command,
        &format!("stop:{run}"),
    ))
}

#[cfg(test)]
#[path = "run_record.test.rs"]
mod tests;
