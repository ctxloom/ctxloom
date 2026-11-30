use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms, Rooted};
use run_ports::{KeySet, ProjectEvidence, ProjectSecrets, Sealer, SealingError};

use super::{values_of, AngzarrSealer, DotenvSecrets};

const KEY: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const OTHER: &str = "0303030303030303030303030303030303030303030303030303030303030303";
const OLD: &str = "0202020202020202020202020202020202020202020202020202020202020202";

fn host() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).unwrap())
}

/// A project root holding the `.env` `text`, if any.
fn project(text: Option<&str>) -> (Rooted, ProjectEvidence) {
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
    let evidence = ProjectEvidence {
        project_id: "p-1".to_string(),
        root: root.root().display().to_string(),
        trusted: true,
    };
    (root, evidence)
}

/// ctxloom's home, a directory of its own.
fn home() -> Rooted {
    Rooted::temp().unwrap()
}

/// The secrets of a trusted project whose `.env` holds `text`, ctxloom's home
/// a fresh one.
fn keys(text: &str) -> KeySet {
    let (_root, evidence) = project(Some(text));
    let home = home();
    DotenvSecrets::new(host(), home.root())
        .key_set("demo", &evidence)
        .unwrap()
}

#[test]
fn a_secret_sealed_opens_with_the_same_set_and_is_not_the_secret() {
    let set = keys(&format!("CTXLOOM_SEAL_KEY={KEY}\n"));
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
    let set = keys(&format!("CTXLOOM_SEAL_KEY={KEY}\n"));
    let sealed = AngzarrSealer.seal(&set, "A", b"v").unwrap();
    assert!(matches!(
        AngzarrSealer.open(&set, "B", &sealed),
        Err(SealingError::Open { .. })
    ));
}

#[test]
fn sealing_twice_gives_two_values() {
    let set = keys(&format!("CTXLOOM_SEAL_KEY={KEY}\n"));
    assert_ne!(
        AngzarrSealer.seal(&set, "A", b"v").unwrap(),
        AngzarrSealer.seal(&set, "A", b"v").unwrap()
    );
}

#[test]
fn a_value_sealed_to_a_key_the_set_lost_is_an_unknown_key_naming_its_id() {
    let old = keys(&format!("CTXLOOM_SEAL_KEY={OLD}\n"));
    let sealed = AngzarrSealer.seal(&old, "A", b"v").unwrap();
    let now = keys(&format!("CTXLOOM_SEAL_KEY={KEY}\n"));
    let Err(SealingError::UnknownKey { key_id, .. }) = AngzarrSealer.open(&now, "A", &sealed)
    else {
        panic!("an unknown key");
    };
    assert_eq!(key_id, old.current().id);
}

#[test]
fn a_rotated_key_still_opens_what_its_predecessor_sealed() {
    let old = keys(&format!("CTXLOOM_SEAL_KEY={OLD}\n"));
    let sealed = AngzarrSealer.seal(&old, "A", b"v").unwrap();
    let rotated = keys(&format!(
        "CTXLOOM_SEAL_KEY={KEY}\nCTXLOOM_SEAL_KEY_PREVIOUS={OLD}, {OTHER}\n"
    ));
    assert_eq!(
        rotated.current().id,
        keys(&format!("CTXLOOM_SEAL_KEY={KEY}")).current().id
    );
    assert_eq!(rotated.earlier().len(), 2);
    assert_eq!(AngzarrSealer.open(&rotated, "A", &sealed).unwrap(), b"v");
}

#[test]
fn a_key_set_names_its_keys_by_id_and_fingerprint_and_debug_shows_no_key() {
    let set = keys(&format!("CTXLOOM_SEAL_KEY={KEY}\n"));
    assert!(set.current().id.starts_with("k-"));
    assert_eq!(set.current().fingerprint.len(), 32);
    assert!(!format!("{set:?}").contains(KEY));
    assert!(set.announce(), "the first announcement");
    assert!(!set.clone().announce(), "told once, by any clone");
}

// Owner ruling 2026-11-27: ctxloom generates a project's key at its first
// sealing and keeps it itself, whatever the project's `.env` says or lacks.
#[test]
fn a_project_with_no_env_a_keyless_one_or_an_untrusted_one_gets_the_key_ctxloom_generated() {
    let home = home();
    let secrets = DotenvSecrets::new(host(), home.root());
    let (_none, evidence) = project(None);
    let generated = secrets.key_set("demo", &evidence).unwrap();
    let key_file = home.root().join("projects/p-1/seal.key");
    assert!(
        host().exists(&key_file).unwrap(),
        "kept in ctxloom's home under the project's id"
    );
    assert_eq!(host().read_to_string(&key_file).unwrap().trim().len(), 64);
    // the same key every time, and the repository holds none of it
    assert_eq!(
        secrets.key_set("demo", &evidence).unwrap().current().id,
        generated.current().id
    );
    assert_eq!(host().read_dir(Path::new(&evidence.root)).unwrap().len(), 0);
    let (_keyless, evidence) = project(Some("OTHER=1\n"));
    assert_eq!(
        secrets.key_set("demo", &evidence).unwrap().current().id,
        generated.current().id,
        "a keyless .env judges nothing"
    );
    // an untrusted project's `.env` is held back: its key is not used
    let (_untrusted, mut evidence) = project(Some(&format!("CTXLOOM_SEAL_KEY={KEY}")));
    evidence.trusted = false;
    let held = secrets.key_set("demo", &evidence).unwrap();
    assert_eq!(held.current().id, generated.current().id);
    assert!(held.earlier().is_empty());
}

#[test]
fn the_generated_key_is_private_to_its_owner() {
    let home = home();
    let (_root, evidence) = project(None);
    DotenvSecrets::new(host(), home.root())
        .key_set("demo", &evidence)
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

// A trusted project's own key overrides the generated one, which still opens
// what it sealed (an override set after the first launches loses nothing).
#[test]
fn a_trusted_envs_key_overrides_the_generated_one_which_still_opens_what_it_sealed() {
    let home = home();
    let secrets = DotenvSecrets::new(host(), home.root());
    let (_none, evidence) = project(None);
    let generated = secrets.key_set("demo", &evidence).unwrap();
    let sealed = AngzarrSealer.seal(&generated, "A", b"v").unwrap();
    let (_own, evidence) = project(Some(&format!("CTXLOOM_SEAL_KEY={KEY}\n")));
    let own = secrets.key_set("demo", &evidence).unwrap();
    assert_eq!(
        own.current().id,
        keys(&format!("CTXLOOM_SEAL_KEY={KEY}")).current().id
    );
    assert_ne!(own.current().id, generated.current().id);
    assert_eq!(AngzarrSealer.open(&own, "A", &sealed).unwrap(), b"v");
}

// Two first launches of one project race to ONE key: the file is moved in
// without replacing, and each reads back the one that stands.
#[test]
fn concurrent_first_sealings_make_one_key() {
    let home = Arc::new(home());
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let (_root, evidence) = project(None);
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let (home, barrier, evidence) = (home.clone(), barrier.clone(), evidence.clone());
            std::thread::spawn(move || {
                let secrets = DotenvSecrets::new(host(), home.root());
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
    let secrets = DotenvSecrets::new(host(), home.root());
    let (_root, mut evidence) = project(None);
    evidence.project_id = "../escape".to_string();
    assert!(matches!(
        secrets.key_set("demo", &evidence),
        Err(SealingError::Seal { .. })
    ));
    assert!(!host().exists(&home.root().join("escape")).unwrap());
}

#[test]
fn a_key_that_is_no_key_is_refused_naming_the_project_not_the_value() {
    for bad in ["not hex", "0101", &"zz".repeat(32)] {
        let (_root, evidence) = project(Some(&format!("CTXLOOM_SEAL_KEY={bad}\n")));
        let home = home();
        let error = DotenvSecrets::new(host(), home.root())
            .key_set("demo", &evidence)
            .unwrap_err();
        assert!(matches!(&error, SealingError::BadKey { project, .. } if project == "demo"));
        assert!(!error.to_string().contains(bad));
    }
}

#[test]
fn the_names_asked_are_read_from_plain_quoted_and_exported_lines() {
    let found = values_of(
        "# a comment\nOTHER=1\nCTXLOOM_SEAL_KEY=abc\nexport CTXLOOM_SEAL_KEY_PREVIOUS=\"d, e\"\n#CTXLOOM_X=1\nCTXLOOM_Y\n",
        &["CTXLOOM_SEAL_KEY", "CTXLOOM_SEAL_KEY_PREVIOUS", "CTXLOOM_X", "CTXLOOM_Y"],
    );
    assert_eq!(found["CTXLOOM_SEAL_KEY"], "abc");
    assert_eq!(found["CTXLOOM_SEAL_KEY_PREVIOUS"], "d, e");
    assert_eq!(found.len(), 2, "no commented line or bare name is read");
}
