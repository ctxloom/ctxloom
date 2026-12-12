//! A session's liveness read from the run record: its open incarnation and
//! the run's end, as the board folds them. No lock file is asked; the
//! one-open-run rule is the aggregate's, and the board is its reading.

use std::sync::Arc;

use session_ports::{Liveness, LockState};

/// The run record, as a reader of liveness asks it.
pub(crate) trait RunRecord: Send + Sync {
    /// Whether the session has a run open; none: the record holds no such session.
    fn run_open(&self, project_id: &str, harp: &str) -> Option<bool>;
    /// The harps of the project's sessions a move must wait for (`Board::unsettled`).
    fn unsettled(&self, project_id: &str) -> Vec<String>;
}

impl RunRecord for daemon_board::Boards {
    fn run_open(&self, project_id: &str, harp: &str) -> Option<bool> {
        self.board().run_open(project_id, harp)
    }

    fn unsettled(&self, project_id: &str) -> Vec<String> {
        self.board().unsettled(project_id)
    }
}

/// The sessions of one project, read live from the run record.
pub(crate) struct BoardLiveness {
    record: Arc<dyn RunRecord>,
    project_id: String,
}

impl BoardLiveness {
    pub(crate) fn new(record: Arc<dyn RunRecord>, project_id: &str) -> BoardLiveness {
        BoardLiveness {
            record,
            project_id: project_id.to_string(),
        }
    }
}

impl Liveness for BoardLiveness {
    fn lock_state(&mut self, harp: &str) -> LockState {
        read(self.record.run_open(&self.project_id, harp))
    }
}

/// The run record's answer as a lock's: a run open is held, one ended is
/// free, a session the board does not hold is unproven.
pub(crate) fn read(run_open: Option<bool>) -> LockState {
    match run_open {
        Some(true) => LockState::Held,
        Some(false) => LockState::Free,
        None => LockState::Unproven,
    }
}

#[cfg(test)]
#[path = "board_liveness.test.rs"]
mod tests;
