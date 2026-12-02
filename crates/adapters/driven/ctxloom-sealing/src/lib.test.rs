use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms, Rooted};
use run_ports::{KeySet, ProjectEvidence, ProjectSecrets, Sealer, SealingError};

use super::{legacy_key_path, stored_key_digest, stored_key_path, AngzarrSealer, StoredSecrets};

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

#[test]
fn a_secret_sealed_opens_with_the_same_set_and_is_not_the_secret() {
    let set = keys(KEY);
    let sealed = AngzarrSealer
        .seal(&set, "ANTHROPIC_API_KEY", b"sk-ant-secret")
        .unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("sk-ant-secret"));
    assert_eq!(
        AngzarrSealer
            .open(&set, "ANTHROPIC_API_KEY", &sealed)
            .unwrap(),
        b"sk-ant-secret"
    );
}

#[test]
fn a_sealed_value_opens_for_its_own_field_alone() {
    let set = keys(KEY);
    let sealed = AngzarrSealer.seal(&set, "A", b"v").unwrap();
    assert!(matches!(
        AngzarrSealer.open(&set, "B", &sealed),
        Err(SealingError::Open { .. })
    ));
}

#[test]
fn sealing_twice_gives_two_values() {
    let set = keys(KEY);
    assert_ne!(
        AngzarrSealer.seal(&set, "A", b"v").unwrap(),
        AngzarrSealer.seal(&set, "A", b"v").unwrap()
    );
}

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

#[test]
fn a_key_set_names_its_keys_by_id_and_fingerprint_and_debug_shows_no_key() {
    let set = keys(KEY);
    assert!(set.current().id.starts_with("k-"));
    assert_eq!(set.current().fingerprint.len(), 32);
    assert!(!format!("{set:?}").contains(KEY));
    assert!(set.announce(), "the first announcement");
    assert!(!set.clone().announce(), "told once, by any clone");
}

// Owner ruling 2026-11-27: ctxloom generates a project's key at its first
// sealing and keeps it itself.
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

// The `.env` is not a key source: a project's `.env` naming seal keys, with
// no env template anywhere, changes nothing about the key, and no key of it
// rides beside the stored one.
#[test]
fn the_canary_test_template_free() {
    let home = home();
    store_key(home.root(), KEY);
    let root = project(Some(&format!(
        "CTXLOOM_SEAL_KEY={OTHER}\nCTXLOOM_SEAL_KEY_PREVIOUS={OLD}\nexport CTXLOOM_SEAL_KEY={OTHER}\n"
    )));
    let set = StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap();
    assert!(host().exists(&root.root().join(".env")).unwrap());
    assert_eq!(
        set.current().id,
        keys(KEY).current().id,
        "the stored key stands"
    );
    assert_ne!(set.current().id, keys(OTHER).current().id);
    assert!(
        set.earlier().is_empty(),
        "no key of the .env rides beside it"
    );
    let sealed = AngzarrSealer.seal(&set, "A", b"v").unwrap();
    assert_eq!(AngzarrSealer.open(&set, "A", &sealed).unwrap(), b"v");
}

// Two first launches of one project race to ONE key: the file is moved in
// without replacing, and each reads back the one that stands.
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

// A stored key that is no key is refused naming the project and the stored
// key's path, never the value and never `.env`.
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

// The key lives in `keys/<id>/`, a directory that holds only keys: both
// directories 0700, the file 0600, nothing under `projects/`.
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

// A key at the old place is moved once; afterwards the old place is never read.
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

// F2: one identity. An empty project id has no key; two projects have two keys.
#[test]
fn a_project_with_no_id_has_no_key_and_two_projects_have_two() {
    let home = home();
    let secrets = StoredSecrets::new(host(), home.root());
    let none = ProjectEvidence {
        project_id: String::new(),
    };
    assert!(matches!(
        secrets.key_set("demo", &none),
        Err(SealingError::NoKey { .. })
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

// A directory of the key's place that is a link is not followed.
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

// A stored key readable by others is made private, not trusted as it is.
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

// With no stored key, a `.env` that names one is no help: the key is generated.
#[test]
fn a_dotenv_naming_a_key_does_not_become_the_projects_key() {
    let home = home();
    let _root = project(Some(&format!("CTXLOOM_SEAL_KEY={OTHER}\n")));
    let set = StoredSecrets::new(host(), home.root())
        .key_set("demo", &evidence())
        .unwrap();
    assert_ne!(set.current().id, keys(OTHER).current().id);
}

// F3: the memo's stamp is the key's content, so a same-length replacement differs.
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
