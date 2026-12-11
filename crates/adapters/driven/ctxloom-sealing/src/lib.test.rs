use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms, Rooted};
use run_ports::{KeySet, ProjectEvidence, ProjectSecrets, Sealer, SealingError};

use super::{
    legacy_key_path, stored_key_digest, stored_key_path, sweep_orphan_temps, AngzarrSealer,
    Imported, StoredSecrets,
};

const KEY: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const OTHER: &str = "0303030303030303030303030303030303030303030303030303030303030303";
const OLD: &str = "0202020202020202020202020202020202020202020202020202020202020202";

fn host() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).unwrap())
}

fn evidence() -> ProjectEvidence {
    ProjectEvidence {
        project_id: "p-1".to_string(),
    }
}

/// A project root holding the `.env` `text`, if any: a file no key is read
/// from.
fn project(text: Option<&str>) -> Rooted {
    let root = Rooted::temp().unwrap();
    if let Some(text) = text {
        host()
            .write_atomic(
                &root.root().join(".env"),
                text.as_bytes(),
                Perms::Exact(os::Mode::from_bits(0o600)),
            )
            .unwrap();
    }
    root
}

/// ctxloom's home, a directory of its own.
fn home() -> Rooted {
    Rooted::temp().unwrap()
}

/// Writes `text` at `path`, its directories made.
fn put_at(path: &Path, text: &str) {
    host()
        .create_dir_all(path.parent().unwrap(), os::Mode::from_bits(0o700))
        .unwrap();
    host()
        .write_atomic(
            path,
            text.as_bytes(),
            Perms::Exact(os::Mode::from_bits(0o600)),
        )
        .unwrap();
}

/// Writes `text` as the stored key of project `p-1` under `home`.
fn store_key(home: &Path, text: &str) {
    put_at(&stored_key_path(home, "p-1"), text);
}

/// The key set of a project whose stored key is `key`, ctxloom's home a
/// fresh one.
fn keys(key: &str) -> KeySet {
    let home = home();
    store_key(home.root(), key);
    StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap()
}

/// A sealed value does not contain the plaintext and opens back to it with the same key set
/// and field.
#[test]
fn a_secret_sealed_opens_with_the_same_set_and_is_not_the_secret() {
    let set = keys(KEY);
    let sealed = AngzarrSealer
        .seal(&set, "ANTHROPIC_API_KEY", b"fixture-secret")
        .unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("fixture-secret"));
    assert_eq!(
        AngzarrSealer
            .open(&set, "ANTHROPIC_API_KEY", &sealed)
            .unwrap(),
        b"fixture-secret"
    );
}

/// A sealed value is bound to its field name, so opening it under another field fails.
#[test]
fn a_sealed_value_opens_for_its_own_field_alone() {
    let set = keys(KEY);
    let sealed = AngzarrSealer.seal(&set, "A", b"v").unwrap();
    assert!(matches!(
        AngzarrSealer.open(&set, "B", &sealed),
        Err(SealingError::Open { .. })
    ));
}

/// Sealing the same plaintext twice gives different ciphertexts, so equal secrets are not
/// recognisable.
#[test]
fn sealing_twice_gives_two_values() {
    let set = keys(KEY);
    assert_ne!(
        AngzarrSealer.seal(&set, "A", b"v").unwrap(),
        AngzarrSealer.seal(&set, "A", b"v").unwrap()
    );
}

/// Opening a value sealed to a key the current set no longer holds fails as an unknown key
/// that names the missing key's id.
#[test]
fn a_value_sealed_to_a_key_the_set_lost_is_an_unknown_key_naming_its_id() {
    let old = keys(OLD);
    let sealed = AngzarrSealer.seal(&old, "A", b"v").unwrap();
    let now = keys(KEY);
    let Err(SealingError::UnknownKey { key_id, .. }) = AngzarrSealer.open(&now, "A", &sealed)
    else {
        panic!("an unknown key");
    };
    assert_eq!(key_id, old.current().id);
}

/// A key set identifies keys by id and fingerprint, its Debug output never shows key
/// material, and announcing it happens once across all clones.
#[test]
fn a_key_set_names_its_keys_by_id_and_fingerprint_and_debug_shows_no_key() {
    let set = keys(KEY);
    assert!(set.current().id.starts_with("k-"));
    assert_eq!(set.current().fingerprint.len(), 32);
    assert!(!format!("{set:?}").contains(KEY));
    assert!(set.announce(), "the first announcement");
    assert!(!set.clone().announce(), "told once, by any clone");
}

/// A project's first sealing generates a 256-bit key and keeps it in ctxloom's home under the
/// project's id, the same key thereafter and none in the repository.
#[test]
fn a_project_with_no_stored_key_gets_one_generated_and_kept() {
    let home = home();
    let secrets = StoredSecrets::new(host(), home.root());
    let root = project(None);
    let generated = secrets.key_set("demo", &evidence()).unwrap();
    let key_file = home.root().join("keys/p-1/seal.key");
    assert!(
        host().exists(&key_file).unwrap(),
        "kept in ctxloom's home under the project's id"
    );
    assert_eq!(host().read_to_string(&key_file).unwrap().trim().len(), 64);
    // the same key every time, and the repository holds none of it
    assert_eq!(
        secrets.key_set("demo", &evidence()).unwrap().current().id,
        generated.current().id
    );
    assert_eq!(host().read_dir(root.root()).unwrap().len(), 0);
}

/// The generated key file is readable by its owner alone (0600) where the host keeps modes.
#[test]
fn the_generated_key_is_private_to_its_owner() {
    let home = home();
    StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap();
    // where the host keeps modes (none on Windows)
    if let Some(mode) = host()
        .metadata(&home.root().join("keys/p-1/seal.key"))
        .unwrap()
        .mode
    {
        assert_eq!(mode, os::Mode::from_bits(0o600));
    }
}

/// Plants a `.env` holding `text` in every directory `key_set` touches under `home`: ctxloom's
/// home, `keys/`, the project's key directory and its legacy directory. A key read from any of
/// them would be a key the stored file does not hold.
fn plant_dotenvs(home: &Path, text: &str) -> Vec<std::path::PathBuf> {
    let key_dir = stored_key_path(home, "p-1").parent().unwrap().to_path_buf();
    let dirs = [
        home.to_path_buf(),
        key_dir.parent().unwrap().to_path_buf(),
        key_dir,
        legacy_key_path(home, "p-1").parent().unwrap().to_path_buf(),
    ];
    dirs.iter()
        .map(|dir| {
            let path = dir.join(".env");
            put_at(&path, text);
            path
        })
        .collect()
}

/// A `.env` naming seal keys, in every directory the key lookup touches, changes nothing: the
/// stored key stands and no key from a `.env` rides beside it.
#[test]
fn the_canary_test_template_free() {
    let home = home();
    store_key(home.root(), KEY);
    let dotenvs = plant_dotenvs(
        home.root(),
        &format!(
            "CTXLOOM_SEAL_KEY={OTHER}\nCTXLOOM_SEAL_KEY_PREVIOUS={OLD}\nexport CTXLOOM_SEAL_KEY={OTHER}\n"
        ),
    );
    let set = StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap();
    for dotenv in &dotenvs {
        assert!(host().exists(dotenv).unwrap(), "{dotenv:?} is still there");
    }
    assert_eq!(
        set.current().id,
        keys(KEY).current().id,
        "the stored key stands"
    );
    assert_ne!(set.current().id, keys(OTHER).current().id);
    assert_ne!(set.current().id, keys(OLD).current().id);
    assert!(
        set.earlier().is_empty(),
        "no key of the .env rides beside it"
    );
    let sealed = AngzarrSealer.seal(&set, "A", b"v").unwrap();
    assert_eq!(AngzarrSealer.open(&set, "A", &sealed).unwrap(), b"v");
}

/// Concurrent first sealings of one project settle on one key, since the file is moved in
/// without replacing, and no loser's file is left.
#[test]
fn concurrent_first_sealings_make_one_key() {
    let home = Arc::new(home());
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let evidence = evidence();
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let (home, barrier, evidence) = (home.clone(), barrier.clone(), evidence.clone());
            std::thread::spawn(move || {
                let secrets = StoredSecrets::new(host(), home.root());
                barrier.wait();
                secrets
                    .key_set("demo", &evidence)
                    .unwrap()
                    .current()
                    .id
                    .clone()
            })
        })
        .collect();
    let ids: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(ids.windows(2).all(|pair| pair[0] == pair[1]), "{ids:?}");
    let kept: Vec<String> = host()
        .read_dir(&home.root().join("keys/p-1"))
        .unwrap()
        .into_iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept, ["seal.key"], "no stray file of a loser");
}

/// A project id that is a path (such as `../escape`) is refused as a seal failure and no
/// directory is made for it.
#[test]
fn a_project_name_that_is_a_path_has_no_key_directory() {
    let home = home();
    let secrets = StoredSecrets::new(host(), home.root());
    let mut evidence = evidence();
    evidence.project_id = "../escape".to_string();
    assert!(matches!(
        secrets.key_set("demo", &evidence),
        Err(SealingError::Seal { .. })
    ));
    assert!(!host().exists(&home.root().join("escape")).unwrap());
}

/// A stored key that is not 64 hex characters is refused as a bad key naming the project and
/// stored file, never the value or the .env.
#[test]
fn a_key_that_is_no_key_is_refused_naming_the_stored_path_not_the_value() {
    for bad in ["not hex", "0101", &"zz".repeat(32)] {
        let home = home();
        store_key(home.root(), bad);
        let error = StoredSecrets::new(host(), home.root())
            .key_set("demo", &evidence())
            .unwrap_err();
        let stored = stored_key_path(home.root(), "p-1").display().to_string();
        assert!(
            matches!(&error, SealingError::BadKey { project, file } if project == "demo" && *file == stored),
            "{error:?}"
        );
        assert!(!error.to_string().contains(bad));
        assert!(!error.to_string().contains(".env"));
    }
}

fn mode_of(path: &Path) -> Option<os::Mode> {
    host().metadata(path).unwrap().mode
}

/// The key lives at keys/<project id>/seal.key with private (0700) directories and nothing is
/// put under projects/.
#[test]
fn the_key_is_made_under_keys_with_private_directories() {
    let home = home();
    StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap();
    assert_eq!(
        stored_key_path(home.root(), "p-1"),
        home.root().join("keys/p-1/seal.key")
    );
    assert!(host().exists(&stored_key_path(home.root(), "p-1")).unwrap());
    assert!(!host().exists(&home.root().join("projects")).unwrap());
    if let Some(mode) = mode_of(&home.root().join("keys")) {
        assert_eq!(mode, os::Mode::from_bits(0o700));
        assert_eq!(
            mode_of(&home.root().join("keys/p-1")).unwrap(),
            os::Mode::from_bits(0o700)
        );
    }
}

/// A key at the legacy location is moved to the new one once, and a file later reappearing at
/// the old place is not a second source.
#[test]
fn a_key_at_the_old_place_is_moved_once_and_never_read_there_again() {
    let home = home();
    put_at(&legacy_key_path(home.root(), "p-1"), KEY);
    let secrets = StoredSecrets::new(host(), home.root());
    let moved = secrets.key_set("demo", &evidence()).unwrap();
    assert_eq!(moved.current().id, keys(KEY).current().id, "the same key");
    assert!(!host().exists(&legacy_key_path(home.root(), "p-1")).unwrap());
    assert!(host().exists(&stored_key_path(home.root(), "p-1")).unwrap());
    put_at(&legacy_key_path(home.root(), "p-1"), OTHER);
    assert_eq!(
        secrets.key_set("demo", &evidence()).unwrap().current().id,
        moved.current().id,
        "a file back at the old place is not a second source"
    );
}

/// A project with an empty id has no key and makes no keys directory, while two projects with
/// different ids get different keys.
#[test]
fn a_project_with_no_id_has_no_key_and_two_projects_have_two() {
    let home = home();
    let secrets = StoredSecrets::new(host(), home.root());
    let none = ProjectEvidence {
        project_id: String::new(),
    };
    assert!(matches!(
        secrets.key_set("demo", &none),
        Err(SealingError::Unregistered { .. })
    ));
    assert!(!host().exists(&home.root().join("keys")).unwrap());
    let a = secrets.key_set("a", &evidence()).unwrap();
    let b = secrets
        .key_set(
            "b",
            &ProjectEvidence {
                project_id: "p-2".to_string(),
            },
        )
        .unwrap();
    assert_ne!(a.current().id, b.current().id);
}

/// A key directory that is a symlink is not followed: sealing fails with no key and nothing
/// is written through the link.
#[test]
fn a_linked_key_directory_is_refused_and_nothing_is_written_through_it() {
    let home = home();
    let elsewhere = Rooted::temp().unwrap();
    host()
        .create_dir_all(&home.root().join("keys"), os::Mode::from_bits(0o700))
        .unwrap();
    host()
        .symlink_dir(elsewhere.root(), &home.root().join("keys/p-1"))
        .unwrap();
    let error = StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap_err();
    assert!(matches!(error, SealingError::NoKey { .. }), "{error:?}");
    assert!(host().read_dir(elsewhere.root()).unwrap().is_empty());
}

/// A stored key found with looser permissions is tightened to 0600 rather than trusted as it
/// is.
#[test]
fn a_stored_key_that_others_could_read_is_made_private() {
    let home = home();
    store_key(home.root(), KEY);
    let path = stored_key_path(home.root(), "p-1");
    if mode_of(&path).is_none() {
        return;
    }
    host()
        .set_permissions(&path, os::Mode::from_bits(0o644))
        .unwrap();
    StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap();
    assert_eq!(mode_of(&path).unwrap(), os::Mode::from_bits(0o600));
}

/// With no stored key, a `.env` naming one, in every directory the key lookup touches, is no
/// help: a key is generated instead, and it is the one stored.
#[test]
fn a_dotenv_naming_a_key_does_not_become_the_projects_key() {
    let home = home();
    plant_dotenvs(home.root(), &format!("CTXLOOM_SEAL_KEY={OTHER}\n"));
    let set = StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap();
    assert_ne!(set.current().id, keys(OTHER).current().id);
    let stored = read_text(&stored_key_path(home.root(), "p-1"));
    assert_ne!(stored.trim(), OTHER, "the stored key is a generated one");
}

/// The key digest used as a memo stamp reflects the key's content, so a same-length
/// replacement differs and an absent key has none.
#[test]
fn the_key_digest_tells_a_same_length_replacement_apart() {
    let home = home();
    assert_eq!(stored_key_digest(&*host(), home.root(), "p-1"), None);
    store_key(home.root(), KEY);
    let first = stored_key_digest(&*host(), home.root(), "p-1").unwrap();
    store_key(home.root(), OTHER);
    let second = stored_key_digest(&*host(), home.root(), "p-1").unwrap();
    assert_ne!(first, second);
    assert_eq!(KEY.len(), OTHER.len());
}

// ---- export and import of a project's key ----

fn secrets(home: &Rooted) -> StoredSecrets {
    StoredSecrets::new(host(), home.root())
}

fn read_text(path: &Path) -> String {
    host().read_to_string(path).unwrap()
}

/// Export writes the key to a new 0600 file named by the caller and leaves the stored key
/// untouched.
#[test]
fn export_writes_the_key_to_a_new_private_file_and_nothing_else() {
    let home = home();
    store_key(home.root(), KEY);
    let out = Rooted::temp().unwrap();
    let dest = out.root().join("p-1.key");
    secrets(&home).export_key("demo", "p-1", &dest).unwrap();
    assert_eq!(read_text(&dest), format!("{KEY}\n"));
    if let Some(mode) = mode_of(&dest) {
        assert_eq!(mode, os::Mode::from_bits(0o600));
    }
    assert_eq!(read_text(&stored_key_path(home.root(), "p-1")).trim(), KEY);
}

/// Export refuses an existing destination, leaves it as it was and does not put the key in
/// the error.
#[test]
fn export_refuses_to_overwrite_a_file_and_leaves_it_as_it_was() {
    let home = home();
    store_key(home.root(), KEY);
    let out = Rooted::temp().unwrap();
    let dest = out.root().join("p-1.key");
    put_at(&dest, "precious");
    let error = secrets(&home).export_key("demo", "p-1", &dest).unwrap_err();
    assert!(
        matches!(&error, SealingError::KeyFileExists { file } if *file == dest.display().to_string()),
        "{error:?}"
    );
    assert_eq!(read_text(&dest), "precious");
    assert!(!error.to_string().contains(KEY));
}

/// Export of a project that has no key is a no-key refusal that writes no file and makes no
/// key.
#[test]
fn export_of_a_project_with_no_key_is_a_no_key_refusal_and_writes_no_file() {
    let home = home();
    let out = Rooted::temp().unwrap();
    let dest = out.root().join("p-1.key");
    let error = secrets(&home).export_key("demo", "p-1", &dest).unwrap_err();
    assert!(matches!(error, SealingError::NoKey { .. }), "{error:?}");
    assert!(!host().exists(&dest).unwrap());
    assert!(
        !host().exists(&home.root().join("keys")).unwrap(),
        "export makes no key"
    );
}

/// Export syncs the destination's directory after creating the file, so the backup survives a
/// power loss.
#[test]
fn export_syncs_the_destinations_directory_after_creating_the_file() {
    let home = home();
    store_key(home.root(), KEY);
    let out = Rooted::temp().unwrap();
    let dest = out.root().join("p-1.key");
    let recording = Arc::new(file_system::Recording::over(host()));
    StoredSecrets::new(Arc::clone(&recording) as Arc<dyn Fs>, home.root())
        .export_key("demo", "p-1", &dest)
        .unwrap();
    let calls = recording.calls();
    let made = calls
        .iter()
        .position(|c| *c == file_system::Call::Create(dest.clone()))
        .expect("the file was created");
    let synced = calls
        .iter()
        .position(|c| *c == file_system::Call::SyncDir(out.root().to_path_buf()))
        .expect("the destination's directory was synced");
    assert!(made < synced, "{calls:?}");
}

/// Export onto a dangling symlink counts as an existing path and is refused, writing nothing
/// through the link.
#[test]
fn export_onto_a_dangling_symlink_is_refused_and_writes_through_nothing() {
    let home = home();
    store_key(home.root(), KEY);
    let out = Rooted::temp().unwrap();
    let target = out.root().join("elsewhere.key");
    let dest = out.root().join("p-1.key");
    host().symlink_dir(&target, &dest).unwrap();
    let error = secrets(&home).export_key("demo", "p-1", &dest).unwrap_err();
    assert!(
        matches!(&error, SealingError::KeyFileExists { file } if *file == dest.display().to_string()),
        "{error:?}"
    );
    assert!(
        !host().exists(&target).unwrap(),
        "nothing written through the link"
    );
}

/// Export into a directory that does not exist is a key-file refusal.
#[test]
fn export_into_a_missing_directory_is_a_key_file_refusal() {
    let home = home();
    store_key(home.root(), KEY);
    let out = Rooted::temp().unwrap();
    let error = secrets(&home)
        .export_key("demo", "p-1", &out.root().join("no/such/dir/k"))
        .unwrap_err();
    assert!(matches!(error, SealingError::KeyFile { .. }), "{error:?}");
}

/// Importing from a FIFO is refused promptly, rather than blocking the daemon's thread on a
/// pipe with no writer.
#[cfg(unix)]
#[test]
fn import_of_a_fifo_is_refused_without_blocking() {
    let home = home();
    let src = Rooted::temp().unwrap();
    let fifo = src.root().join("pipe");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let (done, asked) = std::sync::mpsc::channel();
    let secrets = secrets(&home);
    let at = fifo.clone();
    std::thread::spawn(move || {
        let _ = done.send(secrets.import_key("demo", "p-1", &at));
    });
    let error = asked
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the import returned instead of blocking on the FIFO")
        .unwrap_err();
    assert!(
        matches!(&error, SealingError::KeyFile { file, .. } if *file == fifo.display().to_string()),
        "{error:?}"
    );
}

/// Importing from a device file is refused and installs no key.
#[cfg(unix)]
#[test]
fn import_of_a_device_is_refused_and_installs_nothing() {
    let home = home();
    let error = secrets(&home)
        .import_key("demo", "p-1", Path::new("/dev/zero"))
        .unwrap_err();
    assert!(matches!(error, SealingError::KeyFile { .. }), "{error:?}");
    assert!(!host().exists(&stored_key_path(home.root(), "p-1")).unwrap());
}

/// Importing an oversized file is refused naming the file but not its content, and installs
/// nothing.
#[test]
fn import_of_an_oversized_file_is_refused_naming_the_file_not_the_content() {
    let home = home();
    let src = Rooted::temp().unwrap();
    let big = src.root().join("big");
    put_at(&big, &format!("{KEY}{}", "a".repeat(1 << 20)));
    let error = secrets(&home).import_key("demo", "p-1", &big).unwrap_err();
    assert!(
        matches!(&error, SealingError::KeyFile { file, .. } if *file == big.display().to_string()),
        "{error:?}"
    );
    assert!(!format!("{error:?}").contains(KEY));
    assert!(!host().exists(&stored_key_path(home.root(), "p-1")).unwrap());
}

/// The import size cap is on the file, not the key: 256 bytes (key plus whitespace) are
/// accepted and 257 refused.
#[test]
fn import_reads_up_to_256_bytes_and_refuses_one_more() {
    let src = Rooted::temp().unwrap();
    let fits = src.root().join("fits");
    put_at(&fits, &format!("{KEY}{}", " ".repeat(256 - KEY.len())));
    let over = src.root().join("over");
    put_at(&over, &format!("{KEY}{}", " ".repeat(257 - KEY.len())));
    let home = home();
    let error = secrets(&home).import_key("demo", "p-1", &over).unwrap_err();
    assert!(matches!(error, SealingError::KeyFile { .. }), "{error:?}");
    assert_eq!(
        secrets(&home).import_key("demo", "p-1", &fits).unwrap(),
        Imported::Installed
    );
}

/// Importing into a project with no key installs it privately, and the project then seals
/// with that key.
#[test]
fn import_installs_a_key_when_the_project_has_none() {
    let home = home();
    let src = Rooted::temp().unwrap();
    put_at(&src.root().join("k"), &format!("{OTHER}\n"));
    let done = secrets(&home)
        .import_key("demo", "p-1", &src.root().join("k"))
        .unwrap();
    assert_eq!(done, Imported::Installed);
    let path = stored_key_path(home.root(), "p-1");
    assert_eq!(read_text(&path).trim(), OTHER);
    if let Some(mode) = mode_of(&path) {
        assert_eq!(mode, os::Mode::from_bits(0o600));
    }
    assert_eq!(
        secrets(&home)
            .key_set("demo", &evidence())
            .unwrap()
            .current()
            .id,
        keys(OTHER).current().id
    );
}

/// Importing the key a project already has, in any hex case, is reported unchanged and
/// changes nothing.
#[test]
fn import_of_the_same_key_changes_nothing() {
    let home = home();
    store_key(home.root(), KEY);
    let src = Rooted::temp().unwrap();
    put_at(&src.root().join("k"), &KEY.to_uppercase());
    let done = secrets(&home)
        .import_key("demo", "p-1", &src.root().join("k"))
        .unwrap();
    assert_eq!(done, Imported::Unchanged);
    assert_eq!(read_text(&stored_key_path(home.root(), "p-1")).trim(), KEY);
}

/// Importing a different key over an existing one is refused as a conflict, the stored key
/// stands, and neither key appears in the error.
#[test]
fn import_of_a_different_key_is_refused_and_the_stored_key_stands() {
    let home = home();
    store_key(home.root(), KEY);
    let src = Rooted::temp().unwrap();
    put_at(&src.root().join("k"), OTHER);
    let error = secrets(&home)
        .import_key("demo", "p-1", &src.root().join("k"))
        .unwrap_err();
    assert!(
        matches!(&error, SealingError::KeyConflict { project } if project == "demo"),
        "{error:?}"
    );
    assert_eq!(read_text(&stored_key_path(home.root(), "p-1")).trim(), KEY);
    assert!(!error.to_string().contains(OTHER) && !error.to_string().contains(KEY));
}

/// Importing a file that is not a key, or is missing, is refused naming the file and never
/// the value, and installs nothing.
#[test]
fn import_of_a_file_that_is_no_key_or_is_missing_is_refused_naming_the_file_not_the_value() {
    let home = home();
    let src = Rooted::temp().unwrap();
    for bad in ["not hex", "0101", &"zz".repeat(32)] {
        put_at(&src.root().join("k"), bad);
        let error = secrets(&home)
            .import_key("demo", "p-1", &src.root().join("k"))
            .unwrap_err();
        assert!(matches!(&error, SealingError::KeyFile { .. }), "{error:?}");
        assert!(!error.to_string().contains(bad));
    }
    let error = secrets(&home)
        .import_key("demo", "p-1", &src.root().join("absent"))
        .unwrap_err();
    assert!(matches!(error, SealingError::KeyFile { .. }));
    assert!(!host().exists(&stored_key_path(home.root(), "p-1")).unwrap());
}

/// A project with no id can neither export nor import a key.
#[test]
fn a_project_with_no_id_can_neither_export_nor_import() {
    let home = home();
    let src = Rooted::temp().unwrap();
    put_at(&src.root().join("k"), KEY);
    assert!(matches!(
        secrets(&home).import_key("demo", "", &src.root().join("k")),
        Err(SealingError::Unregistered { .. })
    ));
    assert!(matches!(
        secrets(&home).export_key("demo", "", &src.root().join("o")),
        Err(SealingError::Unregistered { .. })
    ));
}

/// A key exported from one home and imported into a fresh home yields the same key set there.
#[test]
fn export_then_import_on_a_fresh_home_gives_the_same_key() {
    let a = home();
    let b = home();
    let first = secrets(&a).key_set("demo", &evidence()).unwrap();
    let out = Rooted::temp().unwrap();
    let file = out.root().join("k");
    secrets(&a).export_key("demo", "p-1", &file).unwrap();
    secrets(&b).import_key("demo", "p-1", &file).unwrap();
    let second = secrets(&b).key_set("demo", &evidence()).unwrap();
    assert_eq!(first.current().id, second.current().id);
}

/// Replacing installs a different key over the stored one with private permissions (purge
/// build only, since what the old key sealed no longer opens).
#[cfg(feature = "purge")]
#[test]
fn replace_installs_a_different_key_over_the_stored_one() {
    let home = home();
    store_key(home.root(), KEY);
    let src = Rooted::temp().unwrap();
    put_at(&src.root().join("k"), OTHER);
    secrets(&home)
        .replace_key("demo", "p-1", &src.root().join("k"))
        .unwrap();
    assert_eq!(
        read_text(&stored_key_path(home.root(), "p-1")).trim(),
        OTHER
    );
    if let Some(mode) = mode_of(&stored_key_path(home.root(), "p-1")) {
        assert_eq!(mode, os::Mode::from_bits(0o600));
    }
}

// ---- the orphan temp sweep ----

fn exists(path: &Path) -> bool {
    host().symlink_metadata(path).is_ok()
}

/// The sweep removes exactly the orphan seal.key.<hex>.tmp a crash leaves beside a key,
/// reports how many, and leaves the key and every similarly named file.
#[test]
fn the_sweep_removes_an_orphan_temp_and_leaves_the_key_and_every_other_file() {
    let home = home();
    store_key(home.root(), KEY);
    let dir = stored_key_path(home.root(), "p-1")
        .parent()
        .unwrap()
        .to_path_buf();
    let orphan = dir.join("seal.key.0123456789abcdef.tmp");
    put_at(&orphan, "half");
    let others = [
        "seal.key.tmp",
        "seal.key..tmp",
        "seal.key.zz.tmp",
        "seal.key.0123456789abcdef.tmp.bak",
        "other.key.0123456789abcdef.tmp",
        "notes.tmp",
    ];
    for name in others {
        put_at(&dir.join(name), "kept");
    }
    assert_eq!(sweep_orphan_temps(&*host(), home.root()), 1);
    assert!(!exists(&orphan));
    assert_eq!(read_text(&stored_key_path(home.root(), "p-1")).trim(), KEY);
    for name in others {
        assert!(exists(&dir.join(name)), "{name} was removed");
    }
    assert_eq!(sweep_orphan_temps(&*host(), home.root()), 0);
}

/// The sweep covers every project's key directory and counts every orphan.
#[test]
fn the_sweep_counts_each_orphan_in_every_project_directory() {
    let home = home();
    for id in ["p-1", "p-2"] {
        put_at(&stored_key_path(home.root(), id), KEY);
        let dir = stored_key_path(home.root(), id)
            .parent()
            .unwrap()
            .to_path_buf();
        put_at(&dir.join("seal.key.aa.tmp"), "x");
        put_at(&dir.join("seal.key.bb.tmp"), "x");
    }
    assert_eq!(sweep_orphan_temps(&*host(), home.root()), 4);
}

/// The sweep removes temp-named files only directly inside keys/<id>/, not at the legacy
/// place, home, deeper or loose in keys/.
#[test]
fn the_sweep_touches_nothing_outside_keys() {
    let home = home();
    let legacy = legacy_key_path(home.root(), "p-1");
    let beside_legacy = legacy.parent().unwrap().join("seal.key.aa.tmp");
    put_at(&beside_legacy, "x");
    let at_home = home.root().join("seal.key.aa.tmp");
    put_at(&at_home, "x");
    let too_deep = home.root().join("keys/p-1/sub/seal.key.aa.tmp");
    put_at(&too_deep, "x");
    let loose = home.root().join("keys/seal.key.aa.tmp");
    put_at(&loose, "x");
    assert_eq!(sweep_orphan_temps(&*host(), home.root()), 0);
    for path in [&beside_legacy, &at_home, &too_deep, &loose] {
        assert!(exists(path), "{} was removed", path.display());
    }
}

/// The sweep never follows a linked project directory and never removes a temp that is itself
/// a link.
#[test]
fn the_sweep_follows_no_link() {
    let home = home();
    let elsewhere = Rooted::temp().unwrap();
    let outside = elsewhere.root().join("seal.key.aa.tmp");
    put_at(&outside, "x");
    let target = elsewhere.root().join("target");
    put_at(&target, "x");
    host()
        .create_dir_all(&home.root().join("keys"), os::Mode::from_bits(0o700))
        .unwrap();
    host()
        .symlink_dir(elsewhere.root(), &home.root().join("keys/p-1"))
        .unwrap();
    let dir = home.root().join("keys/p-2");
    host()
        .create_dir_all(&dir, os::Mode::from_bits(0o700))
        .unwrap();
    let link = dir.join("seal.key.bb.tmp");
    host().symlink_dir(&target, &link).unwrap();
    assert_eq!(sweep_orphan_temps(&*host(), home.root()), 0);
    assert!(exists(&outside), "a linked directory was entered");
    assert!(exists(&link), "a linked temp was removed");
    assert!(exists(&target));
}

/// A keys directory that is itself a symlink is not entered, so nothing outside it is
/// removed.
#[test]
fn the_sweep_through_a_linked_keys_directory_removes_nothing() {
    let home = home();
    let elsewhere = Rooted::temp().unwrap();
    let outside = elsewhere.root().join("p-1/seal.key.aa.tmp");
    put_at(&outside, "x");
    host()
        .symlink_dir(elsewhere.root(), &home.root().join("keys"))
        .unwrap();
    assert_eq!(sweep_orphan_temps(&*host(), home.root()), 0);
    assert!(exists(&outside));
}

/// The sweep with no keys directory removes nothing and reports zero.
#[test]
fn the_sweep_with_no_keys_directory_is_zero() {
    let home = home();
    assert_eq!(sweep_orphan_temps(&*host(), home.root()), 0);
}
