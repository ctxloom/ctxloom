//! The keys of the runs and the records that carry them to their runners. A key is made when a run is wished and lives in the daemon's
//! memory as a digest ([`RunKeys`]) and in the run's record on disk as the key itself, for its owner alone: that file is how the
//! runner has it, and how a daemon that was killed has it again. The record holds the address too, which is new at each start of the
//! daemon, so every record is written again then. No key is in an argument, a log or an error.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bearer_token::Token;
use file_system::{Fs, Kind, Perms};
use local_record::PublicCert;
use runner_wire::DoorRecord;
use worker_ports::{DoorError, RunDoor};

use crate::attach::Attached;
use crate::error::RunnerDoorError;
use crate::keys::{RunCaller, RunKeys};

/// Where a key's 32 bytes come from: the program's own source of randomness.
pub type Entropy = Arc<dyn Fn() -> Result<[u8; 32], String> + Send + Sync>;

struct Held {
    worker: String,
    session: String,
    key: Token,
}

#[derive(Default)]
struct State {
    /// Where the door is, once it is open: until then no record can say.
    door: Option<(String, PublicCert)>,
    runs: BTreeMap<String, Held>,
}

/// The keys and records of the runs that live.
pub struct RunDoorKeys {
    keys: RunKeys,
    fs: Arc<dyn Fs>,
    dir: PathBuf,
    entropy: Entropy,
    pid: u32,
    state: Mutex<State>,
    /// The runners that are attached: a key of a run that has ended goes when its runner has gone.
    attached: std::sync::OnceLock<Attached>,
}

impl RunDoorKeys {
    /// Records in `dir` (made when the first is written), keys from `entropy`; `pid` is the daemon's, as the records say.
    pub fn new(fs: Arc<dyn Fs>, dir: PathBuf, entropy: Entropy, pid: u32) -> RunDoorKeys {
        RunDoorKeys {
            keys: RunKeys::new(),
            fs,
            dir,
            entropy,
            pid,
            state: Mutex::new(State::default()),
            attached: std::sync::OnceLock::new(),
        }
    }

    /// The runners that attach are asked whether a run's runner is there when the run has ended.
    pub fn attached_to(self: &Arc<Self>, attached: &Attached) {
        let _ = self.attached.set(attached.clone());
        let me = Arc::clone(self);
        attached.on_detach(Arc::new(move |name| me.detached(name)));
    }

    /// The judgement of who calls: the door and angzarr's gate ask this one table.
    pub fn keys(&self) -> RunKeys {
        self.keys.clone()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn path(&self, run: &str) -> PathBuf {
        self.dir.join(format!("{run}.door"))
    }

    /// Where the record of `run`'s door lies, a file for its owner alone: it holds the key and the daemon's address.
    pub fn record_path(&self, run: &str) -> PathBuf {
        self.path(run)
    }

    /// The log of the run's proxy, beside its record, which the runner writes and which goes with the record.
    fn proxy_log(&self, run: &str) -> PathBuf {
        self.dir.join(format!("{run}.proxy.log"))
    }

    fn marker(&self, run: &str) -> PathBuf {
        self.dir.join(format!("{run}.ended"))
    }

    fn attached_as(&self, run: &str) -> Option<String> {
        self.state().runs.get(run).map(|held| {
            if held.worker.is_empty() {
                run.to_owned()
            } else {
                held.worker.clone()
            }
        })
    }

    /// The run has ended. Its key goes on naming it, so that what its runner has yet to deliver is let through, and opens nothing else;
    /// commands to it are answered as over. A mark on the disk says so to a daemon that is started next. The key and its record go at
    /// once if no runner is attached and none has spoken to this daemon, and else when the runner has gone ([`RunDoorKeys::detached`]).
    /// Asked twice, it does nothing.
    pub fn ended(&self, run: &str) {
        if !self.keys.has(run) {
            return;
        }
        self.keys.end(run);
        let _ = self
            .fs
            .write_atomic(&self.marker(run), b"", Perms::Exact(os::Mode::PRIVATE_FILE));
        let attached = match (self.attached.get(), self.attached_as(run)) {
            (Some(attached), Some(name)) => attached.attachment(&name).is_some(),
            _ => false,
        };
        // A runner that spoke to this daemon is alive, though it may be on its way back from the daemon that was away and not attached
        // yet: its last deliveries need the key. It goes when the runner has gone, or at the next start of the daemon.
        let there = attached || self.keys.was_heard(run);
        if !there {
            self.revoke(run);
        }
    }

    /// The runner attached as `name` is gone: the keys of the runs that have ended and were its are taken back with their records.
    pub fn detached(&self, name: &str) {
        let done: Vec<String> = self
            .state()
            .runs
            .iter()
            .filter(|(run, held)| {
                let own = if held.worker.is_empty() {
                    run.as_str()
                } else {
                    held.worker.as_str()
                };
                own == name
            })
            .map(|(run, _)| run.clone())
            .filter(|run| self.keys.is_ended(run))
            .collect();
        for run in done {
            self.revoke(&run);
        }
    }

    /// The session has ended: each of its runs is as one that has ended.
    pub fn session_ended(&self, session: &str) {
        let runs: Vec<String> = self
            .state()
            .runs
            .iter()
            .filter(|(_, held)| held.session == session)
            .map(|(run, _)| run.clone())
            .collect();
        for run in runs {
            self.ended(&run);
        }
    }

    /// The keys of every run of `session` are taken back, with their records: the session has ended, with a run or without one.
    pub fn revoke_session(&self, session: &str) {
        let runs: Vec<String> = self
            .state()
            .runs
            .iter()
            .filter(|(_, held)| held.session == session)
            .map(|(run, _)| run.clone())
            .collect();
        for run in runs {
            self.revoke(&run);
        }
    }

    /// Whether a key is held for the run whose stream has `root`: a run that has none is over, or was never begun.
    pub fn holds_run_with_root(&self, root: &[u8]) -> bool {
        self.state()
            .runs
            .keys()
            .any(|run| worker_rules::run_root(run).as_slice() == root && !self.keys.is_ended(run))
    }

    /// The keys of the runs whose records are in the directory, admitted again: the daemon that was killed has them as the one that
    /// was not. A record that cannot be read is no key and is left as it is. How many were found.
    pub fn restore(&self) -> usize {
        let Ok(entries) = self.fs.read_dir(&self.dir) else {
            return 0;
        };
        let mut found = 0;
        for entry in entries {
            if entry.kind != Kind::File {
                continue;
            }
            // What a daemon that was killed between staging a record and renaming it left: a key in a file that no run's record is.
            // Only a name of the door's own staging (a dot, a record's name, a suffix, `.tmp`) goes.
            let name = entry.name.to_string_lossy().into_owned();
            if name.starts_with('.') && name.contains(".door.") && name.ends_with(".tmp") {
                let _ = self.fs.remove_file(&self.dir.join(&entry.name));
                continue;
            }
            let Some(record) = self
                .fs
                .read(&self.dir.join(&entry.name))
                .ok()
                .and_then(|bytes| DoorRecord::decode(&bytes))
            else {
                continue;
            };
            // A file's name is the run's; a record that says another run is not trusted for it.
            if Path::new(&format!("{}.door", record.run)) != Path::new(&entry.name) {
                continue;
            }
            self.keys.admit(
                &record.key,
                RunCaller {
                    worker: record.worker.clone(),
                    session: record.session.clone(),
                    run: record.run.clone(),
                },
            );
            // A run that had ended when the daemon before this one was killed may have a runner that is behind with the last of what it
            // delivers: its key names it still and opens nothing else, until the runner has gone or the time to connect is over.
            let ended = self.fs.exists(&self.marker(&record.run)).unwrap_or(false);
            let run = record.run.clone();
            self.state().runs.insert(
                record.run,
                Held {
                    worker: record.worker,
                    session: record.session,
                    key: record.key,
                },
            );
            if ended {
                self.keys.end(&run);
            }
            found += 1;
        }
        found
    }

    /// The time that runners have to connect after a start is over: the key of a run that has ended, and that no runner is attached to,
    /// goes with its record.
    pub fn drop_ended_without_a_runner(&self) {
        let runs: Vec<String> = self
            .state()
            .runs
            .keys()
            .filter(|run| self.keys.is_ended(run))
            .cloned()
            .collect();
        for run in runs {
            let attached = match (self.attached.get(), self.attached_as(&run)) {
                (Some(attached), Some(name)) => attached.attachment(&name).is_some(),
                _ => false,
            };
            if !attached {
                self.revoke(&run);
            }
        }
    }

    /// The door is open at `endpoint`, which presents `cert`: every record is written again with them (the runners read them anew
    /// at each attempt), and the records of the runs that are wished from now on say so too. The failures are all of those that could not be
    /// written: the rest were.
    pub fn opened(&self, endpoint: &str, cert: PublicCert) -> Result<(), Vec<RunnerDoorError>> {
        let runs: Vec<(String, String, String, Token)> = {
            let mut state = self.state();
            state.door = Some((endpoint.to_owned(), cert.clone()));
            state
                .runs
                .iter()
                .map(|(run, held)| {
                    (
                        run.clone(),
                        held.worker.clone(),
                        held.session.clone(),
                        held.key.clone(),
                    )
                })
                .collect()
        };
        // Each is tried, whatever came of the one before: one record that cannot be written leaves the others with the old address. A
        // record that failed is written when its run's key is asked for again.
        let failures: Vec<RunnerDoorError> = runs
            .into_iter()
            .filter_map(|(run, worker, session, key)| {
                self.write(&run, (&worker, &session), &key, endpoint, &cert)
                    .err()
            })
            .collect();
        match failures.is_empty() {
            true => Ok(()),
            false => Err(failures),
        }
    }

    /// The runs that hold a key, with their workers: for the daemon to judge, from the workers' own records, which of them still live.
    /// A list that the daemon projects is not the judge: a run that was wished and not yet projected lives all the same.
    pub fn runs(&self) -> Vec<(String, String)> {
        self.state()
            .runs
            .iter()
            .map(|(run, held)| (held.worker.clone(), run.clone()))
            .collect()
    }

    /// Records in the directory that no key of ours has (damaged, or of a run that is no more) are of no use to anybody: they go.
    pub fn sweep_records(&self) {
        let Ok(entries) = self.fs.read_dir(&self.dir) else {
            return;
        };
        for entry in entries {
            let name = entry.name.to_string_lossy().into_owned();
            if let Some(run) = name
                .strip_suffix(".door")
                .or_else(|| name.strip_suffix(".proxy.log"))
            {
                if !self.keys.has(run) {
                    let _ = self.fs.remove_file(&self.dir.join(&entry.name));
                }
            }
        }
    }

    fn write(
        &self,
        run: &str,
        (worker, session): (&str, &str),
        key: &Token,
        endpoint: &str,
        cert: &PublicCert,
    ) -> Result<(), RunnerDoorError> {
        let path = self.path(run);
        let failed = |why: String| RunnerDoorError::CannotWriteRecord {
            path: path.display().to_string(),
            ext_err_txt: why,
        };
        let bytes = DoorRecord {
            worker: worker.to_owned(),
            session: session.to_owned(),
            run: run.to_owned(),
            endpoint: endpoint.to_owned(),
            cert: cert.clone(),
            key: key.clone(),
            pid: self.pid,
        }
        .encode()
        .ok_or_else(|| failed("the address is not a loopback address".to_owned()))?;
        let bytes = bearer_token::Zeroizing::new(bytes);
        self.fs
            .create_dir_all(&self.dir, os::Mode::from_bits(0o700))
            .and_then(|()| {
                self.fs
                    .write_atomic(&path, &bytes, Perms::Exact(os::Mode::PRIVATE_FILE))
            })
            .map_err(|e| failed(e.to_string()))
    }

    fn make(&self, (worker, session): (&str, &str), run: &str) -> Result<(), RunnerDoorError> {
        let door = {
            let state = self.state();
            if state.runs.contains_key(run) {
                return Ok(());
            }
            state.door.clone()
        };
        let entropy =
            (self.entropy)().map_err(|e| RunnerDoorError::CannotMakeKey { ext_err_txt: e })?;
        let key = Token::from_bytes(entropy);
        if let Some((endpoint, cert)) = &door {
            // The record first: a key that nobody can read is of no use, and one that was written is found again by `restore`.
            self.write(run, (worker, session), &key, endpoint, cert)?;
        }
        self.keys.admit(
            &key,
            RunCaller {
                worker: worker.to_owned(),
                session: session.to_owned(),
                run: run.to_owned(),
            },
        );
        self.state().runs.insert(
            run.to_owned(),
            Held {
                worker: worker.to_owned(),
                session: session.to_owned(),
                key,
            },
        );
        Ok(())
    }
}

impl RunDoorKeys {
    /// The key of `run`, a run of the new core, made if there is none: it names the run and its `session`, and no worker (a one-off request
    /// has none).
    pub fn ensure_session_key(&self, session: &str, run: &str) -> Result<(), DoorError> {
        self.ensure(("", session), run)
    }

    fn ensure(&self, names: (&str, &str), run: &str) -> Result<(), DoorError> {
        self.make(names, run)
            .map_err(|e| DoorError::new(e.to_string()))?;
        // A record that was lost from the disk is made again from the key in memory.
        let (door, held) = {
            let state = self.state();
            (
                state.door.clone(),
                state
                    .runs
                    .get(run)
                    .map(|h| (h.worker.clone(), h.session.clone(), h.key.clone())),
            )
        };
        if let (Some((endpoint, cert)), Some((worker, session, key))) = (door, held) {
            let current = self
                .fs
                .read(&self.path(run))
                .ok()
                .and_then(|bytes| DoorRecord::decode(&bytes))
                .is_some_and(|record| record.endpoint == endpoint && record.cert == cert);
            if !current {
                self.write(run, (&worker, &session), &key, &endpoint, &cert)
                    .map_err(|e| DoorError::new(e.to_string()))?;
            }
        }
        Ok(())
    }
}

impl RunDoor for RunDoorKeys {
    fn ensure_key(&self, worker: &str, run: &str) -> Result<(), DoorError> {
        self.ensure((worker, ""), run)
    }

    fn revoke(&self, run: &str) {
        self.keys.revoke(run);
        self.state().runs.remove(run);
        let _ = self.fs.remove_file(&self.path(run));
        let _ = self.fs.remove_file(&self.marker(run));
        let _ = self.fs.remove_file(&self.proxy_log(run));
    }
}

impl std::fmt::Debug for RunDoorKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunDoorKeys(redacted)")
    }
}

#[cfg(test)]
#[path = "ended.test.rs"]
mod ended_tests;
