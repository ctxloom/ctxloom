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
    /// The sessions the run record holds open, by project id.
    open: Arc<RunRecord>,
}

/// The run record's open runs, as a test sets them.
#[derive(Default)]
struct RunRecord(std::sync::Mutex<Vec<(String, String)>>);

impl crate::board_liveness::RunRecord for RunRecord {
    fn run_open(&self, project_id: &str, harp: &str) -> Option<bool> {
        Some(self.open_runs(project_id).iter().any(|s| s == harp))
    }

    fn open_runs(&self, project_id: &str) -> Vec<String> {
        let held = self.0.lock().unwrap();
        held.iter()
            .filter(|(project, _)| project == project_id)
            .map(|(_, session)| session.clone())
            .collect()
    }
}

impl World {
    fn run_open(&self, project: &str, session: &str) {
        self.open
            .0
            .lock()
            .unwrap()
            .push((project.to_string(), session.to_string()));
    }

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
            open: Arc::default(),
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
        self.project.join(".ctxloom/project")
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
        Mover::new(
            Arc::clone(&self.fs),
            &self.home,
            env(),
            Arc::clone(&self.open) as Arc<dyn crate::board_liveness::RunRecord>,
        )
        .unwrap()
    }

    fn moved(&self, harp: &str) -> Result<Moved, MoveError> {
        self.mover().move_project(&self.split(harp))
    }
}

/// A split project moves whole to its harp by renames alone: its entry, checkouts, transcripts and
/// engine state follow, git finds the checkouts there, the marker names the harp, nothing is left
/// under the old id, and nothing is copied (owner rulings 2026-12-08 and 2026-12-09).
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

/// A live session of the project (its run open) refuses the move before anything is touched,
/// naming the lock, and the move is tried again at the next start.
#[test]
fn a_live_session_refuses_the_move_and_nothing_is_touched() {
    let w = World::new(UID);
    w.run_open(UID, SESSION);

    let refused = w.moved(HARP).unwrap_err();

    assert_eq!(
        refused,
        MoveError::Running {
            project: UID.to_string(),
            session: SESSION.to_string(),
        }
    );
    assert!(w.exists(&w.legacy_checkout()));
    assert!(w.exists(&w.session_home(UID)));
    assert!(!w.exists(&w.home.join("projects").join(HARP)));
    assert_eq!(w.read(&w.marker()).trim(), UID);
}

/// A project already moved moves nothing the second time.
#[test]
fn a_project_moved_already_moves_nothing() {
    let w = World::new(UID);
    w.moved(HARP).unwrap();
    assert_eq!(w.moved(HARP).unwrap(), Moved::default());
    assert_eq!(w.read(&w.marker()).trim(), HARP);
}

/// A project whose id is its harp is not renamed; only its legacy checkouts move into its entry and
/// its marker stays.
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

/// A marker naming another id than the one moved is someone else's decision and is left as it is.
#[test]
fn a_marker_naming_another_id_is_left_alone() {
    let w = World::new(UID);
    w.put(&w.marker(), "someone-elses-id\n");
    let moved = w.moved(HARP).unwrap();
    assert!(!moved.marker);
    assert_eq!(w.read(&w.marker()).trim(), "someone-elses-id");
}

/// A test build refuses to move the account's own home, so no test can touch the real one.
#[test]
fn a_test_build_refuses_the_accounts_own_home() {
    let snapshot = env();
    let own = Path::new(snapshot.home().expect("a home")).join(".ctxloom");
    let refused = Mover::new(fs(), &own, env(), Arc::new(RunRecord::default()))
        .err()
        .expect("refused");
    assert_eq!(
        refused,
        MoveError::OwnHome {
            home: own.display().to_string(),
        }
    );
}

/// Every project-move error has a catalog message using exactly its args.
#[test]
fn every_move_error_has_its_message_with_exactly_its_args() {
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

/// The diagnostic samples are one of each move error, so no message is left unchecked.
#[test]
fn the_samples_are_one_of_every_move_error() {
    let mut codes: Vec<String> = super::diagnostic_samples()
        .iter()
        .map(|sample| sample.code().to_string())
        .collect();
    codes.sort_unstable();
    assert_eq!(
        codes,
        [
            "ctxloom-daemon-project-move-io",
            "ctxloom-daemon-project-move-live",
            "ctxloom-daemon-project-move-own-home",
            "ctxloom-daemon-project-move-rename",
            "ctxloom-daemon-project-move-repair",
            "ctxloom-daemon-project-move-running",
        ]
    );
}

/// A split project whose checkouts are already in its entry (the layout new sessions get) is
/// renamed all the same, and its checkouts, transcripts and engine state follow.
#[test]
fn a_split_project_with_its_checkouts_in_its_entry_moves_them_with_it() {
    let w = World::new(UID);
    let (legacy, inside) = (w.legacy_checkout(), w.checkout(UID));
    w.dir(inside.parent().unwrap());
    let (from, to) = (legacy.display().to_string(), inside.display().to_string());
    git(&w.project, &["worktree", "move", &from, &to]);
    w.fs.remove_dir_all(&w.home.join("worktrees")).unwrap();
    let home = w.session_home(UID);
    w.fs.remove_dir_all(&home).unwrap();
    let folder = engine_claude::transcripts_folder(&to);
    w.put(&home.join("projects").join(&folder).join("t.jsonl"), "{}\n");
    let state = format!(r#"{{"projects": {{"{to}": {{"allowedTools": ["Bash"]}}}}}}"#);
    w.put(&home.join(".claude.json"), &state);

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
    let at = w.checkout(HARP).display().to_string();
    let listed = git(&w.project, &["worktree", "list", "--porcelain"]);
    assert!(listed.contains(&at), "{listed}");
    let state = w.read(&w.session_home(HARP).join(".claude.json"));
    assert!(state.contains(&at) && !state.contains(&to), "{state}");
}

/// A live session refuses a move of legacy checkouts alone too, where there is no rename for
/// taskloom to refuse, so the checkouts stay where the engine works.
#[test]
fn a_live_session_refuses_even_a_move_of_legacy_checkouts_alone() {
    let w = World::new(HARP);
    w.run_open(HARP, SESSION);

    let refused = w.moved(HARP).unwrap_err();

    assert_eq!(
        refused,
        MoveError::Running {
            project: HARP.to_string(),
            session: SESSION.to_string(),
        }
    );
    assert!(w.exists(&w.legacy_checkout().join("README.md")));
    assert!(!w.exists(&w.checkout(HARP)));
}

/// The marker follows the directory and never leads it: a project with no entry under either id
/// moves nothing, keeps its marker and is not counted as moved whole.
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

/// A project counts as moved whole only when the entry sits under the harp, nothing is under the id
/// and no legacy checkouts remain, which is when the move is recorded on its stream.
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

/// A daemon start moves each project, says each refusal with its code and leaves it for the next
/// start, hands back the whole moves to be recorded (again on a resend, a duplicate), and says
/// nothing for a project with nothing to move.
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
