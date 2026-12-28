use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use supervisor::Program;
use test_dir::TestDir;
use worker_ports::{Moment, Moments};

use super::{Kept, KeptFiles, RELEASED};
use crate::supervise::process::read_record;

fn real_fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap())
}

/// Waits, at the moment a program was let go, until it has ended.
struct UntilItEnded {
    record: PathBuf,
}

impl Moments for UntilItEnded {
    fn reached(&self, moment: Moment) {
        if moment.name() != RELEASED.name() {
            return;
        }
        let fs = real_fs();
        let who = read_record(fs.as_ref(), &self.record).unwrap();
        // SAFETY: a number and a flag; the answer is a new descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, who.pid as libc::pid_t, 0) };
        assert!(fd >= 0, "{}", std::io::Error::last_os_error());
        let mut asked = libc::pollfd {
            fd: fd as i32,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `asked` is one valid pollfd for the length of the call, and the descriptor is ours to close.
        unsafe {
            assert_eq!(libc::poll(&mut asked, 1, 20_000), 1);
            libc::close(asked.fd);
        }
    }
}

/// A program that ends before the start returns was started and has ended; it is not one that could not be started.
#[tokio::test]
async fn a_program_that_ends_as_soon_as_it_runs_was_started() {
    let dir = TestDir::new("kept-short");
    let fs = real_fs();
    let files = KeptFiles {
        lock: dir.path().join("short.lock"),
        record: dir.path().join("short.proc"),
        log: dir.path().join("short.log"),
    };
    let record = files.record.clone();
    let kept = Kept::new(
        "short",
        fs,
        files,
        Box::new(|| Ok(Command::new("true"))),
        Arc::new(UntilItEnded { record }),
    );
    let mut running = kept.start().unwrap_or_else(|why| panic!("{why}"));
    running.ended().await;
}
