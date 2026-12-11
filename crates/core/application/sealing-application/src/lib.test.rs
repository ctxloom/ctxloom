use std::any::Any;
use std::sync::{Arc, Mutex};

use run_ports::{
    KeyInfo, KeySet, KeysSeen, ProjectEvidence, ProjectFacts, ProjectSecrets, Sealer, Sealing,
    SealingError,
};

use super::ProjectSealing;

fn info(id: &str) -> KeyInfo {
    KeyInfo {
        id: id.to_string(),
        fingerprint: format!("fp-{id}"),
    }
}

/// One registered project, `demo`, and `nameless`, whose row holds no id.
struct Facts;

impl ProjectFacts for Facts {
    fn evidence(&self, project: &str) -> Option<ProjectEvidence> {
        match project {
            "demo" => Some(ProjectEvidence {
                project_id: "p-demo".to_string(),
            }),
            "nameless" => Some(ProjectEvidence {
                project_id: String::new(),
            }),
            _ => None,
        }
    }
}

/// The same key set every time it is asked, as the root's cache gives it.
struct Secrets(KeySet);

impl ProjectSecrets for Secrets {
    fn key_set(&self, _: &str, _: &ProjectEvidence) -> Result<KeySet, SealingError> {
        Ok(self.0.clone())
    }
}

/// Seals by tagging with the set's current id; opens what carries a held id.
struct Tagging;

impl Sealer for Tagging {
    fn seal(&self, keys: &KeySet, field: &str, plain: &[u8]) -> Result<Vec<u8>, SealingError> {
        let mut out = format!("{}|{field}|", keys.current().id).into_bytes();
        out.extend_from_slice(plain);
        Ok(out)
    }

    fn open(&self, keys: &KeySet, field: &str, sealed: &[u8]) -> Result<Vec<u8>, SealingError> {
        let text = String::from_utf8_lossy(sealed).into_owned();
        let mut parts = text.splitn(3, '|');
        let (id, tagged, rest) = (
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
        );
        let held = keys.current().id == id || keys.earlier().iter().any(|k| k.id == id);
        match (held, tagged == field) {
            (false, _) => Err(SealingError::UnknownKey {
                project: String::new(),
                key_id: id.to_string(),
            }),
            (true, false) => Err(SealingError::Open {
                field: field.to_string(),
                ext_err_txt: "another field".to_string(),
            }),
            (true, true) => Ok(rest.as_bytes().to_vec()),
        }
    }
}

#[derive(Default)]
struct Told(Mutex<Vec<(String, String)>>);

impl KeysSeen for Told {
    fn seen(&self, project: &str, keys: &KeySet) {
        self.0
            .lock()
            .unwrap()
            .push((project.to_string(), keys.current().id.clone()));
    }
}

fn set(id: &str, earlier: &[&str]) -> KeySet {
    let material: Arc<dyn Any + Send + Sync> = Arc::new(());
    KeySet::new(
        info(id),
        earlier.iter().map(|e| info(e)).collect(),
        material,
    )
}

fn sealing(keys: KeySet) -> (ProjectSealing, Arc<Told>) {
    let told = Arc::new(Told::default());
    (
        ProjectSealing::new(
            Arc::new(Facts),
            Arc::new(Secrets(keys)),
            Arc::new(Tagging),
            Arc::clone(&told) as Arc<dyn KeysSeen>,
        ),
        told,
    )
}

/// A registered project's secret is sealed and opened again with that project's keys, recovering
/// the original value.
#[test]
fn a_projects_secret_is_sealed_and_opened_with_its_keys() {
    let (sealing, _) = sealing(set("k-1", &[]));
    let sealed = sealing.seal("demo", "TOKEN", b"sk-secret").unwrap();
    assert_eq!(
        sealing.open("demo", "TOKEN", &sealed).unwrap(),
        b"sk-secret"
    );
}

/// The project's key ids are reported once however many values are sealed, so the observer is not
/// told per value.
#[test]
fn the_keys_ids_are_told_once_however_many_values_are_sealed() {
    let (sealing, told) = sealing(set("k-1", &[]));
    for field in ["A", "B", "C"] {
        sealing.seal("demo", field, b"v").unwrap();
    }
    assert_eq!(
        *told.0.lock().unwrap(),
        [("demo".to_string(), "k-1".to_string())]
    );
}

/// Sealing for a project the daemon does not know fails as unregistered and reports no key.
#[test]
fn a_project_the_daemon_does_not_know_is_unregistered() {
    let (sealing, told) = sealing(set("k-1", &[]));
    assert!(matches!(
        sealing.seal("stranger", "A", b"v"),
        Err(SealingError::Unregistered { ref project }) if project == "stranger"
    ));
    assert!(told.0.lock().unwrap().is_empty(), "nothing told of no key");
}

/// A project whose row holds no id has no key, so sealing fails as unregistered and the secrets
/// port is never asked.
#[test]
fn a_project_with_no_id_is_unregistered() {
    let (sealing, told) = sealing(set("k-1", &[]));
    assert!(matches!(
        sealing.seal("nameless", "A", b"v"),
        Err(SealingError::Unregistered { ref project }) if project == "nameless"
    ));
    assert!(told.0.lock().unwrap().is_empty());
}

/// A value sealed to a key the project no longer holds fails naming the key and project, and opens
/// again once the key is among the earlier keys.
#[test]
fn a_value_sealed_to_a_lost_key_names_the_key_and_the_project() {
    let (old, _) = sealing(set("k-old", &[]));
    let sealed = old.seal("demo", "A", b"v").unwrap();
    let (now, _) = sealing(set("k-new", &[]));
    assert_eq!(
        now.open("demo", "A", &sealed).unwrap_err(),
        SealingError::UnknownKey {
            project: "demo".to_string(),
            key_id: "k-old".to_string()
        }
    );
    let (rotated, _) = sealing(set("k-new", &["k-old"]));
    assert_eq!(rotated.open("demo", "A", &sealed).unwrap(), b"v");
}
