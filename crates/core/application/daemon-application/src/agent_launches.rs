//! The one-time migration of a store recorded the old way: an owner's stream
//! holds each child's launch in a legacy `ChildLaunched`, and the child's own
//! stream holds none. A reader of the board still reads the legacy record as
//! the child's launch; this records it where the launch now lives, so every
//! start reads one place.

use angzarr_embedded::v1::Cover;
use angzarr_embedded::Failure;
use run_ports::Edge;

use crate::daemon::Daemon;

impl<E: Edge + 'static> Daemon<E> {
    /// The migration, at the start, after the read models caught up: each
    /// child that is minted or still held, and whose own stream records no
    /// launch, has its owner's legacy launch recorded on its own stream
    /// (`sessions::agent_launch_book`, keyed `agent-launched:<session>`: a
    /// rerun answers DUPLICATE), and only then is the marker recorded
    /// (`store_migrations::AGENT_LAUNCH_MIGRATION`). A start that finds the
    /// marker does nothing: a launch is recorded by its hand-off from then on,
    /// and none is recorded the old way again. The marker is read as the
    /// stream itself, the write side reading no projection for it.
    pub(crate) async fn migrate_agent_launches(&mut self) -> Result<(), String> {
        let name = store_migrations::AGENT_LAUNCH_MIGRATION;
        let cover = Cover {
            domain: store_migrations::STORE_MIGRATION_DOMAIN.to_string(),
            root: Some(store_migrations::store_migration_root(name)),
            edition: None,
        };
        let marker = self
            .edge
            .events(&cover, 0)
            .await
            .map_err(|e| format!("the {name} migration's marker is unreadable: {e:?}"))?;
        if !marker.is_empty() {
            return Ok(());
        }
        // Copied out, the board's lock let go before anything is written.
        let owed = self.board.projector().board().unrecorded_launches();
        for (child, launch) in owed {
            let book = sessions::agent_launch_book(&child, launch)
                .map_err(|e| format!("the {name} migration, {child}: {e:?}"))?;
            // A DUPLICATE answer (a rerun) and a recorded one are the same to
            // it: the launch is on the child's stream either way.
            match self.edge.handle(book).await {
                Ok(_) | Err(Failure::Projection { .. } | Failure::Downstream { .. }) => {}
                Err(other) => return Err(format!("the {name} migration, {child}: {other:?}")),
            }
        }
        let applied = store_migrations::RecordMigrationApplied {
            name: name.to_string(),
        };
        let key = store_migrations::store_migration_key(name);
        match self
            .edge
            .handle(sessions::fact_book(cover, &applied, &key))
            .await
        {
            Ok(_) | Err(Failure::Projection { .. } | Failure::Downstream { .. }) => Ok(()),
            Err(other) => Err(format!("the {name} migration's marker: {other:?}")),
        }
    }
}
