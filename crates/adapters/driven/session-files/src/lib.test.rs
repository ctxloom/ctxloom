//! A session's files. Go: `statHarpFile` (session_transcript.go),
//! `TranscriptActivity` (retention.go, retention_test.go), `PurgeSession`'s
//! survey and classes (session_purge.go), release/0.7.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use file_system::{Fs, Open, Rooted};
use os::Mode;
use session_ports::{SessionFiles, Timestamp};

use super::SessionDirs;

/// `path`, absolute and spelled the unix way (`/home/u`), as this host
/// spells it (`C:\home\u` on Windows): what the adapter is handed and shows
/// back. A fixture's own write may stay unix-spelled, since the rooted
/// filesystem re-roots both spellings at one place.
fn host_path(path: &str) -> String {
    os::host().flavor().from_top(path)
}

/// The home Go's sessions are under.
fn home() -> String {
    host_path("/home/u/.ctxloom")
}

/// The project whose sessions are `<home>/projects/<id>/sessions`.
const PROJECT_ID: &str = "p-1";

/// `bits` where the host keeps modes (unix); none on Windows, which keeps
/// none.
fn kept(bits: u32) -> Option<u32> {
    (os::host().flavor() == os::Flavor::Unix).then_some(bits)
}

/// Whether the host links to a file (unix's symlink); Windows' links are
/// directories' (a junction), which the product never makes to a login there
/// (it copies one: ruling 80), so the test that reads a login through a link
/// is skipped, and says so.
fn links_files() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: the host links directories only, and a login is a file",
        test.name().unwrap_or("a test")
    );
    false
}

/// Whether a look under a file fails otherwise than "not found" (unix's
/// ENOTDIR); Windows reports such a path as not found, so the test (or the
/// part of it) that tells the two apart is skipped, and says so: `SKIP
/// <test>: <why>`.
fn tells_a_path_through_a_file() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {} (a path through a file): the host reports it as not found",
        test.name().unwrap_or("a test")
    );
    false
}
const HARP: &str = "amber-swift-owl";

fn dirs() -> (Arc<Rooted>, SessionDirs) {
    let fs = Arc::new(Rooted::temp().unwrap());
    (fs.clone(), SessionDirs::new(fs, home(), PROJECT_ID))
}

/// Write `body` at `rel` under `harp`'s directory.
fn write(fs: &Rooted, dirs: &SessionDirs, rel: &str, body: &str) -> PathBuf {
    let path = dirs.dir(HARP).join(rel);
    fs.create_dir_all(path.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        &path,
        body.as_bytes(),
        file_system::Perms::Exact(Mode::from_bits(0o600)),
    )
    .unwrap();
    path
}

/// Set a file's mtime, on the real file the seam re-roots it to.
fn touch(fs: &Rooted, path: &Path, seconds: u64) {
    let file = fs.open(path, Open::Append(Mode::FILE)).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

fn at(seconds: i64) -> Option<Timestamp> {
    Some(Timestamp { seconds, nanos: 0 })
}

// ------------------------------------------------------------------- places

/// A session's directory is in the ctxloom home and its lock sits beside the sessions, in no session's directory.
#[test]
fn the_directory_is_in_the_home_and_the_lock_beside_it() {
    let (_, dirs) = dirs();
    assert_eq!(
        dirs.dir(HARP),
        Path::new(&host_path(
            "/home/u/.ctxloom/projects/p-1/sessions/amber-swift-owl"
        ))
    );
    assert_eq!(
        dirs.lock_path(HARP),
        Path::new(&host_path(
            "/home/u/.ctxloom/projects/p-1/locks/amber-swift-owl.lock"
        ))
    );
}

// ----------------------------------------------------------- last activity

/// A session's last activity is the newest file of its native history; the record's own writes and a leftover transcript file do not count.
#[test]
fn the_last_activity_is_the_newest_file_of_the_native_history() {
    let (fs, mut dirs) = dirs();
    let old = write(&fs, &dirs, "native/old.jsonl", "a\n");
    let newer = write(&fs, &dirs, "native/history.jsonl", "b\n");
    let stale = write(&fs, &dirs, "transcripts/transcript.jsonl", "c\n");
    touch(&fs, &stale, 8_000);
    let record = write(&fs, &dirs, "keep", "");
    touch(&fs, &old, 1_000);
    touch(&fs, &newer, 2_000);
    touch(&fs, &record, 9_000);
    assert_eq!(dirs.last_active(HARP).unwrap(), at(2_000));
}

/// A session with no directory, or no native history, has no last activity.
#[test]
fn a_session_with_no_conversation_has_no_activity() {
    let (fs, mut dirs) = dirs();
    assert_eq!(dirs.last_active(HARP).unwrap(), None, "no directory at all");
    write(&fs, &dirs, "keep", "");
    assert_eq!(dirs.last_active(HARP).unwrap(), None, "no native history");
}

// ------------------------------------------------------------------ survey

/// The purge survey lists only the persisted files, sorted, with absolute paths, and never walks ephemeral members such as the checkout, home and locks.
#[test]
fn the_survey_names_the_persisted_files_and_never_walks_the_ephemeral_members() {
    let (fs, dirs_) = dirs();
    let mut dirs = dirs_;
    write(&fs, &dirs, "transcripts/transcript.jsonl", "abc");
    write(&fs, &dirs, "transcripts/segments/one.jsonl", "de");
    write(&fs, &dirs, "native/projects/p/s.jsonl", "f");
    write(&fs, &dirs, "design-notes.md", "authored");
    write(&fs, &dirs, "work/checkout/wip.txt", "uncommitted");
    write(&fs, &dirs, "home/claude/settings.json", "{}");
    write(&fs, &dirs, "locks/x.lock", "");
    write(&fs, &dirs, "scratch/tmp", "");
    write(&fs, &dirs, "session.yaml", "Go's identity member");
    let got = dirs.survey(HARP).unwrap();
    let rels: Vec<(&str, u64)> = got.iter().map(|f| (f.rel.as_str(), f.bytes)).collect();
    assert_eq!(
        rels,
        [
            ("design-notes.md", 8),
            ("native/projects/p/s.jsonl", 1),
            ("transcripts/segments/one.jsonl", 2),
            ("transcripts/transcript.jsonl", 3),
        ]
    );
    assert_eq!(
        Path::new(&got[0].path),
        dirs.dir(HARP).join("design-notes.md"),
        "absolute, as the caller names it"
    );
}

/// The survey of a session with no directory is empty rather than an error.
#[test]
fn the_survey_of_a_session_with_no_directory_is_empty() {
    let (_, mut dirs) = dirs();
    assert_eq!(dirs.survey(HARP).unwrap(), Vec::new());
}

// ------------------------------------------------------- the records port
// Step 1b-ii: the driver writes the session's directory from the events,
// through this port.

/// A record write creates the directories above the file, and the session directory is reported as the caller names it.
#[test]
fn a_records_write_makes_the_directories_above_it() {
    use run_ports::SessionRecords;
    let (fs, mut dirs) = dirs();
    SessionRecords::write(&mut dirs, HARP, "home/ctxloom-context.md", b"CTX").unwrap();
    assert_eq!(
        fs.read(&dirs.dir(HARP).join("home/ctxloom-context.md"))
            .unwrap(),
        b"CTX"
    );
    assert_eq!(
        SessionRecords::dir(&dirs, HARP),
        host_path("/home/u/.ctxloom/projects/p-1/sessions/amber-swift-owl")
    );
}

/// A session file is owner-only (0600); one written executable is 0700, and rewritten plainly it is 0600 again.
#[test]
fn a_records_executable_write_is_its_owners_to_run_alone() {
    use run_ports::SessionRecords;
    let (fs, mut dirs) = dirs();
    let rel = "home/skills/reviewer/scripts/run.sh";
    let path = dirs.dir(HARP).join(rel);
    let mode = |fs: &Rooted| fs.metadata(&path).unwrap().mode.map(|m| m.bits() & 0o777);
    SessionRecords::write_executable(&mut dirs, HARP, rel, b"#!/bin/sh\n").unwrap();
    assert_eq!(fs.read(&path).unwrap(), b"#!/bin/sh\n");
    assert_eq!(mode(&fs), kept(0o700));
    SessionRecords::write(&mut dirs, HARP, rel, b"plain").unwrap();
    assert_eq!(mode(&fs), kept(0o600));
}

/// Writing a record again replaces its previous contents.
#[test]
fn a_records_write_replaces_what_was_there() {
    use run_ports::SessionRecords;
    let (_, mut dirs) = dirs();
    SessionRecords::write(&mut dirs, HARP, "metadata.json", b"first").unwrap();
    SessionRecords::write(&mut dirs, HARP, "metadata.json", b"2nd").unwrap();
    assert_eq!(
        SessionRecords::read(&mut dirs, HARP, "metadata.json").unwrap(),
        Some(b"2nd".to_vec())
    );
}

/// Appending creates the file if needed, then adds to its end.
#[test]
fn a_records_append_creates_the_file_then_adds_to_its_end() {
    use run_ports::SessionRecords;
    let (_, mut dirs) = dirs();
    SessionRecords::append(&mut dirs, HARP, "records/runs.jsonl", b"a\n").unwrap();
    SessionRecords::append(&mut dirs, HARP, "records/runs.jsonl", b"b\n").unwrap();
    assert_eq!(
        SessionRecords::read(&mut dirs, HARP, "records/runs.jsonl").unwrap(),
        Some(b"a\nb\n".to_vec())
    );
}

/// Reading a record that does not exist answers none, not an error.
#[test]
fn a_records_read_of_a_file_that_is_not_there_is_none() {
    use run_ports::SessionRecords;
    let (_, mut dirs) = dirs();
    assert_eq!(
        SessionRecords::read(&mut dirs, HARP, "metadata.json").unwrap(),
        None
    );
}

/// A record path that escapes the session directory, is absolute, has an empty segment or is empty is refused for write, append and read, and writes nothing.
#[test]
fn a_records_path_that_leaves_the_directory_writes_nothing() {
    use run_ports::{RecordsError, SessionRecords};
    let (fs, mut dirs) = dirs();
    for rel in ["../escape", "/abs", "a//b", ""] {
        let bad = SessionRecords::write(&mut dirs, HARP, rel, b"x");
        assert!(matches!(bad, Err(RecordsError::BadPath { .. })), "{rel}");
        let bad = SessionRecords::append(&mut dirs, HARP, rel, b"x");
        assert!(matches!(bad, Err(RecordsError::BadPath { .. })), "{rel}");
        let bad = SessionRecords::read(&mut dirs, HARP, rel);
        assert!(matches!(bad, Err(RecordsError::BadPath { .. })), "{rel}");
    }
    assert!(!fs.exists(&dirs.dir("..").join("escape")).unwrap_or(false));
}

/// A session name that is not a single path segment is refused like a bad record path.
#[test]
fn a_harp_that_is_not_one_name_is_refused_too() {
    use run_ports::{RecordsError, SessionRecords};
    let (_, mut dirs) = dirs();
    let bad = SessionRecords::write(&mut dirs, "../other", "a", b"x");
    assert!(matches!(bad, Err(RecordsError::BadPath { .. })));
}

/// A failed record write reports the session and the file it was for, with the system's own error.
#[test]
fn a_records_failure_names_the_file_and_the_systems_own_text() {
    use run_ports::{RecordsError, SessionRecords};
    let (fs, mut dirs) = dirs();
    // A file where a directory must go.
    write(&fs, &dirs, "home", "in the way");
    let bad = SessionRecords::write(&mut dirs, HARP, "home/x", b"x").unwrap_err();
    match bad {
        RecordsError::Io { harp, rel, .. } => {
            assert_eq!((harp.as_str(), rel.as_str()), (HARP, "home/x"));
        }
        other => panic!("{other:?}"),
    }
}

/// Only an absent file reads as none; any other failure to read is an error naming the file.
#[test]
fn a_records_read_that_fails_otherwise_than_by_absence_is_the_error() {
    if !tells_a_path_through_a_file() {
        return;
    }
    use run_ports::{RecordsError, SessionRecords};
    let (fs, mut dirs) = dirs();
    // A file where a directory must be: reading under it is not "not found".
    write(&fs, &dirs, "home", "in the way");
    let bad = SessionRecords::read(&mut dirs, HARP, "home/x").unwrap_err();
    match bad {
        RecordsError::Io { harp, rel, .. } => {
            assert_eq!((harp.as_str(), rel.as_str()), (HARP, "home/x"));
        }
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------------ the login link

use run_ports::{LinkState, LoginLinks};

/// The user's login file, absolute on every host: a link names it as given.
fn login_file() -> String {
    host_path("/home/u/.claude/.credentials.json")
}
const SECRET: &str = "not-a-real-credential";

/// The user's login file, with a body that must survive everything.
fn login(fs: &Rooted) {
    fs.create_dir_all(Path::new("/home/u/.claude"), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        Path::new(&login_file()),
        SECRET.as_bytes(),
        file_system::Perms::Exact(Mode::from_bits(0o600)),
    )
    .unwrap();
}

/// A login file counts as present by its metadata; a missing path or a directory does not.
#[test]
fn a_login_file_is_present_by_its_metadata_and_a_directory_or_gap_is_not() {
    let (fs, dirs) = dirs();
    assert!(!dirs.present(&login_file()));
    login(&fs);
    assert!(dirs.present(&login_file()));
    assert!(!dirs.present("/home/u/.claude"));
}

/// Linking makes the home's credentials file a link to the user's login and reports it as such, reading through to the login.
#[test]
fn linking_makes_the_homes_file_a_link_to_the_login_and_says_so() {
    if !links_files() {
        return;
    }
    let (fs, mut dirs) = dirs();
    login(&fs);
    assert_eq!(
        dirs.state(HARP, "home/.credentials.json"),
        LinkState::Absent
    );
    dirs.link(HARP, "home/.credentials.json", &login_file())
        .unwrap();
    assert_eq!(
        dirs.state(HARP, "home/.credentials.json"),
        LinkState::LinkTo(login_file())
    );
    // Read through the link it is the login; ctxloom read nothing to say so.
    let linked = dirs.dir(HARP).join("home/.credentials.json");
    assert_eq!(fs.read_to_string(&linked).unwrap(), SECRET);
}

/// A plain file at the link path reads as Other, and a link to nowhere is still a link.
#[test]
fn a_plain_file_is_other_and_a_dangling_link_is_still_a_link() {
    let (fs, mut dirs) = dirs();
    write(&fs, &dirs, "home/.credentials.json", "mine");
    assert_eq!(dirs.state(HARP, "home/.credentials.json"), LinkState::Other);
    dirs.link(HARP, "home/other.json", &host_path("/nowhere"))
        .unwrap();
    assert_eq!(
        dirs.state(HARP, "home/other.json"),
        LinkState::LinkTo(host_path("/nowhere"))
    );
}

/// Linking never replaces an existing file at the link path.
#[test]
fn linking_replaces_nothing() {
    let (fs, mut dirs) = dirs();
    login(&fs);
    write(&fs, &dirs, "home/.credentials.json", "mine");
    assert!(dirs
        .link(HARP, "home/.credentials.json", &login_file())
        .is_err());
    let path = dirs.dir(HARP).join("home/.credentials.json");
    assert_eq!(fs.read_to_string(&path).unwrap(), "mine");
}

/// Where a link cannot be made, the login is copied whole, owner-readable only, replacing nothing and refusing bad paths or a missing source.
#[test]
fn copying_makes_the_homes_file_a_private_copy_of_the_login_and_replaces_nothing() {
    let (fs, mut dirs) = dirs();
    login(&fs);
    dirs.copy(HARP, "home/xdg/data/opencode/auth.json", &login_file())
        .unwrap();
    let copied = dirs.dir(HARP).join("home/xdg/data/opencode/auth.json");
    assert_eq!(fs.read_to_string(&copied).unwrap(), SECRET);
    assert_eq!(
        dirs.state(HARP, "home/xdg/data/opencode/auth.json"),
        LinkState::Other,
        "a copy is no link"
    );
    assert_eq!(
        fs.metadata(&copied).unwrap().mode.map(|m| m.bits() & 0o777),
        kept(0o600)
    );
    assert!(dirs
        .copy(HARP, "home/xdg/data/opencode/auth.json", &login_file())
        .is_err());
    assert!(dirs.copy(HARP, "../escape", &login_file()).is_err());
    assert!(dirs
        .copy(HARP, "home/missing.json", "/home/u/none")
        .is_err());
}

/// A link whose path leaves the session directory is refused and reads as Other.
#[test]
fn a_path_out_of_the_session_directory_is_refused() {
    let (fs, mut dirs) = dirs();
    login(&fs);
    assert!(dirs.link(HARP, "../escape", &login_file()).is_err());
    assert_eq!(dirs.state(HARP, "../escape"), LinkState::Other);
}

/// A session whose home links to the user's login is surveyed and measured without following the link, so removing it never touches the login.
#[test]
fn removing_a_session_whose_home_holds_the_link_leaves_the_login_intact() {
    let (fs, mut dirs) = dirs();
    login(&fs);
    write(&fs, &dirs, "transcripts/transcript.jsonl", "hello");
    dirs.link(HARP, "home/.credentials.json", &login_file())
        .unwrap();
    let surveyed = dirs.survey(HARP).unwrap();
    assert!(
        surveyed.iter().all(|item| !item.rel.starts_with("home")),
        "{surveyed:?}"
    );
    // Measured, the link is not followed out: only the session's own bytes.
    assert_eq!(dirs.size(HARP).unwrap(), 5);
    assert_eq!(fs.read_to_string(Path::new(&login_file())).unwrap(), SECRET);
}

/// A directory at the link path is Other, a look that fails is not taken as Absent, and a true gap is Absent.
#[test]
fn a_directory_at_the_link_path_is_other_and_a_failed_look_is_not_absent() {
    let (fs, dirs) = dirs();
    fs.create_dir_all(
        &dirs.dir(HARP).join("home/.credentials.json"),
        Mode::from_bits(0o755),
    )
    .unwrap();
    assert_eq!(dirs.state(HARP, "home/.credentials.json"), LinkState::Other);
    // `home` is a file, so nothing under it can be looked at: that is a
    // failure to find out (not a directory), never "absent".
    write(&fs, &dirs, "blocked", "x");
    if tells_a_path_through_a_file() {
        assert_eq!(
            dirs.state(HARP, "blocked/.credentials.json"),
            LinkState::Other
        );
    }
    // And a gap really is absent.
    assert_eq!(dirs.state(HARP, "home/never"), LinkState::Absent);
}

/// A session name is taken once its directory exists, whatever the store says.
#[test]
fn a_records_harp_exists_once_its_directory_does() {
    use run_ports::SessionRecords;
    let (fs, mut dirs) = dirs();
    assert!(!SessionRecords::exists(&mut dirs, HARP));
    fs.create_dir_all(&dirs.dir(HARP), Mode::from_bits(0o755))
        .unwrap();
    assert!(SessionRecords::exists(&mut dirs, HARP));
    assert!(!SessionRecords::exists(&mut dirs, "brisk-copper-moth"));
}

/// A session's directory is present once the filesystem has it, and gone when
/// the filesystem says it is not there.
#[test]
fn a_session_is_present_while_its_directory_is_there() {
    let (fs, mut dirs) = dirs();
    assert!(!SessionFiles::present(&mut dirs, HARP));
    fs.create_dir_all(&dirs.dir(HARP), Mode::from_bits(0o755))
        .unwrap();
    assert!(SessionFiles::present(&mut dirs, HARP));
}

/// A session's size is every file of its directory including the home, measuring removes nothing, and a session with no directory measures 0.
#[test]
fn a_sessions_size_is_every_file_of_its_directory_and_removes_nothing() {
    let (fs, mut dirs) = dirs();
    write(&fs, &dirs, "home/settings.json", "{}");
    write(&fs, &dirs, "native/history.jsonl", "abc");
    assert_eq!(dirs.size(HARP).unwrap(), 5);
    assert!(
        fs.exists(&dirs.dir(HARP).join("home/settings.json"))
            .unwrap(),
        "nothing removed"
    );
    assert_eq!(dirs.size("brisk-copper-moth").unwrap(), 0);
}
