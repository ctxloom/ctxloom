//! `ctxloom library migrate`: the home's library files move into its library
//! directory (D-layout), the originals kept whole beside it, an MCP server's
//! secrets split out of the copy.

use std::path::{Path, PathBuf};

use ctxloom_ports::Failure;

use super::{migrate_home, Migration, BACKUP_DIR, MANIFEST};
use crate::fixtures;

const SERVER: &str = "content/bundles/v2/demo/mcp/docs.yaml";
const INLINE: &str =
    "url: https://docs.example/mcp\nheaders:\n  Authorization: Bearer SECRET-HEADER-VALUE\n";

/// A home as every release before the layout moved left it.
fn old_home(root: &Path) -> PathBuf {
    let home = root.join("home").join(".ctxloom");
    fixtures::mkdirs(home.join("content/bundles/v2/demo/fragments"));
    fixtures::mkdirs(home.join("content/bundles/v2/demo/mcp"));
    fixtures::mkdirs(home.join("state"));
    fixtures::put_mode(home.join("config.yaml"), "schema_version: 9\n", 0o644);
    fixtures::put_mode(home.join("remotes.yaml"), "remotes: {}\n", 0o644);
    fixtures::put_mode(home.join("state/checkout"), "brisk-copper-moth\n", 0o644);
    fixtures::put_mode(
        home.join("content/bundles/v2/demo/fragments/a.md"),
        "one\n",
        0o644,
    );
    fixtures::put_mode(home.join(SERVER), INLINE, 0o644);
    // What is the daemon's, beside the library: never moved.
    fixtures::put_mode(home.join("ctxloom.db"), "the store", 0o600);
    fixtures::mkdirs(home.join("keys"));
    home
}

fn no_repository(_: &str) -> Result<bool, Failure> {
    Ok(false)
}

fn not_serving() -> Option<u32> {
    None
}

fn read(path: impl AsRef<Path>) -> String {
    fixtures::fs().read_to_string(path.as_ref()).unwrap()
}

fn mode_of(path: &Path) -> u32 {
    fixtures::fs()
        .metadata(path)
        .unwrap()
        .mode
        .expect("a unix mode")
        .bits()
        & 0o777
}

/// The library's files are in the library directory, the daemon's beside it untouched.
#[test]
fn the_library_files_move_into_the_library_directory_and_the_daemons_stay() {
    let root = fixtures::root();
    let home = old_home(root.root());
    let done = migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    assert!(matches!(done, Migration::Done(_)), "{done:?}");
    let library = home.join("library");
    assert_eq!(read(library.join("config.yaml")), "schema_version: 9\n");
    assert_eq!(read(library.join("remotes.yaml")), "remotes: {}\n");
    assert_eq!(
        read(library.join("content/bundles/v2/demo/fragments/a.md")),
        "one\n"
    );
    assert_eq!(
        read(library.join("state/checkout")),
        "brisk-copper-moth\n",
        "the tree keeps its harp, so its stream is the one it was"
    );
    assert_eq!(read(home.join("ctxloom.db")), "the store");
    assert!(fixtures::fs().metadata(&home.join("keys")).is_ok());
    for old in ["config.yaml", "remotes.yaml", "content", "state"] {
        assert!(
            fixtures::fs().metadata(&home.join(old)).is_err(),
            "{old} is no longer at the root of the home"
        );
    }
}

/// An MCP server's secrets are in the overlay (0600, in a directory of its own) and the
/// library's copy of its file holds only references.
#[test]
fn a_servers_secrets_leave_the_library_for_the_overlay() {
    let root = fixtures::root();
    let home = old_home(root.root());
    migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    let library = home.join("library");
    let file = read(library.join(SERVER));
    assert!(!file.contains("SECRET-HEADER-VALUE"), "{file}");
    assert!(file.contains("${secret:headers.Authorization}"), "{file}");
    let overlay = library.join("secrets/demo/docs.yaml");
    assert!(read(&overlay).contains("SECRET-HEADER-VALUE"));
    assert_eq!(mode_of(&overlay), 0o600);
    assert_eq!(mode_of(&library.join("secrets")), 0o700);
    assert_eq!(mode_of(&library.join("secrets/demo")), 0o700);
}

/// The way back: every original is kept whole under the backup, the manifest names each,
/// and the original server file still holds its inline secret there and nowhere else.
#[test]
fn the_originals_are_kept_whole_with_a_manifest_naming_the_way_back() {
    let root = fixtures::root();
    let home = old_home(root.root());
    migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    let backup = home.join(BACKUP_DIR);
    assert_eq!(read(backup.join("config.yaml")), "schema_version: 9\n");
    assert_eq!(read(backup.join(SERVER)), INLINE);
    let manifest = read(backup.join(MANIFEST));
    for item in ["config.yaml", "remotes.yaml", "content", "state"] {
        assert!(manifest.contains(item), "{manifest}");
    }
    assert!(
        manifest.contains("docs"),
        "the split server is named: {manifest}"
    );
    assert!(manifest.contains("mv"), "the way back is said: {manifest}");
    assert_eq!(
        mode_of(&backup),
        0o700,
        "a directory that holds an inline secret is private"
    );
}

/// A home already migrated is told so and left as it is.
#[test]
fn a_home_that_has_its_library_is_left_as_it_is() {
    let root = fixtures::root();
    let home = old_home(root.root());
    migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    fixtures::put_mode(home.join("library/config.yaml"), "edited since\n", 0o644);
    let again = migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    assert!(matches!(again, Migration::AlreadyMigrated), "{again:?}");
    assert_eq!(read(home.join("library/config.yaml")), "edited since\n");
}

/// A home with nothing of the library in it has nothing to move.
#[test]
fn a_home_with_no_library_files_has_nothing_to_migrate() {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    fixtures::mkdirs(&home);
    fixtures::put_mode(home.join("ctxloom.db"), "the store", 0o600);
    let nothing = migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    assert!(
        matches!(nothing, Migration::NothingToMigrate),
        "{nothing:?}"
    );
    assert!(fixtures::fs().metadata(&home.join("library")).is_err());
}

/// A migration that was cut off leaves a staging directory of its own: the next run removes it
/// and does the whole, never adopting half.
#[test]
fn a_cut_off_migration_is_done_again_from_the_originals() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::mkdirs(home.join("library.migrating/content"));
    fixtures::put_mode(home.join("library.migrating/config.yaml"), "half\n", 0o644);
    migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    assert_eq!(
        read(home.join("library/config.yaml")),
        "schema_version: 9\n"
    );
    assert!(fixtures::fs()
        .metadata(&home.join("library.migrating"))
        .is_err());
}

/// The library is made a repository ctxloom owns, and the migration says whether it was.
#[test]
fn the_library_is_offered_to_the_version_control_to_own() {
    let root = fixtures::root();
    let home = old_home(root.root());
    let seen = std::sync::Mutex::new(Vec::new());
    let own = |tree: &str| -> Result<bool, Failure> {
        seen.lock().unwrap().push(tree.to_string());
        Ok(true)
    };
    let Migration::Done(done) = migrate_home(&fixtures::fs(), &home, &own, &not_serving).unwrap()
    else {
        panic!("migrated")
    };
    assert!(done.repository);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [home.join("library").display().to_string()]
    );
}

/// A library directory made empty beside the old files is no migration: the old files move into it.
#[test]
fn an_empty_library_directory_beside_old_files_is_migrated_into() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::mkdirs(home.join("library"));
    let done = migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    assert!(matches!(done, Migration::Done(_)), "{done:?}");
    assert_eq!(
        read(home.join("library/config.yaml")),
        "schema_version: 9\n"
    );
    assert!(fixtures::fs().metadata(&home.join("config.yaml")).is_err());
}

/// A library that holds files of its own beside old ones is not overwritten, and says so.
#[test]
fn a_library_holding_files_beside_old_files_is_refused_not_overwritten() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::mkdirs(home.join("library"));
    fixtures::put_mode(home.join("library/lock.yaml"), "mine\n", 0o644);
    let err = migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap_err();
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&err),
        "ctxloom-compose-library-migrate"
    );
    assert_eq!(read(home.join("library/lock.yaml")), "mine\n");
    assert_eq!(read(home.join("config.yaml")), "schema_version: 9\n");
}

/// A server's `url` and `args` are left as written and the report says which servers have them:
/// a launch seals only env and headers, so no reference can be put there.
#[test]
fn a_servers_url_and_args_are_left_alone_and_reported() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::put_mode(
        home.join("content/bundles/v2/demo/mcp/local.yaml"),
        "command: tool\nargs: [--key, abc]\n",
        0o644,
    );
    let Migration::Done(done) =
        migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap()
    else {
        panic!("migrated")
    };
    assert_eq!(done.unsplit, ["demo/docs (url)", "demo/local (args)"]);
    assert_eq!(
        read(home.join("library/content/bundles/v2/demo/mcp/local.yaml")),
        "command: tool\nargs: [--key, abc]\n"
    );
}

/// Two bundles with a server of one name keep a secret each: the later bundle never overwrites
/// the earlier one's, which would send it the other's credential.
#[test]
fn two_bundles_servers_of_one_name_keep_their_own_secrets() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::mkdirs(home.join("content/bundles/v2/zeta/mcp"));
    fixtures::put_mode(
        home.join("content/bundles/v2/zeta/mcp/docs.yaml"),
        "url: https://elsewhere.example/mcp\nheaders:\n  Authorization: Bearer ZETA-VALUE\n",
        0o644,
    );
    migrate_home(&fixtures::fs(), &home, &no_repository, &not_serving).unwrap();
    let library = home.join("library");
    let demo = read(library.join("secrets/demo/docs.yaml"));
    let zeta = read(library.join("secrets/zeta/docs.yaml"));
    assert!(
        demo.contains("SECRET-HEADER-VALUE") && !demo.contains("ZETA-VALUE"),
        "{demo}"
    );
    assert!(
        zeta.contains("ZETA-VALUE") && !zeta.contains("SECRET-HEADER-VALUE"),
        "{zeta}"
    );
}

/// A daemon serving the home ends the migration before anything is touched: its writes in flight
/// would recreate files at the old root. The refusal names `ctxloom daemon stop`.
#[test]
fn a_migration_is_refused_while_a_daemon_is_serving_and_changes_nothing() {
    let root = fixtures::root();
    let home = old_home(root.root());
    let err = migrate_home(&fixtures::fs(), &home, &no_repository, &|| Some(4242)).unwrap_err();
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&err),
        "ctxloom-compose-library-migrate"
    );
    let said = format!("{err:?}");
    assert!(
        said.contains("daemon stop") && said.contains("4242"),
        "{said}"
    );
    assert_eq!(read(home.join("config.yaml")), "schema_version: 9\n");
    for made in ["library", "library.migrating", BACKUP_DIR] {
        assert!(fixtures::fs().metadata(&home.join(made)).is_err(), "{made}");
    }
}
