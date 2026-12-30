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
    /// taskloom's own directory: the registry and the lists.
    taskloom: PathBuf,
    project: PathBuf,
    uid: &'static str,
}

impl World {
    fn new(uid: &'static str) -> World {
        let root = file_system::Rooted::temp().unwrap();
        let fs = fs();
        let top = fs.canonicalize(root.root()).unwrap();
        let (home, project) = (top.join("home/.ctxloom"), top.join("project"));
        let taskloom = top.join("home/.taskloom");
        let world = World {
            _root: root,
            fs,
            home,
            taskloom,
            project,
            uid,
        };
        world.put(&world.list(uid), "list\n");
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

    /// The project's list in taskloom's directory.
    fn list(&self, id: &str) -> PathBuf {
        self.taskloom.join("projects").join(id).join("state.db")
    }

    /// What taskloom's registry says the directory of `id` is now.
    fn named(&self, id: &str) -> String {
        use ports::ProjectIdentity as _;
        let environment = project_registry::Environment {
            home: None,
            data_dir: Some(self.taskloom.clone()),
            root: None,
            project_id: None,
        };
        ctxloom_compose::registry(Arc::clone(&self.fs), environment, harp_names::HarpNames)
            .for_read(Some(id))
            .unwrap()
            .map_or_else(|| id.to_string(), |project| project.id)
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
        Mover::new(Arc::clone(&self.fs), &self.home, &self.taskloom, env()).unwrap()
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
    let account = Path::new(snapshot.home().expect("a home"));
    let (own, theirs) = (account.join(".ctxloom"), account.join(".taskloom"));
    let elsewhere = account.join("elsewhere");
    let refused = Mover::new(fs(), &own, &elsewhere, env())
        .err()
        .expect("refused");
    assert_eq!(
        refused,
        MoveError::OwnHome {
            home: own.display().to_string(),
        }
    );
    let refused = Mover::new(fs(), &elsewhere, &theirs, env())
        .err()
        .expect("refused");
    assert_eq!(
        refused,
        MoveError::OwnHome {
            home: theirs.display().to_string(),
        }
    );
}

// Every error says its code, and the catalog has its message with exactly
// its args.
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

// The samples are one of each error the move raises: a sample left out is a
// message nothing checks.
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
        ]
    );
}

// A split project whose checkouts are already in its entry (the layout new
// sessions get) has no legacy checkouts: its entry is renamed all the same,
// and the checkouts, transcripts and engine state inside it follow it.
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

// A live session refuses a move of legacy checkouts alone too, where there
// is no rename for taskloom to refuse: the checkouts stay where its
// engine works.
#[test]
fn a_live_session_refuses_even_a_move_of_legacy_checkouts_alone() {
    let w = World::new(HARP);
    let mut locks = liveness::LockFiles::new(Arc::clone(&w.fs), &w.home, HARP);
    let _held = locks.hold(SESSION).unwrap();

    let refused = w.moved(HARP).unwrap_err();

    assert_eq!(
        refused,
        MoveError::Live {
            project: HARP.to_string(),
            lock: w.lock(HARP).display().to_string(),
        }
    );
    assert!(w.exists(&w.legacy_checkout().join("README.md")));
    assert!(!w.exists(&w.checkout(HARP)));
}

// A project no session has locked yet has no locks directory: nothing is
// live, and it moves. One whose locks cannot be listed is no proof that none
// is live: the move is refused, naming the place, and nothing moves.
#[test]
fn a_project_without_locks_moves_and_one_whose_locks_cannot_be_read_does_not() {
    let w = World::new(UID);
    let locks = w.lock(UID).parent().unwrap().to_path_buf();
    w.fs.remove_dir_all(&locks).unwrap();
    assert!(w.moved(HARP).unwrap().renamed);

    let w = World::new(UID);
    let locks = w.lock(UID).parent().unwrap().to_path_buf();
    w.fs.remove_dir_all(&locks).unwrap();
    w.put(&locks, "not a directory\n");
    let refused = w.moved(HARP).unwrap_err();
    assert!(
        matches!(&refused, MoveError::Io { path, .. } if *path == locks.display().to_string()),
        "{refused:?}"
    );
    assert!(w.exists(&w.legacy_checkout()));
    assert!(!w.exists(&w.home.join("projects").join(HARP)));
}

// The marker follows the directory, never leads it: a project with no entry
// under either id has moved nothing, so its marker still names its id (the
// id its client's paths are made by), and it is not moved whole.
#[test]
fn a_project_with_no_entry_keeps_its_marker_and_is_not_moved_whole() {
    let w = World::new(UID);
    w.fs.remove_dir_all(&w.home.join("projects").join(UID))
        .unwrap();
    w.fs.remove_dir_all(w.list(UID).parent().unwrap()).unwrap();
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

// ---- taskloom's list and registry are taskloom's: two directories move ----

// The project's list goes to the harp with taskloom's registry (the id kept
// as an alias), ctxloom's directory by ctxloom's own rename; neither leaves
// anything under the old id.
#[test]
fn a_rename_moves_ctxlooms_directory_itself_and_taskloom_moves_its_list() {
    let w = World::new(UID);
    w.moved(HARP).unwrap();
    assert!(
        w.exists(&w.list(HARP)),
        "the list followed taskloom's rename"
    );
    assert!(!w.exists(&w.list(UID)));
    assert_eq!(w.named(UID), HARP, "the alias is in taskloom's registry");
    assert!(w.exists(&w.home.join("projects").join(HARP).join("sessions")));
    assert!(
        !w.exists(&w.home.join("projects").join(HARP).join("state.db")),
        "ctxloom's directory holds no list, nor was one made there"
    );
    assert!(w.mover().moved_whole(&w.split(HARP)));
}

// `rename-unknown`: taskloom has neither a list nor a registry entry of the
// project. ctxloom's own directory moves all the same, and the project is
// moved whole.
#[test]
fn a_project_taskloom_knows_nothing_of_still_has_its_own_directory_moved() {
    let w = World::new(UID);
    w.fs.remove_dir_all(w.list(UID).parent().unwrap()).unwrap();
    let moved = w.moved(HARP).unwrap();
    assert!(moved.renamed && moved.marker, "{moved:?}");
    assert!(w.exists(&w.home.join("projects").join(HARP)));
    assert!(w.mover().moved_whole(&w.split(HARP)));
    assert!(
        !w.exists(&w.taskloom.join("projects").join(HARP)),
        "nothing made for it"
    );
}

// A list in use (its store lock held) refuses the move before anything of
// ctxloom's moved, and says which project.
#[test]
fn a_list_in_use_refuses_the_move_before_ctxlooms_directory_moves() {
    let w = World::new(UID);
    let lock = w.list(UID).with_file_name("state.db.lock");
    w.put(&lock, "");
    let file = w.fs.open(&lock, Open::Read).unwrap();
    assert!(w.fs.os().try_lock(&file, os::LockKind::Shared).unwrap());
    let refused = w.moved(HARP).unwrap_err();
    assert!(
        matches!(&refused, MoveError::Live { project, .. } if project == UID),
        "{refused:?}"
    );
    assert!(
        w.exists(&w.home.join("projects").join(UID)),
        "ctxloom's stayed"
    );
    assert!(w.exists(&w.legacy_checkout()), "so did its checkouts");
    assert!(!w.exists(&w.home.join("projects").join(HARP)));
    assert!(w.exists(&w.list(UID)));
    assert_eq!(w.read(&w.marker()).trim(), UID);
}

// Cut short after ctxloom's directory was renamed and before taskloom moved
// its list: the next run finishes taskloom's part, the engine state of the
// sessions follows, and only then is the project moved whole and its marker
// rewritten.
#[test]
fn a_move_cut_short_after_ctxlooms_rename_is_finished_by_the_next_run() {
    let w = World::new(UID);
    let entries = w.home.join("projects");
    w.moved(HARP).unwrap();
    // Put the world back to the cut: taskloom's part undone by hand.
    w.fs.rename_noreplace(
        w.list(HARP).parent().unwrap(),
        &w.taskloom.join("projects").join(UID),
    )
    .unwrap();
    w.fs.remove_file(&w.taskloom.join("projects/index.yaml"))
        .ok();
    w.put(&w.marker(), &format!("{UID}\n"));
    assert!(w.exists(&entries.join(HARP)) && !w.exists(&entries.join(UID)));
    assert!(
        !w.mover().moved_whole(&w.split(HARP)),
        "taskloom's part is open"
    );

    let moved = w.moved(HARP).unwrap();

    assert!(moved.renamed, "{moved:?}");
    assert!(w.exists(&w.list(HARP)) && !w.exists(&w.list(UID)));
    assert_eq!(w.named(UID), HARP);
    assert!(w.mover().moved_whole(&w.split(HARP)));
    assert_eq!(w.read(&w.marker()).trim(), HARP);
    assert_eq!(
        w.moved(HARP).unwrap(),
        Moved::default(),
        "and then nothing is left"
    );
}

// Cut short after taskloom moved its list and ctxloom's directory had not:
// the next run moves ctxloom's, and nothing is lost on either side.
#[test]
fn a_move_cut_short_before_ctxlooms_rename_is_finished_by_the_next_run() {
    let w = World::new(UID);
    w.mover().rename(UID, HARP, true).unwrap();
    assert!(w.exists(&w.list(HARP)));
    assert!(w.exists(&w.home.join("projects").join(UID)));
    assert!(!w.mover().moved_whole(&w.split(HARP)));

    let moved = w.moved(HARP).unwrap();

    assert!(
        moved.renamed && moved.checkouts == 1 && moved.homes == 1,
        "{moved:?}"
    );
    assert!(w.exists(&w.home.join("projects").join(HARP)));
    assert!(w.exists(&w.list(HARP)));
    assert!(w.mover().moved_whole(&w.split(HARP)));
    assert_eq!(w.read(&w.marker()).trim(), HARP);
}

// Cut short after both directories moved and before the marker: the marker
// is the next run's alone.
#[test]
fn a_move_cut_short_before_the_marker_is_finished_by_the_next_run() {
    let w = World::new(UID);
    w.moved(HARP).unwrap();
    w.put(&w.marker(), &format!("{UID}\n"));
    let moved = w.moved(HARP).unwrap();
    assert_eq!(
        moved,
        Moved {
            marker: true,
            ..Moved::default()
        }
    );
    assert_eq!(w.read(&w.marker()).trim(), HARP);
}
