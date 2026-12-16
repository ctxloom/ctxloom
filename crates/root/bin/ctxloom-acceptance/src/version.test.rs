//! `version.feature`: `version --format json` is `{name, version,
//! lock_protocol}`, and every spelling of version agrees. The version is the
//! build's stamp (build.rs): its version is asserted, never a
//! literal, since a dirty tree's stamp carries its build's time.

use super::Env;
use crate::tests::files;

/// `version` is the stamp of the version Cargo.toml (and VERSION) say. Its
/// shape is not asserted here: the binary refuses to run without a whole
/// stamp (`unstamped::checked`, held by the binary's own tests), so a binary
/// that answered has one.
fn assert_stamped(version: &str) {
    // A tagged release is the version alone; every other build adds its hash.
    let release = format!("v{}", env!("CARGO_PKG_VERSION"));
    assert!(
        version == release || version.starts_with(&format!("{release}-")),
        "{version:?} is not {release}[-...]"
    );
}

/// What ctxloom's lock reaper requires of a running binary, at least.
const LOCK_PROTOCOL_FLOOR: u64 = 2;

/// `version --format json` is exactly the name, a whole stamp and a lock protocol at or above the floor, and the probe writes nothing under the home.
#[test]
fn test_version_in_json_is_name_version_and_lock_protocol() {
    let env = Env::new();
    let ran = env.run(&["version", "--format", "json"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    let doc = ran.json();
    let object = doc.as_object().expect("an object");
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, ["lock_protocol", "name", "version"], "{doc}");
    assert_eq!(doc["name"], "ctxloom");
    assert_stamped(doc["version"].as_str().expect("a string"));
    let protocol = doc["lock_protocol"].as_u64().expect("an integer");
    assert!(protocol >= LOCK_PROTOCOL_FLOOR, "{doc}");
    assert_eq!(ran.stderr, "");
    let written = files::fs().read_dir(env.home()).unwrap();
    assert!(written.is_empty(), "the probe writes nothing: {written:?}");
}

/// `--version` (cobra's line, which the VS Code extension reads), `version` in text and json, and bare `version` all give the same stamp.
#[test]
fn test_every_spelling_of_version_agrees() {
    let env = Env::new();

    // The VS Code extension's probe: Go's cobra line.
    let flag = env.run(&["--version"]);
    assert_eq!(flag.code, 0, "{}", flag.said());
    let version = flag
        .stdout
        .strip_prefix("ctxloom version ")
        .and_then(|rest| rest.strip_suffix('\n'))
        .unwrap_or_else(|| panic!("not cobra's line: {:?}", flag.stdout))
        .to_string();
    assert_stamped(&version);
    assert_eq!(flag.stderr, "");

    let text = env.run(&["version", "--format", "text"]);
    assert_eq!(text.code, 0, "{}", text.said());
    assert_eq!(text.stdout, format!("{version}\n"));

    let json = env.run(&["version", "--format", "json"]);
    assert_eq!(json.code, 0, "{}", json.said());
    assert_eq!(json.json()["version"], version);

    // Off a terminal the format is json: bare `version` is the same document.
    let bare = env.run(&["version"]);
    assert_eq!(bare.code, 0, "{}", bare.said());
    assert_eq!(bare.json(), json.json());
}

/// `-v` and `--verbose` are not flags: each is a usage refusal.
#[test]
fn test_v_is_no_flag() {
    let env = Env::new();
    for flag in ["-v", "--verbose"] {
        let ran = env.run(&[flag, "version", "--format", "json"]);
        assert_eq!(ran.code, 48, "{flag}: {}", ran.said());
        assert_eq!(ran.stderr, "", "{flag}");
    }
}
