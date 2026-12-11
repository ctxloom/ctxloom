//! `util config-write` over in-memory files (cli/util.feature).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use surface_ports::{ForeignFiles, SurfaceError};

use crate::fakes::{world, CONFIG};
use crate::{Setup, SetupError};

#[derive(Default)]
struct Files {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    records: Mutex<BTreeMap<String, String>>,
    /// A disk that loses what it is given: every write leaves `{}`.
    lossy: std::sync::atomic::AtomicBool,
}

impl ForeignFiles for Files {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, SurfaceError> {
        Ok(self.files.lock().unwrap().get(path).cloned())
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), SurfaceError> {
        let bytes = if self.lossy.load(std::sync::atomic::Ordering::SeqCst) {
            b"{}".as_slice()
        } else {
            bytes
        };
        self.files
            .lock()
            .unwrap()
            .insert(path.into(), bytes.to_vec());
        Ok(())
    }
    fn record(&self, path: &str) -> Result<Option<String>, SurfaceError> {
        Ok(self.records.lock().unwrap().get(path).cloned())
    }
    fn write_record(&self, path: &str, text: &str) -> Result<String, SurfaceError> {
        self.records
            .lock()
            .unwrap()
            .insert(path.into(), text.into());
        Ok(format!("records/{path}"))
    }
}

fn setup(files: &Arc<Files>) -> Setup {
    world(CONFIG).setup.with_foreign(files.clone())
}

const VENDOR: &str = r#"{"$schema": "https://example.com/v.json", "servers": {"vendor-owned": {"command": "vendor-server", "args": ["--serve"], "env": {"VENDOR_TOKEN": "keep-me-verbatim"}}}}"#;
const F: &str = "/work/vendor-tool.json";

fn patch(command: &str) -> String {
    format!(r#"{{"servers": {{"ctxloom": {{"command": "{command}", "args": ["mcp", "serve"]}}}}}}"#)
}

fn text(files: &Files) -> String {
    String::from_utf8(files.files.lock().unwrap().get(F).cloned().unwrap()).unwrap()
}

/// Repeated config writes keep replacing ctxloom's own entry, never appending to its arrays, while
/// every key the vendor owns survives verbatim.
#[test]
fn test_a_third_write_replaces_ctxloom_entry_and_keeps_the_vendors() {
    let files = Arc::new(Files::default());
    files.write(F, VENDOR.as_bytes()).unwrap();
    let setup = setup(&files);
    for command in ["/first/ctxloom", "/second/ctxloom", "/third/ctxloom"] {
        let done = setup.config_write(F, &patch(command)).unwrap();
        assert!(done.verified && !done.created);
        assert!(text(&files).contains(command));
    }
    let held = text(&files);
    assert_eq!(held.matches("/third/ctxloom").count(), 1);
    assert!(!held.contains("/first/ctxloom") && !held.contains("/second/ctxloom"));
    for kept in [
        "https://example.com/v.json",
        "keep-me-verbatim",
        "vendor-server",
        "--serve",
    ] {
        assert!(held.contains(kept), "{held}");
    }
    // The arrays were replaced, not appended to.
    assert_eq!(held.matches("\"serve\"").count(), 1, "{held}");
}

/// The next write reverses the record of the last before applying the new patch, so a key the
/// previous write added is taken back.
#[test]
fn test_a_write_takes_back_a_key_the_last_write_added() {
    let files = Arc::new(Files::default());
    files.write(F, VENDOR.as_bytes()).unwrap();
    let setup = setup(&files);
    setup
        .config_write(
            F,
            r#"{"servers": {"ctxloom": {"command": "a", "env": {"A": "1"}}}}"#,
        )
        .unwrap();
    setup
        .config_write(F, r#"{"servers": {"ctxloom": {"command": "b"}}}"#)
        .unwrap();
    let held = text(&files);
    assert!(held.contains("\"b\"") && !held.contains("\"A\""), "{held}");
    assert!(held.contains("keep-me-verbatim"));
}

/// A vendor value a patch replaced is restored when the next write no longer touches it.
#[test]
fn test_a_replaced_vendor_value_comes_back_when_the_next_write_leaves_it() {
    let files = Arc::new(Files::default());
    files.write(F, br#"{"a": {"b": 1}, "keep": true}"#).unwrap();
    let setup = setup(&files);
    setup.config_write(F, r#"{"a": {"b": 2}}"#).unwrap();
    assert!(text(&files).contains("\"b\": 2"));
    setup.config_write(F, r#"{"c": 3}"#).unwrap();
    let held = text(&files);
    assert!(
        held.contains("\"b\": 1") && held.contains("\"c\": 3") && held.contains("keep"),
        "{held}"
    );
}

/// A missing file starts as an empty document and is created, while a file that does not parse is
/// refused and left untouched.
#[test]
fn test_a_missing_file_starts_empty_and_an_unparseable_one_is_never_overwritten() {
    let files = Arc::new(Files::default());
    let setup = setup(&files);
    let made = setup.config_write(F, r#"{"a": {"b": 1}}"#).unwrap();
    assert!(made.created);
    assert_eq!(made.merged_keys, vec!["a"]);
    assert!(made.record.starts_with("records/"));
    files.write("/work/bad.json", b"{ no").unwrap();
    let err = setup
        .config_write("/work/bad.json", r#"{"a": 1}"#)
        .unwrap_err();
    assert!(matches!(err, SetupError::ConfigWrite { .. }));
    assert_eq!(files.read("/work/bad.json").unwrap().unwrap(), b"{ no");
}

/// The path and the patch are validated before anything is read or written, so a relative,
/// expanded, non-JSON or non-object-patch request writes nothing.
#[test]
fn test_the_path_and_the_patch_are_checked_first() {
    let files = Arc::new(Files::default());
    let setup = setup(&files);
    for (file, patch) in [
        ("", r#"{"a":1}"#),
        ("rel.json", r#"{"a":1}"#),
        ("/x/~/a.json", r#"{"a":1}"#),
        ("/x/$HOME.json", r#"{"a":1}"#),
        ("/x/a.toml", r#"{"a":1}"#),
        ("/x/a", r#"{"a":1}"#),
        ("/x/a.json", ""),
        ("/x/a.json", "[1]"),
        ("/x/a.json", "{}"),
        ("/x/a.json", "nope"),
    ] {
        let err = setup.config_write(file, patch).unwrap_err();
        assert!(
            matches!(err, SetupError::ConfigWrite { .. }),
            "{file} {patch}"
        );
    }
    assert!(files.files.lock().unwrap().is_empty());
}

/// On Windows only a drive path or a share path is absolute; a rooted path without a drive or a
/// drive-relative path is refused.
#[test]
fn test_an_absolute_path_on_windows_has_a_drive_or_a_share() {
    let files = Arc::new(Files::default());
    let setup = setup(&files).with_os("windows");
    for good in [r"C:\work\a.json", "C:/work/b.json", r"\\srv\share\c.json"] {
        setup.config_write(good, r#"{"a":1}"#).unwrap();
        assert!(files.read(good).unwrap().is_some(), "{good}");
    }
    for bad in ["/work/a.json", r"\work\a.json", "C:a.json", "a.json"] {
        let err = setup.config_write(bad, r#"{"a":1}"#).unwrap_err();
        assert!(matches!(err, SetupError::ConfigWrite { .. }), "{bad}");
    }
}

/// A record ctxloom cannot read stops the write and leaves the file unchanged.
#[test]
fn test_a_record_ctxloom_cannot_read_stops_the_write() {
    let files = Arc::new(Files::default());
    files.write(F, VENDOR.as_bytes()).unwrap();
    files.write_record(F, "garbage").unwrap();
    let err = setup(&files).config_write(F, &patch("x")).unwrap_err();
    assert!(matches!(err, SetupError::ConfigWrite { .. }));
    assert_eq!(text(&files), VENDOR);
}

/// A build with no foreign-file port refuses a config write with its own error.
#[test]
fn test_a_build_without_foreign_files_says_so() {
    let err = world(CONFIG).setup.config_write(F, "{}").unwrap_err();
    assert!(matches!(err, SetupError::ConfigWrite { .. }));
}

/// A write the disk did not keep fails verification and is refused rather than reported as done.
#[test]
fn test_a_write_the_file_does_not_hold_fails_verification() {
    let files = Arc::new(Files::default());
    files.lossy.store(true, std::sync::atomic::Ordering::SeqCst);
    let err = setup(&files)
        .config_write(F, r#"{"a": {"b": 1}}"#)
        .unwrap_err();
    let SetupError::ConfigWrite { .. } = err else {
        panic!("{err:?}")
    };
    assert!(err.to_string().contains("verify"), "{err}");
}

/// A file holding only whitespace is an empty document, not a corrupt one, and is not reported as
/// created.
#[test]
fn test_a_blank_file_is_an_empty_document() {
    let files = Arc::new(Files::default());
    files.write(F, b" \n\t\n").unwrap();
    let written = setup(&files).config_write(F, r#"{"a": 1}"#).unwrap();
    assert!(!written.created);
    assert!(text(&files).contains("\"a\": 1"));
}

/// The JSON a write answers with lists the merged keys and carries no filetype field, since the
/// target is always JSON.
#[test]
fn test_a_write_answer_in_json_carries_no_filetype() {
    let files = Arc::new(Files::default());
    let written = setup(&files).config_write(F, r#"{"a": 1}"#).unwrap();
    let doc = serde_json::to_value(&written).unwrap();
    assert!(doc.get("filetype").is_none(), "{doc}");
    assert_eq!(doc["mergedKeys"], serde_json::json!(["a"]));
}
