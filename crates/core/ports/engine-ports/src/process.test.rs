//! The process seam's value types: a process that never started is an exit
//! with the reason, never a wait that blocks or a handle that panics.

use std::time::Duration;

use crate::{Exit, NeverStarted, ProcessControl, ProcessError};

/// A process that never started answers a wait, and every look after it, with
/// an exit carrying the reason, never blocking.
#[test]
fn a_never_started_wait_is_an_exit_with_its_detail() {
    let process = NeverStarted::because("the container CLI was not found");
    let waited = process
        .wait()
        .expect("a wait on a never-started process answers");
    assert_eq!(
        waited.exit,
        Exit {
            code: None,
            signal: None
        }
    );
    assert_eq!(waited.detail, "the container CLI was not found");
    // A look says the same, without waiting; and the same ever after.
    assert_eq!(process.try_wait().unwrap(), Some(waited.clone()));
    assert_eq!(process.try_wait().unwrap(), Some(waited));
}

/// Terminating or killing a process that never started has nothing to end and
/// succeeds.
#[test]
fn ending_a_never_started_process_is_nothing_to_end() {
    let process = NeverStarted::because("nothing ran");
    assert_eq!(process.pid(), 0);
    assert_eq!(process.terminate(Duration::from_secs(1)), Ok(()));
    assert_eq!(process.kill(), Ok(()));
}

/// A process I/O error carries its code and the system error text as its arg.
#[test]
fn a_process_io_error_says_its_code_and_the_error() {
    use coded_diagnostic::Diagnostic;
    let error = ProcessError::Io {
        error: "Broken pipe (os error 32)".to_string(),
    };
    assert_eq!(error.code(), "run-ports-process-io");
    assert_eq!(error.args()[0].0, "error");
}
