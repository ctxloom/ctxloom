//! The daemon's own edge as a session's way to send commands ([`Dispatch`]):
//! each command applied under the id its page names, through the core's edge,
//! so the daemon's coordinator handles it and no other process opens the
//! store (ONE WRITER).

use std::sync::Arc;

use angzarr_embedded::v1::{command_page, CommandBook, Cover, DeliveryOutcome, EventPage, Uuid};
use angzarr_embedded::{Failure, StoreError};
use sessions_application::{dispatch_failed, refused, Dispatch, Sending, Sent};

/// The core's edge, each command under the id its caller derived for it.
pub struct EdgeDispatch<E> {
    pub(crate) edge: Arc<E>,
}

impl<E: run_ports::Edge> Dispatch for EdgeDispatch<E> {
    async fn send(
        &mut self,
        _project: &ports::Project,
        mut book: CommandBook,
        id: &Uuid,
    ) -> Sending {
        // A command is applied under the id its page names; a fact's id is
        // its origin's.
        if let Some(page) = book.page.as_mut() {
            if matches!(page.body, Some(command_page::Body::Command(_))) {
                page.command_id = Some(id.clone());
            }
        }
        match self.edge.handle(book).await {
            Ok(answered) => Ok(Ok(Sent {
                duplicate: answered.delivery == DeliveryOutcome::Duplicate,
            })),
            Err(Failure::Rejected(rejected)) => Ok(Err(refused(&rejected))),
            Err(failure) => Err(dispatch_failed(&failure, 1)),
        }
    }

    async fn events(
        &mut self,
        _project: &ports::Project,
        cover: &Cover,
    ) -> Result<Vec<EventPage>, StoreError> {
        self.edge.events(cover, 0).await
    }

    fn dead_letters(&mut self) -> Vec<angzarr_embedded::DeadLetter> {
        Vec::new()
    }
}
