//! The liveness the run record gives: held while a run is open, free once it
//! ended, unproven for a session the board does not hold.

use std::sync::Arc;

use session_ports::{Liveness, LockState};

use super::{read, BoardLiveness};

/// A run open reads as a held lock, an ended run as a free one, and a session the record lacks as
/// unproven.
#[test]
fn an_open_run_reads_held_an_ended_one_free_and_an_unknown_session_unproven() {
    assert_eq!(read(Some(true)), LockState::Held);
    assert_eq!(read(Some(false)), LockState::Free);
    assert_eq!(read(None), LockState::Unproven);
}

/// An empty board proves nothing about any session.
#[test]
fn a_session_the_board_does_not_hold_is_unproven() {
    let mut liveness = BoardLiveness::new(Arc::new(daemon_board::Boards::default()), "calm-otter");
    assert_eq!(liveness.lock_state("kid-harp"), LockState::Unproven);
}
