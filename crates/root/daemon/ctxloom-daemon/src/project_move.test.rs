//! The move of a project's directories to its one id (owner rulings
//! 2026-12-08 and 2026-12-09), over a real filesystem and a real git in a
//! temporary home: never the account's own.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use file_system::{Fs, Open, Perms};
use os::Mode;
use session_ports::SessionLock;

use super::{MoveError, Moved, Mover, Split};

const UID: &str = "high-tight-gulf";
const HARP: &str = "crushing-unhappy-switch";
const SESSION: &str = "rocky-unnamable-prognosis";
const AGENT: &str = "developer";

fn fs() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).unwrap())
}

fn env() -> Arc<process_env::EnvSnapshot> {
    Arc::new(process_env::EnvSnapshot::from_process())
}

/// git with a clean identity and none of the caller's environment.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", env().var("PATH").unwrap_or_default())
        .env("HOME", dir)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A ctxloom home with one split project: its checkout's marker says `uid`,
/// its session home and lock are under `projects/<uid>`, and its session's
/// checkout is under the legacy `worktrees/<uid>`, where the session's
/// engine worked (a transcripts folder named for it, a state file keyed by
/// it).
struct World {
    _root: file_system::Rooted,
    fs: Arc<dyn Fs>,
    home: PathBuf,
    project: PathBuf,
    uid: &'static str,
}

impl World {
    fn new(uid: &'static str) -> World {
        let root = file_system::Rooted::temp().unwrap();
        let fs = fs();
        let top = fs.canonicalize(root.root()).unwrap();
        let (home, project) = (top.join("home/.ctxloom"), top.join("project"));
        let world = World {
            _root: root,
            fs,
            home,
            project,
            uid,
        };
        world.dir(&world.project);
        git(&world.project, &["init", "-q"]);
        world.put(&world.project.join("README.md"), "hello\n");
        git(&world.project, &["add", "-A"]);
        git(&world.project, &["commit", "-q", "-m", "initial"]);
        world.put(&world.marker(), &format!("{uid}\n"));
        let checkout = world.legacy_checkout();
        world.dir(checkout.parent().unwrap());
        let at = checkout.display().to_string();
        git(&world.project, &["worktree", "add", "-q", "-b", "dev", &at]);
        let home = world.session_home(uid);
        let folder = engine_claude::transcripts_folder(&at);
        world.put(&home.join("projects").join(&folder).join("t.jsonl"), "{}\n");
        let state = format!(r#"{{"projects": {{"{at}": {{"allowedTools": ["Bash"]}}}}}}"#);
        world.put(&home.join(".claude.json"), &state);
        world.put(&world.lock(uid), "");
        world
    }

    fn put(&self, path: &Path, text: &str) {
        self.dir(path.parent().unwrap());
        self.fs
            .write_atomic(path, text.as_bytes(), Perms::Exact(Mode::FILE))
            .unwrap();
    }

    fn dir(&self, path: &Path) {
        self.fs
            .create_dir_all(path, Mode::from_bits(0o755))
            .unwrap();
    }

    fn exists(&self, path: &Path) -> bool {
        self.fs.exists(path).unwrap()
    }

    fn read(&self, path: &Path) -> String {
        self.fs.read_to_string(path).unwrap()
    }

    fn marker(&self) -> PathBuf {
        self.project.join(".ctxloom/project-id")
    }

    fn legacy_checkout(&self) -> PathBuf {
        isolation_ports::legacy_worktrees_root(&self.home, self.uid)
            .join(SESSION)
            .join(AGENT)
    }

    fn checkout(&self, id: &str) -> PathBuf {
        isolation_ports::session_worktrees(&self.home, id, SESSION).join(AGENT)
    }

    fn session_home(&self, id: &str) -> PathBuf {
        session_ports::session_dir(&self.home, id, SESSION).join("home")
    }

    fn lock(&self, id: &str) -> PathBuf {
        session_ports::lock_path(&self.home, id, SESSION)
    }

    fn split(&self, harp: &str) -> Split {
        Split {
            uid: self.uid.to_string(),
            harp: harp.to_string(),
            root: self.project.display().to_string(),
        }
    }

    fn mover(&self) -> Mover {
        Mover::new(Arc::clone(&self.fs), &self.home, env()).unwrap()
    }

    fn moved(&self, harp: &str) -> Result<Moved, MoveError> {
        self.mover().move_project(&self.split(harp))
    }
}

// The whole move: the project's entry is renamed to its harp, its checkouts
// moved into the entry, git finds them there, the engine's transcripts and
// state follow them, and the marker names the harp. Nothing is left under
// the old id, and nothing was copied: a file opened before the move is the
// same file after it (one rename on one filesystem, 66G or not).
#[test]
fn a_split_project_moves_whole_to_its_harp_by_renames_alone() {
    let w = World::new(UID);
    let open = |path: &Path| w.fs.open(path, Open::Read).unwrap();
    let in_checkout = open(&w.legacy_checkout().join("README.md"));
    let folder = engine_claude::transcripts_folder(&w.legacy_checkout().display().to_string());
    let transcript = w
        .session_home(UID)
        .join("projects")
        .join(&folder)
        .join("t.jsonl");
    let in_home = open(&transcript);

    let moved = w.moved(HARP).unwrap();

    assert_eq!(
        moved,
        Moved {
            renamed: true,
            checkouts: 1,
            homes: 1,
            marker: true,
        }
    );
    let projects = w.home.join("projects");
    assert!(!w.exists(&projects.join(UID)), "the old entry is gone");
    assert!(
        !w.exists(&w.home.join("worktrees").join(UID)),
        "the legacy checkouts are gone"
    );
    let checkout = w.checkout(HARP);
    assert!(w
        .fs
        .same_file(&in_checkout, &checkout.join("README.md"))
        .unwrap());
    let at = checkout.display().to_string();
    let home = w.session_home(HARP);
    let new_folder = engine_claude::transcripts_folder(&at);
    let new_transcript = home.join("projects").join(&new_folder).join("t.jsonl");
    assert!(w.fs.same_file(&in_home, &new_transcript).unwrap());
    let listed = git(&w.project, &["worktree", "list", "--porcelain"]);
    assert!(listed.contains(&at), "{listed}");
    assert_eq!(
        git(&checkout, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(),
        "dev"
    );
    let state = w.read(&home.join(".claude.json"));
    assert!(state.contains(&at), "{state}");
    assert!(
        !state.contains(&w.legacy_checkout().display().to_string()),
        "{state}"
    );
    assert_eq!(w.read(&w.marker()).trim(), HARP);
}

// A live session of the project (its lock held) refuses the move before
// anything is touched, naming the lock: tried again at the next start.
#[test]
fn a_live_session_refuses_the_move_and_nothing_is_touched() {
    let w = World::new(UID);
    let mut locks = liveness::LockFiles::new(Arc::clone(&w.fs), &w.home, UID);
    let _held = locks.hold(SESSION).unwrap();

    let refused = w.moved(HARP).unwrap_err();

    assert_eq!(
        refused,
        MoveError::Live {
            project: UID.to_string(),
            lock: w.lock(UID).display().to_string(),
        }
    );
    assert!(w.exists(&w.legacy_checkout()));
    assert!(w.exists(&w.session_home(UID)));
    assert!(!w.exists(&w.home.join("projects").join(HARP)));
    assert_eq!(w.read(&w.marker()).trim(), UID);
}

// A move made is not made again: the second finds nothing to move.
#[test]
fn a_project_moved_already_moves_nothing() {
    let w = World::new(UID);
    w.moved(HARP).unwrap();
    assert_eq!(w.moved(HARP).unwrap(), Moved::default());
    assert_eq!(w.read(&w.marker()).trim(), HARP);
}

// A project whose id is its harp is renamed nothing: only its legacy
// checkouts move into its entry, and its marker stays.
#[test]
fn a_project_named_by_its_own_id_moves_only_its_legacy_checkouts() {
    let w = World::new(HARP);
    let moved = w.moved(HARP).unwrap();
    assert_eq!(
        moved,
        Moved {
            renamed: false,
            checkouts: 1,
            homes: 1,
            marker: false,
        }
    );
    assert!(w.exists(&w.checkout(HARP).join("README.md")));
    assert!(!w.exists(&w.home.join("worktrees").join(HARP)));
    assert_eq!(w.read(&w.marker()).trim(), HARP);
}

// A marker that names another id than the one moved is someone else's
// decision: it is left as it is.
#[test]
fn a_marker_naming_another_id_is_left_alone() {
    let w = World::new(UID);
    w.put(&w.marker(), "someone-elses-id\n");
    let moved = w.moved(HARP).unwrap();
    assert!(!moved.marker);
    assert_eq!(w.read(&w.marker()).trim(), "someone-elses-id");
}

// A test build never moves the account's own home.
#[test]
fn a_test_build_refuses_the_accounts_own_home() {
    let snapshot = env();
    let own = Path::new(snapshot.home().expect("a home")).join(".ctxloom");
    let refused = Mover::new(fs(), &own, env()).err().expect("refused");
    assert_eq!(
        refused,
        MoveError::OwnHome {
            home: own.display().to_string(),
        }
    );
}

// Every error says its code, and the catalog has its message with exactly
// its args.
#[test]
fn every_move_error_has_its_message_with_exactly_its_args() {
    use coded_diagnostic::Diagnostic;
    let catalog = super::EN_US.1;
    for sample in super::diagnostic_samples() {
        let line = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{} =", sample.code())))
            .unwrap_or_else(|| panic!("{} has no message", sample.code()));
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|r| {
                r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut names: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        names.sort_unstable();
        assert_eq!(names, used, "{}", sample.code());
    }
}

// The marker follows the directory, never leads it: a project with no entry
// under either id has moved nothing, so its marker still names its id (the
// id its client's paths are made by), and it is not moved whole.
#[test]
fn a_project_with_no_entry_keeps_its_marker_and_is_not_moved_whole() {
    let w = World::new(UID);
    w.fs.remove_dir_all(&w.home.join("projects").join(UID))
        .unwrap();
    w.fs.remove_dir_all(&w.home.join("worktrees")).unwrap();
    let moved = w.moved(HARP).unwrap();
    assert_eq!(moved, Moved::default());
    assert_eq!(w.read(&w.marker()).trim(), UID);
    assert!(!w.mover().moved_whole(&w.split(HARP)));
}

// Moved whole: the entry under the harp, nothing under the id, no legacy
// checkouts. Only then is the move recorded on the project's stream.
#[test]
fn a_project_is_moved_whole_only_once_nothing_is_left_under_its_id() {
    let w = World::new(UID);
    assert!(!w.mover().moved_whole(&w.split(HARP)));
    w.moved(HARP).unwrap();
    assert!(w.mover().moved_whole(&w.split(HARP)));
    let own = World::new(HARP);
    own.moved(HARP).unwrap();
    assert!(
        !own.mover().moved_whole(&own.split(HARP)),
        "its id is its harp"
    );
}

// A daemon's start: each project moved, each refusal said with its code and
// left for the next start, and the moves made whole handed back to be
// recorded on their streams; a project with nothing to move says nothing.
#[test]
fn a_start_moves_every_project_and_says_each_refusal_by_its_code() {
    let w = World::new(UID);
    let mut lines = Vec::new();
    let mut locks = liveness::LockFiles::new(Arc::clone(&w.fs), &w.home, UID);
    let held = locks.hold(SESSION).unwrap();
    let recorded = w
        .mover()
        .move_all(&[w.split(HARP)], &mut |l| lines.push(l.to_string()));
    assert!(recorded.is_empty());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("ctxloom-daemon-project-move-live"),
        "{lines:?}"
    );
    drop(held);
    lines.clear();
    let recorded = w
        .mover()
        .move_all(&[w.split(HARP)], &mut |l| lines.push(l.to_string()));
    assert_eq!(recorded, [w.split(HARP)]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines.clear();
    let again = w
        .mover()
        .move_all(&[w.split(HARP)], &mut |l| lines.push(l.to_string()));
    assert_eq!(
        again,
        [w.split(HARP)],
        "recorded again: a resend is a DUPLICATE"
    );
    assert!(lines.is_empty(), "nothing moved, nothing said: {lines:?}");
}
