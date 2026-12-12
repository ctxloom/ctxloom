//! The user daemon's files (D-N23): at the OS account's place
//! ([`instance_lock_path`]), the single-instance lock and the discovery file
//! (0600) beside it; under the ctxloom home, the stop request and the log.
//! A hosted child's launch inputs are no file: they ride the event that
//! records its launch (owner ruling 2026-11-25). Every file through the
//! file-system seam, so a test's temporary home is the only place touched.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::giveup::GiveUp;
use crate::LibError;
use file_system::{Fs, Perms};
use local_instance::{FileNames, InstanceError, InstanceFiles};
pub use local_instance::{Instance, Unheld};
use os::Mode;
use run_ports::{
    DaemonExtra, Discovery, DiscoveryError, DAEMON_DIR, DAEMON_LOCK_FILE, DISCOVERY_FILE,
};
use tidemark::MigrateError;

/// The supervisor's own lock, beside the single-instance lock: it is held
/// for as long as a supervisor supervises, so one supervisor runs per
/// daemon directory and the pid it records is known to be a live one. The
/// single-instance lock is the SERVER's (the process that opens the store).
pub const SUPERVISOR_LOCK_FILE: &str = "supervisor.lock";

/// The pid the supervisor records, beside the supervisor's lock.
pub const SUPERVISOR_PID_FILE: &str = "supervisor.pid";

/// The pid of the server the supervisor runs, recorded while it does.
pub const SERVER_PID_FILE: &str = "server.pid";

/// The supervisor's give-up record, beside the pids it records: why it
/// stopped trying, for which build ([`GiveUp`]).
pub const GIVE_UP_FILE: &str = "daemon.gaveup";

/// The daemon's log: what it says while nobody reads its stderr.
pub const LOG_FILE: &str = "daemon.log";

/// The build stamp whose start last purged the store's snapshots, beside the
/// log: a snapshot is a cache of a fold, so a build that may fold otherwise
/// starts none of its predecessor's.
pub const SNAPSHOT_BUILD_FILE: &str = "snapshots.build";

/// The daemon's directory: the user's alone.
const DIR_MODE: u32 = 0o700;

/// The discovery file: the user's alone (it holds the user bearer; other
/// users are what the mode keeps out). On Windows the platform sets no mode:
/// the profile directory's inherited ACL stands (M8).
pub(super) const FILE_MODE: u32 = 0o600;

/// The test-support variable naming the directory the single-instance lock
/// and the discovery file are in, so each test's temporary home keeps its
/// own daemon (and two homes can be made to share one). Read only under
/// `test-support`.
pub const INSTANCE_DIR_VARIABLE: &str = "CTXLOOM_TEST_INSTANCE_DIR";

/// Where the single-instance lock is: ONE per OS account, the discovery file
/// beside it, keyed to the account, never to `CTXLOOM_DATA_DIR` or `HOME`:
/// `account` is the ACCOUNT's default ctxloom home (`<Os::user_home>/.ctxloom`,
/// the daemon module's `account_data_dir`) and the lock
/// `<account>/daemon/daemon.lock`, its daemon directory. So with no
/// `CTXLOOM_DATA_DIR` the lock, the discovery file and the daemon's own files are
/// one directory; two ctxloom homes on one account share the lock, and a
/// client on the other is refused. It is no runtime directory: those are
/// variables (`XDG_RUNTIME_DIR`), absent on macOS and Windows, or shared
/// temp space. `overridden` (a test's, [`INSTANCE_DIR_VARIABLE`]) is the
/// directory instead.
pub fn instance_lock_path(account: &Path, overridden: Option<&Path>) -> PathBuf {
    overridden
        .map_or_else(|| account.join(DAEMON_DIR), Path::to_path_buf)
        .join(DAEMON_LOCK_FILE)
}

/// Whether the test behind the lifeline lock file `path` is gone: its file
/// is not there (its test holds the lock for its life, and a reaper removes
/// only a file whose lock is free), or its lock is taken at once (and let go
/// at once). Held is alive; a file or a lock that cannot be tried is too.
pub fn lifeline_cut(fs: &dyn Fs, path: &Path) -> bool {
    match fs.exists(path) {
        Ok(false) => true,
        Ok(true) | Err(_) => file_lock::lock_within(fs, path, Duration::ZERO).is_ok(),
    }
}

/// The daemon's files of one home.
#[derive(Clone)]
pub struct DaemonFiles {
    pub(super) fs: Arc<dyn Fs>,
    dir: PathBuf,
    lock: PathBuf,
    /// The lock and the discovery record, `local-instance`'s; why it could
    /// not be made when the lock's path names no place for them.
    instance: Result<InstanceFiles, InstanceError>,
}

impl DaemonFiles {
    /// The files of `home`, the single-instance lock where
    /// [`instance_lock_path`] puts it with no override.
    pub fn new(fs: Arc<dyn Fs>, home: &Path) -> DaemonFiles {
        DaemonFiles::with_instance(fs, home, instance_lock_path(home, None))
    }

    /// The files of `home`, the single-instance lock at `lock` and the
    /// discovery file beside it.
    pub fn with_instance(fs: Arc<dyn Fs>, home: &Path, lock: PathBuf) -> DaemonFiles {
        let dir = home.join(DAEMON_DIR);
        let instance_dir = lock.parent().unwrap_or(&dir).to_path_buf();
        let instance = InstanceFiles::new(
            Arc::clone(&fs),
            &instance_dir,
            &FileNames {
                lock: lock
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                record: DISCOVERY_FILE.to_string(),
            },
        );
        DaemonFiles {
            fs,
            dir,
            lock,
            instance,
        }
    }

    /// The instance's lock and record files, or why the lock's path gave none.
    fn instance(&self) -> Result<&InstanceFiles, &InstanceError> {
        self.instance.as_ref()
    }

    /// The file system these files are on.
    pub fn fs(&self) -> &dyn Fs {
        self.fs.as_ref()
    }

    /// The directory of the single-instance lock and the discovery file.
    pub(super) fn instance_dir(&self) -> &Path {
        self.lock.parent().unwrap_or(&self.dir)
    }

    /// Where the discovery file is (or will be published).
    pub fn discovery_path(&self) -> PathBuf {
        self.instance_dir().join(DISCOVERY_FILE)
    }

    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// [`Self::take_instance`], none when it was not taken.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_instance(&self, wait: Duration) -> Option<Instance> {
        self.take_instance(wait).ok()
    }

    /// The single-instance lock (D18, S-e): one daemon per OS account, the
    /// lock whoever serves holds for its life, waited for up to `wait`, or
    /// why it was not taken: another held it for the whole wait
    /// ([`Unheld::Held`]), or it could not be taken at all
    /// ([`Unheld::Failed`]). It says only that one daemon serves (M11):
    /// whether a daemon serves is its health check (`daemon::live`), never
    /// this lock.
    ///
    /// The lock file is made once and never removed or replaced by ctxloom.
    pub fn take_instance(&self, wait: Duration) -> Result<Instance, Unheld> {
        self.instance()
            .map_err(|e| self.unmade(e))?
            .take_instance(wait)
    }

    /// The supervisor's lock ([`SUPERVISOR_LOCK_FILE`]): taken by the one
    /// supervisor of this daemon directory and held while it supervises,
    /// waited for up to `wait`. It guards the supervisor's own records and
    /// is how a client finds the supervisor to stop ([`Self::supervisor`]);
    /// it says nothing of the store, whose lock is the server's
    /// ([`Self::take_instance`]).
    pub fn take_supervision(&self, wait: Duration) -> Result<file_lock::Locked, Unheld> {
        let path = self.instance_dir().join(SUPERVISOR_LOCK_FILE);
        file_lock::lock_within(self.fs.as_ref(), &path, wait).map_err(|e| match e {
            file_lock::LockError::Timeout { .. } => Unheld::Held {
                lock: path.display().to_string(),
            },
            other => Unheld::Failed {
                lock: path.display().to_string(),
                ext_err_txt: other.to_string(),
            },
        })
    }

    /// The lock that could not be had because its files were not made.
    fn unmade(&self, cause: &InstanceError) -> Unheld {
        Unheld::Failed {
            lock: self.lock.display().to_string(),
            ext_err_txt: coded_diagnostic::Diagnostic::code(cause).to_string(),
        }
    }

    /// Record the supervisor's own pid beside the lock it holds.
    pub fn record_supervisor(&self, pid: u32) -> std::io::Result<()> {
        self.write_pid(SUPERVISOR_PID_FILE, pid)
    }

    /// Record the pid of the server the supervisor runs, or (none) that
    /// there is none now.
    pub fn record_server(&self, pid: Option<u32>) -> std::io::Result<()> {
        match pid {
            Some(pid) => self.write_pid(SERVER_PID_FILE, pid),
            None => match self
                .fs
                .remove_file(&self.instance_dir().join(SERVER_PID_FILE))
            {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        }
    }

    /// The pid of the server a supervisor recorded, as it left it.
    pub fn server_pid(&self) -> Option<u32> {
        self.read_pid(SERVER_PID_FILE)
    }

    /// The supervisor of this home: the pid it recorded, while another
    /// process holds the supervisor's lock (a file a killed supervisor left
    /// is none, and its number, reused, is never signalled). The
    /// single-instance lock says nothing here: a server in backoff holds
    /// none, and an orphaned server holds it with no supervisor.
    pub fn supervisor(&self) -> Option<u32> {
        let pid = self.read_pid(SUPERVISOR_PID_FILE)?;
        matches!(
            self.take_supervision(Duration::ZERO),
            Err(Unheld::Held { .. })
        )
        .then_some(pid)
    }

    /// Remove the pids the supervisor `own` recorded, as it ends: only while
    /// they are its own (another supervisor's, which took the lock after it
    /// lost its own, are left).
    pub fn clear_supervisor(&self, own: u32) {
        if self.read_pid(SUPERVISOR_PID_FILE) != Some(own) {
            return;
        }
        for name in [SUPERVISOR_PID_FILE, SERVER_PID_FILE] {
            let _ = self.fs.remove_file(&self.instance_dir().join(name));
        }
    }

    /// Record that the supervisor gave up, 0600, beside its pids: written
    /// whole or not at all.
    pub fn record_give_up(&self, gave_up: &GiveUp) -> std::io::Result<()> {
        self.private_dir(self.instance_dir())?;
        self.fs.write_atomic(
            &self.instance_dir().join(GIVE_UP_FILE),
            &gave_up.encode(),
            Perms::Exact(Mode::from_bits(FILE_MODE)),
        )
    }

    /// What the give-up record says, if there is one this build reads.
    pub fn give_up(&self) -> Option<GiveUp> {
        let bytes = self.fs.read(&self.instance_dir().join(GIVE_UP_FILE)).ok()?;
        GiveUp::decode(&bytes)
    }

    /// Remove the give-up record; none there is no failure.
    pub fn clear_give_up(&self) -> std::io::Result<()> {
        match self.fs.remove_file(&self.instance_dir().join(GIVE_UP_FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn write_pid(&self, name: &str, pid: u32) -> std::io::Result<()> {
        self.private_dir(self.instance_dir())?;
        self.fs.write_atomic(
            &self.instance_dir().join(name),
            pid.to_string().as_bytes(),
            Perms::Exact(Mode::from_bits(FILE_MODE)),
        )
    }

    fn read_pid(&self, name: &str) -> Option<u32> {
        let bytes = self.fs.read(&self.instance_dir().join(name)).ok()?;
        String::from_utf8(bytes).ok()?.trim().parse().ok()
    }

    /// Whether the test behind the lifeline lock file `path` is gone
    /// ([`lifeline_cut`]).
    pub fn lifeline_cut(&self, path: &Path) -> bool {
        lifeline_cut(&*self.fs, path)
    }

    /// Whether `instance` is still the lock at the lock's path: the file it
    /// locked is the file there now. A lock file removed or replaced under a
    /// serving daemon excludes nobody, so the daemon exits once it is not.
    /// What cannot be told is held.
    pub fn still_holds(&self, instance: &Instance) -> bool {
        self.instance()
            .map_or(true, |files| files.still_holds(instance))
    }

    /// Whether the daemon's ctxloom directory (`<home>`, its
    /// store's) is gone: its home deleted (j000100's exit, a test's
    /// temporary home), which the single-instance lock does not always say,
    /// as it may be elsewhere (the account's, while `CTXLOOM_DATA_DIR` names
    /// another home; a test's own place). What cannot be told is there.
    pub fn home_gone(&self) -> bool {
        matches!(self.fs.exists(self.ctxloom_dir()), Ok(false))
    }

    /// The daemon's ctxloom directory as a person reads it, once it is gone
    /// ([`home_gone`](Self::home_gone)); none while it is there.
    pub fn gone_home(&self) -> Option<String> {
        self.home_gone()
            .then(|| self.ctxloom_dir().display().to_string())
    }

    /// The daemon's ctxloom directory, `<home>` (its store's).
    fn ctxloom_dir(&self) -> &Path {
        self.dir.parent().unwrap_or(&self.dir)
    }

    /// The daemon's directory, made if missing and held to 0700 whoever made
    /// it (the single-instance lock may have, with the default mode; an older
    /// install's may be wider). Windows has no modes (M8).
    pub(super) fn private_dir(&self, dir: &Path) -> std::io::Result<()> {
        self.fs.create_dir_all(dir, Mode::from_bits(DIR_MODE))?;
        self.fs.set_permissions(dir, Mode::from_bits(DIR_MODE))
    }

    /// Advertise `discovery` as a record, 0600, in a 0700 directory.
    pub fn publish(&self, discovery: &Discovery) -> std::io::Result<()> {
        let other = |cause: &dyn coded_diagnostic::Diagnostic| {
            std::io::Error::other(cause.code().to_string())
        };
        let files = self.instance().map_err(|e| other(e))?;
        #[cfg(feature = "test-support")]
        self.die_while_publishing(discovery);
        let record = discovery.to_record().map_err(|e| other(&e))?;
        files.publish(&record).map_err(|e| other(&e))
    }

    /// Under test-support, killed outright while the discovery file is
    /// written, when the switch says so (U6): half its bytes are in the
    /// atomic write's own temporary beside it, and the file it replaces is
    /// left as it was (an atomic write, T25).
    // The real body ends in `process::abort`, so no in-process test can run it
    // and tell it from a no-op: only the end-to-end scenario kills the daemon.
    #[cfg(feature = "test-support")]
    #[cfg_attr(test, mutants::skip)]
    fn die_while_publishing(&self, discovery: &Discovery) {
        if !self.take_die_at("discovery") {
            return;
        }
        let Ok(record) = discovery.to_record() else {
            return;
        };
        let bytes = record.encode();
        let partial = self.discovery_path().with_extension("partial");
        let _ = self.fs.write_atomic(
            &partial,
            &bytes[..bytes.len() / 2],
            Perms::Exact(Mode::from_bits(FILE_MODE)),
        );
        std::process::abort();
    }

    /// What the discovery file says, if it says it.
    pub fn discovery(&self) -> Option<Discovery> {
        self.read_discovery().ok().flatten()
    }

    /// [`Self::discovery`], but a file of a format NEWER than this build
    /// reads is [`LibError::DaemonNewer`]: a newer daemon serves, and a
    /// client must not take it for none. An unstamped or too-old file, or a
    /// record this user alone could not have written (a mode wider than
    /// owner-only), is no daemon this build can know, and reads as none.
    ///
    /// The file is a record; the one an older daemon wrote, as protobuf, is
    /// read too ([`Discovery::load`]).
    pub fn read_discovery(&self) -> Result<Option<Discovery>, LibError> {
        match self.instance().map(|files| files.record::<DaemonExtra>()) {
            Ok(Ok(Some(record))) => return Ok(Some(Discovery::from_record(record))),
            // No file or not a record: an older daemon's may be there.
            Ok(Ok(None)) => {}
            // Wider than owner-only, or no place for the files: no daemon.
            Ok(Err(_)) | Err(_) => return Ok(None),
        }
        let Ok(bytes) = self.fs.read(&self.discovery_path()) else {
            return Ok(None);
        };
        match Discovery::load(&bytes) {
            Ok(found) => Ok(Some(found)),
            Err(DiscoveryError::Version(MigrateError::TooNew { found, current })) => {
                Err(LibError::DaemonNewer { found, current })
            }
            Err(_) => Ok(None),
        }
    }

    /// The daemon that holds the single-instance lock, advertises itself
    /// and does not answer its health check (`answers`): the record names
    /// it, the lock is held by another, and `answers` says no. None for no
    /// record, a lock that is free (a file a killed daemon left), or a
    /// daemon that answers.
    pub fn silent_holder(&self, answers: impl Fn(&Discovery) -> bool) -> Option<Discovery> {
        self.instance()
            .ok()?
            .silent_holder::<DaemonExtra>(|record| answers(&Discovery::from_record(record.clone())))
            .map(Discovery::from_record)
    }

    /// Withdraw the advertisement only while it is still `own`: a daemon
    /// whose file another daemon's replaced leaves that one's alone.
    pub fn withdraw_own(&self, own: &Discovery) {
        if let (Ok(files), Ok(record)) = (self.instance(), own.to_record()) {
            files.withdraw_own(&record);
        }
    }

    /// The log file's path.
    pub fn log_path(&self) -> PathBuf {
        self.path(LOG_FILE)
    }

    /// The build stamp the last snapshot purge was for; none where no purge
    /// has been recorded, or its file does not read.
    pub fn snapshot_build(&self) -> Option<String> {
        let bytes = self.fs.read(&self.path(SNAPSHOT_BUILD_FILE)).ok()?;
        Some(String::from_utf8(bytes).ok()?.trim().to_string())
    }

    /// Record that the snapshots were purged for the build `stamp`: 0600, in
    /// the daemon's 0700 directory, written whole or not at all.
    pub fn record_snapshot_build(&self, stamp: &str) -> std::io::Result<()> {
        self.private_dir(&self.dir)?;
        self.fs.write_atomic(
            &self.path(SNAPSHOT_BUILD_FILE),
            stamp.as_bytes(),
            Perms::Exact(Mode::from_bits(FILE_MODE)),
        )
    }

    /// The test-support switch that kills the daemon once a client's write
    /// is applied, before it is answered (slice 3 step 4), taken by the
    /// daemon that finds it: whether it was there.
    #[cfg(feature = "test-support")]
    pub fn take_die_after_apply(&self) -> bool {
        self.fs.remove_file(&self.path(DIE_AFTER_APPLY)).is_ok()
    }

    /// The test-support switch that kills the daemon outright at one step
    /// (slice 4 U6, `test-die-at`, its one line the step's word: `enqueued`,
    /// `minted`, `started`, `turn`, `hook`, `discovery`): whether it names
    /// `step`, taken (removed) when it does, so the daemon started after
    /// finds none.
    #[cfg(feature = "test-support")]
    pub fn take_die_at(&self, step: &str) -> bool {
        let named = self
            .fs
            .read(&self.path(DIE_AT))
            .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).trim() == step);
        named && self.fs.remove_file(&self.path(DIE_AT)).is_ok()
    }

    /// The test-support switch that holds a library write at one point
    /// (`test-hold-at`, its one line the point's word, as `test-die-at`'s):
    /// while the file names `point`, the write waits there, so a test
    /// standing for another process acts between two of its steps and then
    /// removes the file (the race rule: the interleaving is forced, never
    /// waited for). Bounded by `HOLD_MOST`, so a test that never lets go
    /// cannot hang the daemon.
    #[cfg(feature = "test-support")]
    pub fn hold_at(&self, point: &str) {
        let deadline = std::time::Instant::now() + HOLD_MOST;
        while self.is_held_at(point) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Whether `test-hold-at` names `point` now.
    #[cfg(feature = "test-support")]
    pub fn is_held_at(&self, point: &str) -> bool {
        self.fs
            .read(&self.path(HOLD_AT))
            .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).trim() == point)
    }

    /// The instant the test-support switch that holds the scheduler's
    /// alarms (`test-hold-alarms`) holds them at, while it is there: its one
    /// line, seconds since the epoch, written by the test before what it
    /// holds was armed. While it is, the scheduler's clock stands there, so
    /// no alarm armed since comes due; once it is gone the clock is the
    /// system's again (a test that stands for the passing of an alarm's
    /// time lets go of it, so the alarm fires when the test says, never
    /// when a loaded machine is slow: the race rule). A line that is no
    /// number holds them at none (the system's clock).
    #[cfg(feature = "test-support")]
    pub fn alarms_held_at(&self) -> Option<i64> {
        let bytes = self.fs.read(&self.path(HOLD_ALARMS)).ok()?;
        String::from_utf8_lossy(&bytes).trim().parse().ok()
    }

    /// The seconds the daemon's monotonic clock stands ahead by under
    /// test-support (`test-clock-skew`, its one line whole seconds), read
    /// at each reading of the clock: a test that stands for "a lease's time
    /// passes" writes it, so the lease lapses when the test says, never when
    /// a loaded machine is slow (the race rule). Absent or no number, none.
    #[cfg(feature = "test-support")]
    pub fn clock_skew(&self) -> std::time::Duration {
        self.fs
            .read(&self.path(CLOCK_SKEW))
            .ok()
            .and_then(|bytes| String::from_utf8_lossy(&bytes).trim().parse().ok())
            .map_or(std::time::Duration::ZERO, std::time::Duration::from_secs)
    }

    /// The test-support switch that makes the daemon deaf to a stop and a
    /// drain (`test-deaf-to-stop`): while it is there, each is taken and
    /// ignored, so a test sees a daemon that will not exit.
    #[cfg(feature = "test-support")]
    pub fn deaf_to_stop(&self) -> bool {
        self.fs.exists(&self.path(DEAF_TO_STOP)).unwrap_or(false)
    }

    /// The test-support switch that wedges the daemon's loop
    /// (`test-wedge-loop`): while it is there at a round, the loop stops for
    /// good, as one stuck in a deadlock does, so a test sees what ends a
    /// daemon whose loop runs no round.
    #[cfg(feature = "test-support")]
    pub fn wedge_loop(&self) -> bool {
        self.fs.exists(&self.path(WEDGE_LOOP)).unwrap_or(false)
    }

    /// The test-support switch that replaces the daemon's idle limit
    /// (`test-idle-seconds`, its one line whole seconds, `0` allowed), read
    /// again each round: a test that stands for "the idle time passes"
    /// starts the daemon with a long limit, makes it busy, then writes this,
    /// so the transition is forced once the setup is done and never waited
    /// for on a loaded host (the race rule). None, or a line that is no
    /// number, is the daemon's own limit.
    #[cfg(feature = "test-support")]
    pub fn idle_override(&self) -> Option<std::time::Duration> {
        let bytes = self.fs.read(&self.path(IDLE_SECONDS)).ok()?;
        let seconds = String::from_utf8_lossy(&bytes).trim().parse().ok()?;
        Some(std::time::Duration::from_secs(seconds))
    }

    /// The test-support switch that replaces how old the loop's beat may
    /// grow before the daemon's liveness is NOT_SERVING
    /// (`test-stale-after-ms`, its one line whole milliseconds), read once
    /// when the daemon starts, so a test of a stalled daemon (a wedged loop)
    /// sees it stalled in a moment, not after the default's half a minute.
    #[cfg(feature = "test-support")]
    pub fn stale_after_override(&self) -> Option<std::time::Duration> {
        let bytes = self.fs.read(&self.path(STALE_AFTER_MS)).ok()?;
        let millis = String::from_utf8_lossy(&bytes).trim().parse().ok()?;
        Some(std::time::Duration::from_millis(millis))
    }

    /// The test-support switch that replaces how long `daemon stop` gives a
    /// daemon that does not answer before it kills it (`test-stall-grace-ms`,
    /// its one line whole milliseconds), so a test of the kill does not wait
    /// the default's seconds.
    #[cfg(feature = "test-support")]
    pub fn stall_grace_override(&self) -> Option<std::time::Duration> {
        let bytes = self.fs.read(&self.path(STALL_GRACE_MS)).ok()?;
        let millis = String::from_utf8_lossy(&bytes).trim().parse().ok()?;
        Some(std::time::Duration::from_millis(millis))
    }

    /// The test-support switch that fails the daemon's start-up catch-up
    /// (OD-52, `test-start-up-fails`): while it is there, every start-up
    /// attempt (the start's, and each round's again) fails, its why the
    /// file's one line. Never taken: a test removes it to see a later
    /// catch-up succeed.
    #[cfg(feature = "test-support")]
    pub fn start_up_fails(&self) -> Option<String> {
        let bytes = self.fs.read(&self.path(START_UP_FAILS)).ok()?;
        Some(String::from_utf8_lossy(&bytes).trim().to_string())
    }
}

/// The kill switch's file, in the daemon's directory.
#[cfg(feature = "test-support")]
const DIE_AFTER_APPLY: &str = "test-die-after-apply";

/// The test-support switch that kills a daemon at a step (slice 4 U6).
#[cfg(feature = "test-support")]
const DIE_AT: &str = "test-die-at";

/// The test-support switch that holds a write at a point (`test-hold-at`).
#[cfg(feature = "test-support")]
const HOLD_AT: &str = "test-hold-at";

/// The test-support switch that holds the scheduler's alarms.
#[cfg(feature = "test-support")]
const HOLD_ALARMS: &str = "test-hold-alarms";

/// The test-support switch that moves the daemon's monotonic clock on.
#[cfg(feature = "test-support")]
const CLOCK_SKEW: &str = "test-clock-skew";

/// The longest a write is held at a point.
#[cfg(feature = "test-support")]
const HOLD_MOST: std::time::Duration = std::time::Duration::from_secs(30);

/// The test-support switch that replaces the daemon's idle limit.
#[cfg(feature = "test-support")]
const IDLE_SECONDS: &str = "test-idle-seconds";

/// The test-support switch that replaces the loop beat's staleness bound.
#[cfg(feature = "test-support")]
const STALE_AFTER_MS: &str = "test-stale-after-ms";

/// The test-support switch that replaces the grace before a stalled
/// daemon is killed.
#[cfg(feature = "test-support")]
const STALL_GRACE_MS: &str = "test-stall-grace-ms";

/// The test-support switch that fails a daemon's start-up catch-up (OD-52).
#[cfg(feature = "test-support")]
const START_UP_FAILS: &str = "test-start-up-fails";

/// The test-support switch that makes the daemon ignore a stop and a drain.
#[cfg(feature = "test-support")]
const DEAF_TO_STOP: &str = "test-deaf-to-stop";

/// The test-support switch that wedges the daemon's loop.
#[cfg(feature = "test-support")]
const WEDGE_LOOP: &str = "test-wedge-loop";

#[cfg(test)]
#[path = "files.test.rs"]
mod tests;
