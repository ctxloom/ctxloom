use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::pipes::{ring_all, wait_for_listeners, Pipe};
use worker_ports::{Moment, Moments};

/// The moments of a test home. A scenario names a moment and says what happens to a process that reaches it: it is
/// killed (the first to come, once), or held until the scenario lets it go. A process that reaches a moment nobody named
/// goes on. A process held here holds its thread: it is for processes of a test, never a task that others share.
#[derive(Clone, Debug)]
pub struct TestMoments {
    dir: PathBuf,
}

fn checked(name: &str) -> io::Result<&str> {
    match !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        true => Ok(name),
        false => Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("not a moment's name: {name}"),
        )),
    }
}

impl TestMoments {
    pub fn open(home: &Path) -> io::Result<TestMoments> {
        let dir = home.join("moments");
        fs::create_dir_all(&dir)?;
        Ok(TestMoments { dir })
    }

    fn file(&self, name: &str, kind: &str) -> PathBuf {
        self.dir.join(format!("{name}.{kind}"))
    }

    /// The first process to reach the moment is killed at once (SIGKILL: no handler, no cleanup); the second is not.
    pub fn kill(&self, name: &str) -> io::Result<()> {
        fs::write(self.file(checked(name)?, "kill"), "")
    }

    /// Every process that reaches the moment waits there until [`TestMoments::release`].
    pub fn hold(&self, name: &str) -> io::Result<()> {
        let name = checked(name)?;
        fs::create_dir_all(self.file(name, "held"))?;
        fs::write(self.file(name, "hold"), "")
    }

    /// Blocks until `count` processes are held at the moment.
    pub fn wait_held(&self, name: &str, count: usize) -> io::Result<()> {
        let name = checked(name)?;
        fs::create_dir_all(self.file(name, "held"))?;
        wait_for_listeners(
            &self.file(name, "held"),
            &self.file(name, "arrivals"),
            count,
        )
    }

    /// Lets go every process held at the moment, in one pass, and any that comes later passes at once. Returns how many
    /// it let go.
    pub fn release(&self, name: &str) -> io::Result<usize> {
        let name = checked(name)?;
        match fs::remove_file(self.file(name, "hold")) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        ring_all(&self.file(name, "held"))
    }

    fn pass(&self, name: &str) -> io::Result<()> {
        if fs::rename(self.file(name, "kill"), self.file(name, "killed")).is_ok() {
            // SAFETY: killing this very process; nothing after it runs.
            unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
        }
        let hold = self.file(name, "hold");
        if !hold.exists() {
            return Ok(());
        }
        let pipe = Pipe::create(&self.file(name, "held"))?;
        ring_all(&self.file(name, "arrivals"))?;
        // Looking again after listening: a release that came between has removed the file, and rung this pipe or not.
        if hold.exists() {
            pipe.wait()?;
        }
        Ok(())
    }
}

impl Moments for TestMoments {
    fn reached(&self, moment: Moment) {
        let name = checked(moment.name()).expect("a moment's name");
        self.pass(name).expect("the test moments are reachable");
    }
}
