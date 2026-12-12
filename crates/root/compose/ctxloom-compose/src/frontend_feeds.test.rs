//! The run client's pieces: the resume hold that survives a restart, and the
//! poster that puts a fed message on claude's socket as a user line.

use run_control::frontend::{Fed, ResumeHold, WakePoster};

use super::{DiskResume, SocketWake};
use crate::fixtures;

fn fed(sequence: u64, text: &str) -> Fed {
    Fed {
        sequence,
        message_id: format!("m{sequence}"),
        text: text.to_string(),
    }
}

/// The hold keeps the last sequence handled on disk, so a client started again resumes after it; it
/// moves forward only, and a hold never written holds none.
#[test]
fn test_the_resume_hold_survives_a_restart_and_moves_forward_only() {
    let root = fixtures::root();
    let path = root.root().join("s.resumed");
    let hold = DiskResume::at(fixtures::fs(), path.clone());
    assert_eq!(hold.after(), 0);
    hold.advance(7);
    hold.advance(3);
    assert_eq!(hold.after(), 7);
    assert_eq!(DiskResume::at(fixtures::fs(), path).after(), 7);
}

/// A socket nothing listens on refuses the post, which the client answers as a refusal.
#[test]
fn test_a_post_to_a_socket_nothing_listens_on_is_refused() {
    let root = fixtures::root();
    let poster = SocketWake::at(&root.root().join("none.sock"), "run-1").unwrap();
    assert!(poster.post(&fed(1, "hi")).is_err());
}
