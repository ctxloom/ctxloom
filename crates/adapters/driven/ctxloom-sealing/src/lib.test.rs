use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms, Rooted};
use run_ports::{KeySet, ProjectEvidence, ProjectSecrets, Sealer, SealingError};

use super::{stored_key_path, AngzarrSealer, StoredSecrets};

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

/// Writes `text` as the stored key of project `p-1` under `home`.
fn store_key(home: &Path, text: &str) {
    let path = stored_key_path(home, "p-1");
    host()
        .create_dir_all(path.parent().unwrap(), os::Mode::from_bits(0o700))
        .unwrap();
    host()
        .write_atomic(
            &path,
            text.as_bytes(),
            Perms::Exact(os::Mode::from_bits(0o600)),
        )
        .unwrap();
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
    let key_file = home.root().join("projects/p-1/seal.key");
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
        .metadata(&home.root().join("projects/p-1/seal.key"))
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
        .read_dir(&home.root().join("projects/p-1"))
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
