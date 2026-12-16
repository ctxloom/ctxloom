//! `ctxloom library migrate`: the home's library files move into its library
//! directory (D-layout), the originals kept whole beside it, an MCP server's
//! secrets split out of the copy.

use std::path::{Path, PathBuf};

use ctxloom_ports::Failure;

use super::{migrate_home, Migration, Seams, Step, BACKUP_DIR, MANIFEST};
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

fn goes_on(_: &Step) -> Result<(), String> {
    Ok(())
}

/// The seams of a migration that makes no repository, has no daemon beside it and is never killed.
fn plain() -> Seams<'static> {
    Seams {
        own: &no_repository,
        serving: &not_serving,
        reached: &goes_on,
    }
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
    let done = migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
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
    migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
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
    migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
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
    migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
    fixtures::put_mode(home.join("library/config.yaml"), "edited since\n", 0o644);
    let again = migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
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
    let nothing = migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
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
    migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
    assert_eq!(
        read(home.join("library/config.yaml")),
        "schema_version: 9\n"
    );
    assert!(fixtures::fs()
        .metadata(&home.join("library.migrating"))
        .is_err());
}

/// A library directory made empty beside the old files is no migration: the old files move into it.
#[test]
fn an_empty_library_directory_beside_old_files_is_migrated_into() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::mkdirs(home.join("library"));
    let done = migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
    assert!(matches!(done, Migration::Done(_)), "{done:?}");
    assert_eq!(
        read(home.join("library/config.yaml")),
        "schema_version: 9\n"
    );
    assert!(fixtures::fs().metadata(&home.join("config.yaml")).is_err());
}

/// What a config write on an old-layout home leaves (the library holds only the written
/// `config.yaml`, no repository) is an unfinished migration: `migrate` completes it. The library's
/// config wins, the root's is kept whole in the backup, and the rest moves as in any migration.
#[test]
fn a_library_holding_only_a_written_config_beside_old_files_is_completed() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::mkdirs(home.join("library"));
    fixtures::put_mode(
        home.join("library/config.yaml"),
        "schema_version: 9\nwritten: later\n",
        0o644,
    );
    let seen = std::sync::Mutex::new(Vec::new());
    let own = |tree: &str| -> Result<bool, Failure> {
        seen.lock().unwrap().push(tree.to_string());
        Ok(true)
    };
    let seams = Seams {
        own: &own,
        ..plain()
    };
    let done = migrate_home(&fixtures::fs(), &home, &seams).unwrap();
    assert!(matches!(done, Migration::Done(_)), "{done:?}");
    let library = home.join("library");
    assert_eq!(
        read(library.join("config.yaml")),
        "schema_version: 9\nwritten: later\n",
        "the library's config wins"
    );
    assert_eq!(read(library.join("remotes.yaml")), "remotes: {}\n");
    assert_eq!(read(library.join("state/checkout")), "brisk-copper-moth\n");
    assert!(!read(library.join(SERVER)).contains("SECRET-HEADER-VALUE"));
    assert!(fixtures::fs().metadata(&library.join("secrets")).is_ok());
    let backup = home.join(BACKUP_DIR);
    assert_eq!(
        read(backup.join("config.yaml")),
        "schema_version: 9\n",
        "the root's config is kept"
    );
    assert!(fixtures::fs().metadata(&backup.join(MANIFEST)).is_ok());
    for old in ["config.yaml", "remotes.yaml", "content", "state"] {
        assert!(fixtures::fs().metadata(&home.join(old)).is_err(), "{old}");
    }
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [library.display().to_string()],
        "the repository is made in the library"
    );
    let again = migrate_home(&fixtures::fs(), &home, &seams).unwrap();
    assert!(matches!(again, Migration::AlreadyMigrated), "{again:?}");
}

/// A library that holds files of its own beside old ones is not overwritten, and says so.
#[test]
fn a_library_holding_files_beside_old_files_is_refused_not_overwritten() {
    let root = fixtures::root();
    let home = old_home(root.root());
    fixtures::mkdirs(home.join("library"));
    fixtures::put_mode(home.join("library/lock.yaml"), "mine\n", 0o644);
    let err = migrate_home(&fixtures::fs(), &home, &plain()).unwrap_err();
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&err),
        "ctxloom-compose-library-migrate"
    );
    assert_eq!(read(home.join("library/lock.yaml")), "mine\n");
    assert_eq!(read(home.join("config.yaml")), "schema_version: 9\n");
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
    migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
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
    let err = migrate_home(
        &fixtures::fs(),
        &home,
        &Seams {
            serving: &|| Some(4242),
            ..plain()
        },
    )
    .unwrap_err();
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

// E3, E8: a migration killed at any step is finished by the next run, and says what state it is in.

/// What a finished migration leaves, whichever way it got there: the library whole, every original
/// in the backup beside its manifest, no staging, nothing of the originals left at the root.
fn assert_finished(home: &Path) {
    let library = home.join("library");
    assert_eq!(read(library.join("config.yaml")), "schema_version: 9\n");
    assert!(!read(library.join(SERVER)).contains("SECRET-HEADER-VALUE"));
    assert!(read(library.join("secrets/demo/docs.yaml")).contains("SECRET-HEADER-VALUE"));
    let backup = home.join(BACKUP_DIR);
    assert!(read(backup.join(MANIFEST)).contains("mv "));
    assert_eq!(read(backup.join(SERVER)), INLINE);
    for name in ["config.yaml", "remotes.yaml", "content", "state"] {
        assert!(
            fixtures::fs().metadata(&home.join(name)).is_err(),
            "{name} is still at the root"
        );
        assert!(
            fixtures::fs().metadata(&backup.join(name)).is_ok(),
            "{name} is not in the backup"
        );
    }
    assert!(fixtures::fs()
        .metadata(&home.join("library.migrating"))
        .is_err());
}

/// The steps a kill can land after, as the migration reports reaching them.
fn kill_points() -> Vec<Step> {
    let mut steps = vec![Step::Staged, Step::Prepared, Step::Placed];
    for name in ["config.yaml", "remotes.yaml", "content", "state"] {
        steps.push(Step::Moved(name.to_string()));
    }
    steps
}

/// Killed after any step, the next run finishes the migration; until it does, a reader of the home
/// is refused (the home is not read as empty or as half), and the error says whether anything was
/// changed.
#[test]
fn a_migration_killed_at_any_step_is_finished_by_the_next_run() {
    for kill in kill_points() {
        let root = fixtures::root();
        let home = old_home(root.root());
        let dies = |step: &Step| {
            if *step == kill {
                Err("killed".to_string())
            } else {
                Ok(())
            }
        };
        let err = migrate_home(
            &fixtures::fs(),
            &home,
            &Seams {
                reached: &dies,
                ..plain()
            },
        )
        .expect_err("the kill ends it");
        let said = format!("{err:?}");
        let placed = !matches!(kill, Step::Staged | Step::Prepared);
        assert!(
            said.contains(&format!("placed: {placed}")),
            "{kill:?}: {said}"
        );
        // A reader is refused while any of config, remotes, lock or content is still at the root.
        if matches!(kill, Step::Placed)
            || matches!(kill, Step::Moved(ref n) if n == "config.yaml" || n == "remotes.yaml")
        {
            assert!(
                config_files::holds_old_layout(fixtures::fs().as_ref(), &home),
                "{kill:?}: a reader is refused while originals sit at the root"
            );
        }
        let done = migrate_home(&fixtures::fs(), &home, &plain())
            .unwrap_or_else(|e| panic!("{kill:?}: {e:?}"));
        // Killed after the last original was moved, there is nothing left to finish.
        let last = matches!(kill, Step::Moved(ref n) if n == "state");
        assert!(
            matches!(done, Migration::Done(_)) != last,
            "{kill:?}: {done:?}"
        );
        assert_finished(&home);
        let again = migrate_home(&fixtures::fs(), &home, &plain()).unwrap();
        assert_eq!(again, Migration::AlreadyMigrated, "{kill:?}");
    }
}

/// The repository is built in the staging directory, so the library appears whole: the `own` seam
/// is given the staging path, never the library's.
#[test]
fn the_repository_is_made_in_staging_and_the_library_appears_whole() {
    let root = fixtures::root();
    let home = old_home(root.root());
    let seen = std::sync::Mutex::new(Vec::new());
    let own = |tree: &str| -> Result<bool, Failure> {
        seen.lock().unwrap().push(tree.to_string());
        assert!(
            fixtures::fs()
                .metadata(&Path::new(tree).join("config.yaml"))
                .is_ok(),
            "the files are in staging before the repository is made"
        );
        Ok(true)
    };
    migrate_home(
        &fixtures::fs(),
        &home,
        &Seams {
            own: &own,
            ..plain()
        },
    )
    .unwrap();
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [home.join("library.migrating").display().to_string()]
    );
}

/// A repository that cannot be made refuses the migration before anything is changed, saying why:
/// the failure is not read as "git not found".
#[test]
fn a_repository_that_cannot_be_made_refuses_the_migration_unchanged() {
    let root = fixtures::root();
    let home = old_home(root.root());
    let own = |_: &str| -> Result<bool, Failure> {
        Err(Box::new(crate::LibError::LibraryMigrate {
            step: "init".into(),
            detail: "the disk said no".into(),
            placed: false,
        }))
    };
    let err = migrate_home(
        &fixtures::fs(),
        &home,
        &Seams {
            own: &own,
            ..plain()
        },
    )
    .unwrap_err();
    let said = format!("{err:?}");
    assert!(
        said.contains("the disk said no") && said.contains("repository"),
        "{said}"
    );
    assert_eq!(read(home.join("config.yaml")), "schema_version: 9\n");
    assert!(fixtures::fs().metadata(&home.join("library")).is_err());
}
