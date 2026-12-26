//! The scripted process: what it hands over is what the peer plays.

use std::io::{BufRead, BufReader, Write};

use super::{scripted_process, SCRIPTED_PID};
use crate::Exit;

/// What the caller writes to the scripted process's stdin is heard by the peer
/// line by line, and what the peer says is read from its stdout.
#[test]
fn the_peer_hears_what_is_written_and_the_caller_reads_what_the_peer_says() {
    let (mut process, mut peer) = scripted_process();
    process.stdin.write_all(b"one\ntwo\n").unwrap();
    assert_eq!(peer.heard().as_deref(), Some("one"));
    assert_eq!(peer.heard().as_deref(), Some("two"));
    peer.say("out");
    let mut line = String::new();
    BufReader::new(&mut process.stdout)
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "out\n");
}

/// Dropping the process's stdin is the peer's end of input.
#[test]
fn dropping_stdin_is_the_peers_end_of_input() {
    let (process, mut peer) = scripted_process();
    drop(process.stdin);
    assert_eq!(peer.heard(), None);
}

/// The peer's exit ends the outputs and answers the wait with that exit; the
/// process is not exited before.
#[test]
fn an_exit_ends_the_outputs_and_answers_the_wait() {
    let (process, peer) = scripted_process();
    assert_eq!(process.process.pid(), SCRIPTED_PID);
    assert_eq!(process.process.try_wait().unwrap(), None);
    peer.say_stderr("it fell over");
    let exit = Exit {
        code: Some(7),
        signal: None,
    };
    peer.exit(exit);
    assert_eq!(process.process.wait().unwrap().exit, exit);
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut { process.stderr }, &mut rest).unwrap();
    assert_eq!(rest, "it fell over");
}

/// A kill ends the scripted process by signal 9, and a later peer exit does not
/// change that.
#[test]
fn a_kill_ends_it_by_signal_and_the_first_ending_stands() {
    let (process, peer) = scripted_process();
    process.process.kill().unwrap();
    peer.exit(Exit {
        code: Some(0),
        signal: None,
    });
    assert_eq!(process.process.wait().unwrap().exit.signal, Some(9));
}

/// A last line with no newline is heard once input ends, then end of input.
#[test]
fn a_last_line_without_its_newline_is_heard_once_input_ends() {
    let (mut process, mut peer) = scripted_process();
    process.stdin.write_all(b"one\nunfinished").unwrap();
    drop(process.stdin);
    assert_eq!(peer.heard().as_deref(), Some("one"));
    assert_eq!(peer.heard().as_deref(), Some("unfinished"));
    assert_eq!(peer.heard(), None);
}
