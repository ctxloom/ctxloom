//! Ported from Go's `internal/adapters/content` tests (`tree_test.go`,
//! `treewalk_characterization_test.go` and the golden
//! `testdata/golden/treewalk.txt`) and `internal/core/paths/bundlewalk.go`
//! (860336c4e), on Go's own fixture tree (a copy in `testdata/tree`).

use std::collections::BTreeMap;
use std::path::Path;

use file_system::{Fs, Rooted};
use os::Mode;

use coded_diagnostic::Diagnostic;

use super::*;

/// Go's golden: every file of each fixture bundle, with its size
/// (`  file <path> size=<n> sha=<hex>` under `bundle <name>`).
const TREEWALK: &str = include_str!("../testdata/treewalk.txt");

macro_rules! fixture {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!("../testdata/tree/", $path)).as_slice())),*]
    };
}

const FIXTURE: &[(&str, &[u8])] = fixture![
    "code-quality/fragments/solid.distilled.md",
    "code-quality/fragments/solid.md",
    "code-quality/fragments/tricky.md",
    "code-quality/hooks/pre_tool/audit.yaml",
    "code-quality/hooks/pre_tool/guard.yaml",
    "code-quality/hooks/session_start/greet.yaml",
    "code-quality/mcp/.postgres.meta.yaml",
    "code-quality/mcp/postgres.yaml",
    "code-quality/profiles/strict.yaml",
    "code-quality/prompts/review.md",
    "code-quality/skills/.code-reviewer.meta.yaml",
    "code-quality/skills/code-reviewer/SKILL.md",
    "code-quality/skills/code-reviewer/references/checklist.md",
    "code-quality/skills/code-reviewer/scripts/run.sh",
    "tooling/mcp/redis.yaml",
];

/// The app dir, absolute on every host (`C:\proj\.ctxloom` on Windows): the
/// adapter shows paths below it as the host spells them.
fn app() -> std::path::PathBuf {
    std::path::PathBuf::from(at("/proj/.ctxloom"))
}

/// `path`, absolute and spelled the unix way, as this host spells it.
fn at(path: &str) -> String {
    os::host().flavor().from_top(path)
}

/// Whether the host keeps a file's execute bit (unix); elsewhere every file
/// is one the host would run, so the part of a test that tells an
/// executable file from a plain one is skipped, and says so: `SKIP <test>:
/// <why>`.
fn keeps_exec_bits() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {} (its execute bits): the host keeps none, every file is one it would run",
        test.name().unwrap_or("a test")
    );
    false
}

/// Whether a look under a file fails otherwise than "not found" (unix's
/// ENOTDIR); Windows reports such a path as not found, so the part of a
/// test that tells the two apart is skipped, and says so.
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

fn rooted() -> Arc<Rooted> {
    Arc::new(Rooted::temp().expect("a temporary root"))
}

fn put(fs: &Rooted, path: &str, bytes: &[u8]) {
    let path = bundle_file("", path);
    fs.create_dir_all(path.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        &path,
        bytes,
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
}

/// Go's fixture tree with the envelopes Go's golden test gives it.
fn fixture_repo() -> (Arc<Rooted>, ContentFs) {
    let fs = rooted();
    for (path, bytes) in FIXTURE {
        put(&fs, path, bytes);
    }
    put(
        &fs,
        "code-quality/bundle.yaml",
        b"version: 1.0.0\ndescription: golden corpus code-quality\n",
    );
    put(
        &fs,
        "tooling/bundle.yaml",
        b"version: 1.0.0\ndescription: golden corpus tooling\n",
    );
    let repo = ContentFs::new(fs.clone(), &app());
    (fs, repo)
}

/// The golden's `file` lines for `bundle`: path to size.
fn golden_files(bundle: &str) -> BTreeMap<String, usize> {
    let mut sizes = BTreeMap::new();
    let mut in_bundle = false;
    for line in TREEWALK.lines() {
        if let Some(name) = line.strip_prefix("bundle ") {
            in_bundle = name == bundle;
        } else if in_bundle {
            if let Some(rest) = line.trim_start().strip_prefix("file ") {
                let mut parts = rest.split_whitespace();
                let path = parts.next().unwrap();
                let size = parts.next().unwrap().strip_prefix("size=").unwrap();
                sizes.insert(path.to_string(), size.parse().unwrap());
            }
        }
    }
    sizes
}

/// The bundles of a repository are exactly the directories that hold a bundle.yaml manifest.
#[test]
fn test_the_bundles_are_the_directories_holding_a_manifest() {
    let (_fs, repo) = fixture_repo();
    assert_eq!(repo.bundle_names().unwrap(), ["code-quality", "tooling"]);
}

/// Reading a bundle's tree returns every file of the golden fixture with the golden sizes,
/// dot-prefixed sidecars included, plus the manifest envelope.
#[test]
fn test_a_tree_holds_every_file_go_s_walk_saw() {
    let (_fs, repo) = fixture_repo();
    for bundle in ["code-quality", "tooling"] {
        let tree = repo.read_tree(bundle).unwrap();
        let mut seen: BTreeMap<String, usize> = tree
            .iter()
            .filter(|(path, _)| path.as_str() != MANIFEST)
            .map(|(path, bytes)| (path.clone(), bytes.len()))
            .collect();
        let golden = golden_files(bundle);
        assert!(!golden.is_empty(), "{bundle}: the golden lists files");
        assert_eq!(seen, golden, "{bundle}");
        seen.clear();
        assert!(
            tree.contains_key(MANIFEST),
            "{bundle}: the envelope is in the tree"
        );
    }
}

/// A dot-prefixed sidecar file belongs to its item's tree, since the walk lists directories
/// rather than globbing, and file bytes come back intact.
#[test]
fn test_a_dot_prefixed_sidecar_is_in_the_tree() {
    let (_fs, repo) = fixture_repo();
    let tree = repo.read_tree("code-quality").unwrap();
    assert!(tree.contains_key("skills/.code-reviewer.meta.yaml"));
    assert!(tree.contains_key("mcp/.postgres.meta.yaml"));
    assert_eq!(
        tree["skills/code-reviewer/scripts/run.sh"],
        b"#!/bin/sh\necho \"reviewing\"\n"
    );
}

/// A bundle may sit at a nested path, and the walk stops at a bundle, so a manifest-named
/// file inside one of its items does not make another bundle.
#[test]
fn test_a_bundle_can_be_nested_and_its_items_are_not_bundles() {
    let fs = rooted();
    for path in [
        "team/rules/bundle.yaml",
        "team/rules/fragments/one.md",
        // An item that holds a manifest-named file of its own is still an item.
        "team/rules/profiles/coordinator/bundle.yaml",
        "plain/bundle.yaml",
        "not-a-bundle/readme.txt",
    ] {
        put(&fs, path, b"x: 1\n");
    }
    let repo = ContentFs::new(fs.clone(), &app());
    assert_eq!(repo.bundle_names().unwrap(), ["plain", "team/rules"]);
    let tree = repo.read_tree("team/rules").unwrap();
    assert!(tree.contains_key("profiles/coordinator/bundle.yaml"));
}

/// A plain file is never listed as a bundle, whatever its name.
#[test]
fn test_a_file_is_never_a_bundle() {
    let fs = rooted();
    put(&fs, "file-called-bundle", b"not a directory\n");
    put(&fs, "real/bundle.yaml", b"version: 1.0.0\n");
    let repo = ContentFs::new(fs.clone(), &app());
    assert_eq!(repo.bundle_names().unwrap(), ["real"]);
}

/// A project with no bundles directory has no bundles, and merely reading creates nothing on
/// disk.
#[test]
fn test_without_a_bundles_directory_there_are_no_bundles_and_nothing_is_made() {
    let fs = rooted();
    let repo = ContentFs::new(fs.clone(), &app());
    assert!(!repo.has_root().unwrap());
    assert_eq!(repo.bundle_names().unwrap(), Vec::<String>::new());
    assert!(!fs.exists(&app()).unwrap(), "reading made nothing");
    put(&fs, "x/bundle.yaml", b"version: 1.0.0\n");
    assert!(ContentFs::new(fs, &app()).has_root().unwrap());
}

/// A bundle's manifest path is shown below the app dir in the host's own path spelling.
#[test]
fn test_the_manifest_path_is_shown_as_the_caller_names_it() {
    let (_fs, repo) = fixture_repo();
    assert_eq!(
        repo.manifest_path("code-quality"),
        at("/proj/.ctxloom/content/bundles/v2/code-quality/bundle.yaml")
    );
}

/// A bundle name that is empty, absolute, or has a `.` or `..` step is refused as a bad name,
/// each alone being enough.
#[test]
fn test_each_kind_of_bad_name_is_refused_on_its_own() {
    let (_fs, repo) = fixture_repo();
    for name in ["", "/etc", "a/../b", "a/./b", "..", "."] {
        let err = repo.read_tree(name).expect_err(name);
        assert_eq!(err.code(), "content-fs-bad-name", "{name:?}");
    }
    assert!(repo.read_tree("code-quality").is_ok());
}

/// A bundles root that cannot be inspected, such as a file standing where a directory should
/// be, is an error naming the cause rather than an absent root.
#[test]
fn test_a_bundles_directory_that_cannot_be_inspected_is_an_error() {
    if !tells_a_path_through_a_file() {
        return;
    }
    let fs = rooted();
    let blocker = app().join("content");
    fs.create_dir_all(blocker.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        &blocker,
        b"in the way",
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    let repo = ContentFs::new(fs, &app());
    let err = repo.has_root().expect_err("not a directory");
    assert_eq!(err.code(), "content-fs-list-root");
    assert!(err.args().iter().any(|(k, _)| *k == "ext_err_txt"));
}

/// Content errors carry the right number of args and their code in their text, and the
/// diagnostic sample list names every code, so a new variant must be added to it.
#[test]
fn test_the_errors_carry_their_args_and_their_samples_are_all_of_them() {
    for error in [
        ContentError::ListRoot {
            path: "/p".to_string(),
            detail: "d".to_string(),
        },
        ContentError::ListDir {
            path: "/p".to_string(),
            detail: "d".to_string(),
        },
        ContentError::ReadFile {
            path: "/p".to_string(),
            detail: "d".to_string(),
        },
    ] {
        assert_eq!(error.args().len(), 2);
        assert!(error.to_string().contains(error.code()));
    }
    let bad = ContentError::BadName {
        name: "../x".to_string(),
    };
    assert_eq!(bad.args().len(), 1);
    assert!(bad.to_string().contains("content-fs-bad-name"));
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "content-fs-list-root",
            "content-fs-list-dir",
            "content-fs-read-file",
            "content-fs-bad-name",
            "content-fs-bad-path",
            "content-fs-overlay-not-private",
            "content-fs-write-file",
            "content-fs-remove-path",
            "content-fs-make-dir",
            "content-fs-rename",
            "content-fs-sync-dir",
            "content-fs-bad-request",
            "content-fs-state-link",
            "content-fs-lock",
            "content-fs-not-planned"
        ]
    );
}

// ---------------------------------------------------------------- the write side (S2)

fn empty_repo() -> (Arc<Rooted>, ContentFs) {
    let fs = rooted();
    let repo = ContentFs::new(fs.clone(), &app());
    (fs, repo)
}

fn bundle_file(name: &str, rel: &str) -> std::path::PathBuf {
    app().join(BUNDLES_BELOW_APP_DIR).join(name).join(rel)
}

fn read(fs: &Rooted, name: &str, rel: &str) -> Option<Vec<u8>> {
    fs.read(&bundle_file(name, rel)).ok()
}

fn write(path: &str, bytes: &str) -> Change {
    Change::Write(Put::file(path, bytes))
}

/// Applying a change set writes each file whole, creating its directories, and the new bundle
/// then appears in the listing.
#[test]
fn test_apply_writes_files_and_makes_their_directories() {
    let (fs, repo) = empty_repo();
    repo.apply(
        "demo",
        &[
            write("bundle.yaml", "version: 1.0.0\n"),
            write("fragments/a.md", "A"),
            write("mcp/.m.meta.yaml", "notes: n\n"),
        ],
    )
    .unwrap();
    assert_eq!(
        read(&fs, "demo", "bundle.yaml").unwrap(),
        b"version: 1.0.0\n"
    );
    assert_eq!(read(&fs, "demo", "fragments/a.md").unwrap(), b"A");
    assert_eq!(
        read(&fs, "demo", "mcp/.m.meta.yaml").unwrap(),
        b"notes: n\n"
    );
    assert_eq!(repo.bundle_names().unwrap(), ["demo"]);
}

/// Rewriting a file replaces it whole, even with shorter content, and leaves no temporary
/// file beside it.
#[test]
fn test_apply_replaces_a_file_whole_and_leaves_no_temporary_file() {
    let (fs, repo) = empty_repo();
    repo.apply("demo", &[write("bundle.yaml", "a long first version\n")])
        .unwrap();
    repo.apply("demo", &[write("bundle.yaml", "short\n")])
        .unwrap();
    assert_eq!(read(&fs, "demo", "bundle.yaml").unwrap(), b"short\n");
    let names: Vec<String> = fs
        .read_dir(&bundle_file("demo", ""))
        .unwrap()
        .into_iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["bundle.yaml"]);
}

/// A file is executable only when its write asks for it, and rewriting it plain takes the bit
/// away.
#[test]
fn test_apply_makes_a_file_executable_only_when_asked() {
    if !keeps_exec_bits() {
        return;
    }
    let (fs, repo) = empty_repo();
    repo.apply(
        "demo",
        &[
            Change::Write(Put {
                path: "skills/s/scripts/run.sh".to_string(),
                bytes: b"#!/bin/sh\n".to_vec(),
                executable: true,
            }),
            write("skills/s/SKILL.md", "x"),
        ],
    )
    .unwrap();
    let meta = |rel: &str| fs.metadata(&bundle_file("demo", rel)).unwrap();
    assert!(meta("skills/s/scripts/run.sh").executable);
    assert!(!meta("skills/s/SKILL.md").executable);
    // Rewriting the script plain takes the bit away: the write is the whole of it.
    repo.apply("demo", &[write("skills/s/scripts/run.sh", "#!/bin/sh\n")])
        .unwrap();
    assert!(!meta("skills/s/scripts/run.sh").executable);
}

/// Removals delete files and whole directories and leave siblings alone, and removing
/// something already gone is not an error.
#[test]
fn test_apply_removes_files_and_directories_and_forgives_what_is_not_there() {
    let (fs, repo) = empty_repo();
    repo.apply(
        "demo",
        &[
            write("bundle.yaml", "b"),
            write("fragments/a.md", "A"),
            write("fragments/a.distilled.md", "D"),
            write("skills/s/SKILL.md", "S"),
            write("skills/s/deep/x", "X"),
        ],
    )
    .unwrap();
    repo.apply(
        "demo",
        &[
            Change::Remove {
                path: "fragments/a.md".to_string(),
            },
            Change::Remove {
                path: "fragments/missing.md".to_string(),
            },
            Change::RemoveDir {
                path: "skills/s".to_string(),
            },
            Change::RemoveDir {
                path: "skills/never".to_string(),
            },
        ],
    )
    .unwrap();
    assert!(read(&fs, "demo", "fragments/a.md").is_none());
    assert_eq!(read(&fs, "demo", "fragments/a.distilled.md").unwrap(), b"D");
    assert!(read(&fs, "demo", "skills/s/SKILL.md").is_none());
    assert!(fs.metadata(&bundle_file("demo", "skills/s")).is_err());
    assert_eq!(read(&fs, "demo", "bundle.yaml").unwrap(), b"b");
}

/// Changes apply in order, so a later write or remove of a path overrides an earlier one.
#[test]
fn test_apply_goes_in_order_so_the_last_change_to_a_path_wins() {
    let (fs, repo) = empty_repo();
    repo.apply(
        "demo",
        &[
            write("a", "1"),
            Change::Remove {
                path: "a".to_string(),
            },
            write("b", "1"),
            write("b", "2"),
            write("c", "x"),
            Change::Remove {
                path: "c".to_string(),
            },
            write("c", "y"),
        ],
    )
    .unwrap();
    assert!(read(&fs, "demo", "a").is_none());
    assert_eq!(read(&fs, "demo", "b").unwrap(), b"2");
    assert_eq!(read(&fs, "demo", "c").unwrap(), b"y");
}

/// A change path that is absolute, empty, dotted or climbing is refused as a bad path for
/// writes, removes and directory removes, and the batch writes nothing.
#[test]
fn test_apply_refuses_a_path_that_leaves_the_bundle_and_writes_nothing() {
    for bad in [
        "../x",
        "/abs",
        "a/../../b",
        "",
        ".",
        "a//b",
        "./a",
        "a/./b",
        "a\0b",
        "..",
    ] {
        let (fs, repo) = empty_repo();
        let err = repo
            .apply("demo", &[write("fine.md", "ok"), write(bad, "evil")])
            .expect_err(bad);
        assert_eq!(err.code(), "content-fs-bad-path", "{bad:?}");
        assert!(
            read(&fs, "demo", "fine.md").is_none(),
            "{bad:?} wrote the good one"
        );
        let err = repo
            .apply(
                "demo",
                &[Change::Remove {
                    path: bad.to_string(),
                }],
            )
            .expect_err(bad);
        assert_eq!(err.code(), "content-fs-bad-path");
        let err = repo
            .apply(
                "demo",
                &[Change::RemoveDir {
                    path: bad.to_string(),
                }],
            )
            .expect_err(bad);
        assert_eq!(err.code(), "content-fs-bad-path");
    }
}

/// A write or directory removal through a symlink inside a bundle is refused, so nothing
/// outside the bundle is touched.
#[test]
fn test_apply_will_not_write_through_a_link() {
    let (fs, repo) = empty_repo();
    fs.create_dir_all(Path::new("/outside"), Mode::from_bits(0o755))
        .unwrap();
    repo.apply("demo", &[write("bundle.yaml", "b")]).unwrap();
    fs.symlink_dir(Path::new("/outside"), &bundle_file("demo", "skills"))
        .unwrap();
    let err = repo
        .apply("demo", &[write("skills/x.md", "evil")])
        .unwrap_err();
    assert_eq!(err.code(), "content-fs-bad-path");
    assert!(fs.read(Path::new("/outside/x.md")).is_err());
    let err = repo
        .apply(
            "demo",
            &[Change::RemoveDir {
                path: "skills".to_string(),
            }],
        )
        .unwrap_err();
    assert_eq!(err.code(), "content-fs-bad-path");
    assert!(fs.metadata(Path::new("/outside")).is_ok());
}

/// Removing a path that is itself a symlink deletes the link only, not its target.
#[test]
fn test_apply_removes_a_link_itself_when_it_is_the_last_part() {
    let (fs, repo) = empty_repo();
    fs.create_dir_all(Path::new("/outside"), Mode::from_bits(0o755))
        .unwrap();
    repo.apply("demo", &[write("bundle.yaml", "b")]).unwrap();
    fs.symlink_dir(Path::new("/outside"), &bundle_file("demo", "skills"))
        .unwrap();
    repo.apply(
        "demo",
        &[Change::Remove {
            path: "skills".to_string(),
        }],
    )
    .unwrap();
    assert!(fs.metadata(Path::new("/outside")).is_ok());
}

/// Apply, claim and remove-bundle all refuse a bundle name that is absolute, empty, or
/// climbs, including backslash and drive-letter forms.
#[test]
fn test_a_bundle_name_that_climbs_is_refused_for_every_write() {
    let (_fs, repo) = empty_repo();
    for bad in ["../x", "/abs", "", "a/../b", "a\\..\\b", "C:x", "\\abs"] {
        assert_eq!(
            repo.apply(bad, &[]).unwrap_err().code(),
            "content-fs-bad-name",
            "{bad}"
        );
        assert_eq!(
            repo.claim(bad).unwrap_err().code(),
            "content-fs-bad-name",
            "{bad}"
        );
        assert_eq!(
            repo.remove_bundle(bad).unwrap_err().code(),
            "content-fs-bad-name",
            "{bad}"
        );
    }
}

/// Claiming a bundle directory succeeds for exactly one caller; later claims, and a file
/// standing in its place, report it as already taken.
#[test]
fn test_claim_makes_the_directory_once() {
    let (fs, repo) = empty_repo();
    assert!(repo.claim("demo").unwrap());
    assert!(fs.metadata(&bundle_file("demo", "")).unwrap().kind == Kind::Dir);
    assert!(!repo.claim("demo").unwrap());
    // Nested names make their parents; a bundle's name is its path.
    assert!(repo.claim("team/rules").unwrap());
    assert!(!repo.claim("team/rules").unwrap());
    // A file in the way is something there.
    fs.write_atomic(
        &bundle_file("file", ""),
        b"x",
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    assert!(!repo.claim("file").unwrap());
}

/// Removing a bundle deletes only its own tree, including nested names, and removing it again
/// is not an error.
#[test]
fn test_remove_bundle_takes_that_tree_and_no_other() {
    let (fs, repo) = empty_repo();
    repo.apply(
        "demo",
        &[write("bundle.yaml", "d"), write("fragments/a.md", "A")],
    )
    .unwrap();
    repo.apply("demo2", &[write("bundle.yaml", "d2")]).unwrap();
    repo.apply("team/rules", &[write("bundle.yaml", "r")])
        .unwrap();
    repo.remove_bundle("demo").unwrap();
    assert!(fs.metadata(&bundle_file("demo", "")).is_err());
    assert_eq!(read(&fs, "demo2", "bundle.yaml").unwrap(), b"d2");
    repo.remove_bundle("demo").unwrap();
    repo.remove_bundle("team/rules").unwrap();
    assert!(fs.metadata(&bundle_file("team/rules", "")).is_err());
    assert_eq!(repo.bundle_names().unwrap(), ["demo2"]);
}

/// Removing a bundle that is a symlink deletes the link, never the directory it points to.
#[test]
fn test_remove_bundle_will_not_follow_a_link_out() {
    let (fs, repo) = empty_repo();
    fs.create_dir_all(Path::new("/outside"), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        Path::new("/outside/keep"),
        b"k",
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    fs.create_dir_all(&bundle_file("", ""), Mode::from_bits(0o755))
        .unwrap();
    fs.symlink_dir(Path::new("/outside"), &bundle_file("evil", ""))
        .unwrap();
    repo.remove_bundle("evil").unwrap();
    assert_eq!(fs.read(Path::new("/outside/keep")).unwrap(), b"k");
}

/// A bundle's directory is under the app dir's bundles root by name, and its manifest is
/// bundle.yaml inside it.
#[test]
fn test_the_bundle_dir_is_where_the_bundle_is() {
    let (_fs, repo) = empty_repo();
    assert_eq!(
        repo.bundle_dir("team/rules"),
        at("/proj/.ctxloom/content/bundles/v2/team/rules")
    );
    assert_eq!(
        repo.manifest_path("demo"),
        Path::new(&repo.bundle_dir("demo"))
            .join("bundle.yaml")
            .display()
            .to_string()
    );
}

// ---------------------------------------------------------------- the user's files

fn user() -> (Arc<Rooted>, UserFilesFs) {
    let fs = Arc::new(Rooted::temp_with_cwd(Path::new(&at("/work"))).expect("a root"));
    fs.create_dir_all(Path::new(&at("/work")), Mode::from_bits(0o755))
        .unwrap();
    let user = UserFilesFs::new(fs.clone());
    (fs, user)
}

/// A user file is written where named, relative to the working directory or absolute, with
/// parents created, and exists, is_dir and read reflect it.
#[test]
fn test_a_file_is_written_where_the_user_said_and_read_back() {
    let (fs, user) = user();
    assert!(user.write_file("out/dir/x.yaml", b"X", false).unwrap());
    assert_eq!(user.read_file("out/dir/x.yaml").unwrap(), b"X");
    assert_eq!(fs.read(Path::new("/work/out/dir/x.yaml")).unwrap(), b"X");
    assert!(user.exists("out/dir/x.yaml").unwrap());
    assert!(!user.exists("out/dir/nope").unwrap());
    assert!(user.is_dir("out/dir").unwrap());
    assert!(!user.is_dir("out/dir/x.yaml").unwrap());
    assert!(!user.is_dir("out/nope").unwrap());
    // An absolute path is as given.
    assert!(user.write_file(&at("/abs/y"), b"Y", false).unwrap());
    assert_eq!(fs.read(Path::new(&at("/abs/y"))).unwrap(), b"Y");
}

/// An existing user file is left alone unless replacement is asked for, and the write reports
/// whether it wrote.
#[test]
fn test_a_file_is_not_replaced_unless_it_is_to_be() {
    let (_fs, user) = user();
    assert!(user.write_file("x", b"first", false).unwrap());
    assert!(!user.write_file("x", b"second", false).unwrap());
    assert_eq!(user.read_file("x").unwrap(), b"first");
    assert!(user.write_file("x", b"third", true).unwrap());
    assert_eq!(user.read_file("x").unwrap(), b"third");
}

/// Reading a user file that does not exist is a read-file error.
#[test]
fn test_a_file_that_is_not_there_cannot_be_read() {
    let (_fs, user) = user();
    let err = user.read_file("nope").unwrap_err();
    assert_eq!(err.code(), "content-fs-read-file");
}

/// A user tree reads back sorted with its dotfiles, executable bits are set on write where
/// the host keeps them, and symlinks in it are neither followed nor listed.
#[test]
fn test_a_tree_is_read_whole_sorted_with_its_dotfiles_and_exec_bits() {
    let (fs, user) = user();
    user.write_tree(
        "t",
        &[
            Put::file("z.md", "Z"),
            Put::file("a/.hidden.meta.yaml", "H"),
            Put {
                path: "a/run.sh".to_string(),
                bytes: b"#!/bin/sh".to_vec(),
                executable: true,
            },
            Put::file("a/b/c.txt", "C"),
        ],
    )
    .unwrap();
    let exec_bits = keeps_exec_bits();
    if exec_bits {
        assert!(
            fs.metadata(Path::new("/work/t/a/run.sh"))
                .unwrap()
                .executable
        );
        assert!(!fs.metadata(Path::new("/work/t/z.md")).unwrap().executable);
    }
    // A link in the tree is not followed and not listed.
    fs.symlink_dir(Path::new("/work/t/a"), Path::new("/work/t/link"))
        .unwrap();
    // No mode is read back (owner ruling 2026-11-12): the files alone.
    let read = user.read_tree("t").unwrap();
    let paths: Vec<&str> = read.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        ["a/.hidden.meta.yaml", "a/b/c.txt", "a/run.sh", "z.md"]
    );
    assert_eq!(read["a/b/c.txt"], b"C");
}

/// Reading a user tree that does not exist is a list-dir error.
#[test]
fn test_a_tree_that_is_not_there_cannot_be_read() {
    let (_fs, user) = user();
    assert_eq!(
        user.read_tree("nope").unwrap_err().code(),
        "content-fs-list-dir"
    );
}

/// A tree export is staged and renamed in whole, refused over an existing tree, and leaves
/// nothing staged beside it either way.
#[test]
fn test_write_tree_puts_the_tree_in_whole_and_never_over_what_is_there() {
    let (fs, user) = user();
    user.write_tree("out/t", &[Put::file("a", "1"), Put::file("b/c", "2")])
        .unwrap();
    assert_eq!(user.read_file("out/t/b/c").unwrap(), b"2");
    let refused = user.write_tree("out/t", &[Put::file("a", "new")]);
    assert!(refused.is_err(), "never over what is there");
    assert_eq!(user.read_file("out/t/a").unwrap(), b"1");
    let left: Vec<String> = fs
        .read_dir(Path::new("/work/out"))
        .unwrap()
        .into_iter()
        .map(|entry| entry.name.to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["t"], "nothing staged is left beside it");
}

/// A path that goes through a plain file is an error, not 'absent', and removing a bundle
/// path that is a file fails with remove-path while a never-existing one succeeds.
#[test]
fn test_a_path_through_a_file_is_an_error_and_not_an_absence() {
    let (_fs, user) = user();
    assert!(user.write_file("plain", b"x", false).unwrap());
    if tells_a_path_through_a_file() {
        assert!(user.is_dir("plain/child").is_err());
    }
    let (fs, repo) = empty_repo();
    let file = bundle_file("file", "");
    fs.create_dir_all(file.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        &file,
        b"x",
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    assert_eq!(
        repo.remove_bundle("file").unwrap_err().code(),
        "content-fs-remove-path"
    );
    repo.remove_bundle("never-there").unwrap();
}

// D-secrets: a tree's MCP secrets overlay is `secrets/<bundle>/<server>.yaml` beside the bundles.

/// The overlay of a server is its bundle's file under the app dir's `secrets/<bundle>/`, and none
/// where there is none; two bundles' servers of one name have overlays of their own.
#[test]
fn test_a_servers_secret_overlay_is_its_bundles_file_under_secrets() {
    let fs = rooted();
    let repo = ContentFs::new(fs.clone(), &app());
    assert_eq!(
        repo.secret_overlay("demo", "docs").unwrap(),
        None,
        "no overlay"
    );
    for (bundle, text) in [("demo", "one"), ("other", "two")] {
        let at = app().join(format!("secrets/{bundle}/docs.yaml"));
        fs.create_dir_all(at.parent().unwrap(), Mode::from_bits(0o700))
            .unwrap();
        fs.write_atomic(
            &at,
            text.as_bytes(),
            file_system::Perms::Exact(Mode::from_bits(0o600)),
        )
        .unwrap();
    }
    assert_eq!(
        repo.secret_overlay("demo", "docs").unwrap().as_deref(),
        Some("one")
    );
    assert_eq!(
        repo.secret_overlay("other", "docs").unwrap().as_deref(),
        Some("two")
    );
    assert_eq!(repo.secret_overlay("demo", "other").unwrap(), None);
}

/// A bundle or server name that climbs out of `secrets/` names no overlay.
#[test]
fn test_a_name_that_leaves_secrets_names_no_overlay() {
    let fs = rooted();
    let repo = ContentFs::new(fs.clone(), &app());
    fs.create_dir_all(&app(), Mode::from_bits(0o755)).unwrap();
    fs.write_atomic(
        &app().join("config.yaml"),
        b"not a secret\n",
        file_system::Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    for name in ["../config", "a/b", "..", ""] {
        assert_eq!(
            repo.secret_overlay("demo", name).unwrap(),
            None,
            "server {name:?}"
        );
    }
    for bundle in ["..", "../x", "/abs", "", "a/../b"] {
        assert_eq!(
            repo.secret_overlay(bundle, "docs").unwrap(),
            None,
            "bundle {bundle:?}"
        );
    }
}

/// A reader of the home's bundles that is given a refusing guard is refused on every read, and
/// never answers an empty list for a home that has not been migrated.
#[test]
fn test_a_guarded_content_repo_refuses_every_read_when_the_guard_does() {
    let fs = rooted();
    put(&fs, "real/bundle.yaml", b"version: 1.0.0\n");
    let refusing: ctxloom_ports::LayoutGuard = Arc::new(|| {
        Err(Box::new(ContentError::BadName {
            name: "the home is not migrated".to_string(),
        }) as Failure)
    });
    let repo = ContentFs::new(fs.clone(), &app()).guarded(refusing);
    assert!(repo.has_root().is_err(), "has_root");
    assert!(repo.bundle_names().is_err(), "bundle_names");
    assert!(repo.read_tree("real").is_err(), "read_tree");
    let allowing: ctxloom_ports::LayoutGuard = Arc::new(|| Ok(()));
    let repo = ContentFs::new(fs, &app()).guarded(allowing);
    assert_eq!(repo.bundle_names().unwrap(), ["real"]);
}

/// An overlay that others can read is refused, as ssh refuses a private key: its secrets are not
/// handed on from a file that was never private (unix; elsewhere the mode is none and is not asked).
#[test]
fn test_an_overlay_others_can_read_is_refused_not_read() {
    if os::host().flavor() != os::Flavor::Unix {
        return;
    }
    let fs = rooted();
    let repo = ContentFs::new(fs.clone(), &app());
    let at = app().join("secrets/demo/docs.yaml");
    fs.create_dir_all(at.parent().unwrap(), Mode::from_bits(0o700))
        .unwrap();
    for (bits, readable) in [
        (0o600, true),
        (0o640, false),
        (0o604, false),
        (0o644, false),
    ] {
        fs.write_atomic(
            &at,
            b"headers:\n  A: v\n",
            file_system::Perms::Exact(Mode::from_bits(bits)),
        )
        .unwrap();
        let read = repo.secret_overlay("demo", "docs");
        if readable {
            assert!(read.unwrap().is_some(), "{bits:o}");
        } else {
            let refused = read.expect_err(&format!("{bits:o} is refused"));
            assert_eq!(refused.code(), "content-fs-overlay-not-private", "{bits:o}");
        }
    }
}

/// A tree that keeps an overlay writes it private, each directory down to it private too, and one
/// that does not writes none and says so (its values stay in its file).
#[test]
fn test_an_overlay_is_written_private_only_where_the_tree_keeps_one() {
    let fs = rooted();
    let plain = ContentFs::new(fs.clone(), &app());
    assert!(!plain.write_secret_overlay("demo", "docs", "x").unwrap());
    let repo = ContentFs::new(fs.clone(), &app()).with_overlays();
    assert!(repo
        .write_secret_overlay("team/demo", "docs", "headers:\n  A: v\n")
        .unwrap());
    assert_eq!(
        repo.secret_overlay("team/demo", "docs").unwrap().as_deref(),
        Some("headers:\n  A: v\n")
    );
    if os::host().flavor() == os::Flavor::Unix {
        for rel in ["secrets", "secrets/team", "secrets/team/demo"] {
            let mode = fs.metadata(&app().join(rel)).unwrap().mode.unwrap().bits() & 0o777;
            assert_eq!(mode, 0o700, "{rel}");
        }
        let at = app().join("secrets/team/demo/docs.yaml");
        assert_eq!(
            fs.metadata(&at).unwrap().mode.unwrap().bits() & 0o777,
            0o600
        );
    }
    assert!(repo.write_secret_overlay("..", "docs", "x").is_err());
    assert!(repo.write_secret_overlay("demo", "a/b", "x").is_err());
}
