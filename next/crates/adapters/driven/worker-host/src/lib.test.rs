use coded_diagnostic::catalog::check;

use super::*;

/// Every error has a message that uses exactly its args, and every message has an error.
#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    let problems = check(EN_US.0, EN_US.1, &diagnostic_samples());
    assert_eq!(problems, vec![]);
}

/// The real file system, for tests that look at real modes and real files.
pub(crate) fn real_fs() -> std::sync::Arc<dyn file_system::Fs> {
    std::sync::Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap())
}

/// What a second real process of a test says to the test, after this tag: the test binary prints more of
/// its own on the same output.
const TAG: &str = "WORKER-HOST-TEST: ";

/// Set for the second process, and names what it is to do.
const ROLE_VARIABLE: &str = "WORKER_HOST_TEST_ROLE";

pub(crate) fn say(line: &str) {
    use std::io::Write;
    println!("{TAG}{line}");
    let _ = std::io::stdout().flush();
}

/// Blocks until the test closes the process's input (or ends).
fn wait_for_release() {
    use std::io::Read;
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}

/// A real second process: this test binary, run again for the one test below, which does as `role` says.
/// Ended when this drops, also when the test fails.
pub(crate) struct Second {
    child: std::process::Child,
    out: std::io::BufReader<std::process::ChildStdout>,
}

impl Second {
    pub(crate) fn start(role: &str, vars: &[(&str, &std::ffi::OsStr)]) -> Second {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "tests::a_second_process", "--nocapture"])
            .env(ROLE_VARIABLE, role)
            .envs(vars.iter().copied())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut child = command.spawn().unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        Second { child, out }
    }

    /// The next thing it says: blocks until it does.
    pub(crate) fn hear(&mut self) -> String {
        use std::io::BufRead;
        loop {
            let mut line = String::new();
            assert!(
                self.out.read_line(&mut line).unwrap() > 0,
                "it ended without a word"
            );
            if let Some(said) = line.strip_prefix(TAG) {
                return said.trim_end().to_owned();
            }
        }
    }

    /// Lets it go on: its input is closed.
    pub(crate) fn release(&mut self) {
        drop(self.child.stdin.take());
    }

    pub(crate) fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    pub(crate) fn finish(&mut self) -> std::process::ExitStatus {
        self.release();
        self.child.wait().unwrap()
    }
}

impl Drop for Second {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The second process: only does anything when a test started it so.
#[test]
fn a_second_process() {
    let env = process_env::EnvSnapshot::from_process();
    let Some(role) = env.utf8(ROLE_VARIABLE) else {
        return;
    };
    let places = Places::at(env.utf8("WORKER_HOST_TEST_DATA").unwrap()).unwrap();
    let worker = worker_ports::WorkerName::from(env.utf8("WORKER_HOST_TEST_WORKER").unwrap());
    match role {
        // Takes the lock and says whether it did; holds it until it is let go.
        "holder" => {
            let locks = FileLocks::new(places, real_fs());
            match worker_ports::RunnerLock::take(&locks, &worker) {
                Ok(held) => {
                    say("won");
                    wait_for_release();
                    drop(held);
                }
                Err(_) => say("lost"),
            }
        }
        // Takes the lock, starts a runner that is to outlive it, and says its number.
        "starter" => {
            let locks = FileLocks::new(places.clone(), real_fs());
            let held = worker_ports::RunnerLock::take(&locks, &worker).unwrap();
            let program = std::path::PathBuf::from(env.utf8("WORKER_HOST_TEST_PROGRAM").unwrap());
            let spawner = RunnerSpawner::new(
                places,
                real_fs(),
                program,
                scope_systemd::settings::Settings {
                    daemon_scope: false,
                    ..Default::default()
                },
                process_env::EnvSnapshot::from_process(),
            );
            let spawned = spawner
                .spawn(&worker, &worker_ports::RunId::from("run-1"))
                .unwrap();
            say(&format!("pid {}", spawned.pid()));
            wait_for_release();
            drop(held);
        }
        other => panic!("no role {other}"),
    }
}
