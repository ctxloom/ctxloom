//! The delivery model's test seams: the stored-row reads the model's tests check its rows
//! against (a read the production code does not make: it reads the model in memory).

use projection_ports::{Cell, ProjectionError, Query};

use crate::{feed_stored, messages_stored, DeliveryModel, Owed, PendingMessage};

impl DeliveryModel {
    /// What `run` owes its client after `after`, read from the model's rows.
    pub(crate) fn owed_stored(
        &self,
        run: &angzarr_embedded::v1::Uuid,
        after: u64,
    ) -> Result<Vec<Owed>, ProjectionError> {
        let Some(store) = self.0.projection() else {
            return Ok(Vec::new());
        };
        let name = Cell::Text(hex::encode(&run.value));
        let rows = Query::all("owed")
            .whose("run", name.clone())
            .whose("ended", Cell::Integer(0))
            .ordered_by("sequence");
        let rows = if after == 0 {
            rows
        } else {
            rows.past("sequence", i64::try_from(after).unwrap_or(i64::MAX))
        };
        let ended = Query::all("owed")
            .whose("run", name)
            .whose("ended", Cell::Integer(1));
        feed_stored::queried(store.query(&rows)?, store.query(&ended)?, after)
    }

    /// The messages `session` was sent that no run has fed, read from the model's rows.
    pub(crate) fn undelivered(
        &self,
        session: &str,
    ) -> Result<Vec<PendingMessage>, ProjectionError> {
        let Some(store) = self.0.projection() else {
            return Ok(Vec::new());
        };
        let name = Cell::Text(session.to_string());
        for doc in store.query(&Query::all("sessions").whose("session", name.clone()))? {
            if messages_stored::closed(&doc)? {
                return Ok(Vec::new());
            }
        }
        let rows = Query::all("messages")
            .whose("session", name)
            .whose("unsettled", Cell::Integer(1))
            .ordered_by("ord");
        messages_stored::messages_of(store.query(&rows)?)
    }
}
