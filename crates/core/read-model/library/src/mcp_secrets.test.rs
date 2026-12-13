//! An MCP server's secrets, split from its file (D-secrets): the committed
//! file keeps references, the values are the overlay's.

use std::collections::BTreeMap;

use angzarr_yaml::Value;

use super::{current, overlay_text, parse_overlay, resolve, split_for_write, McpFileV0, REFERENCE};

/// A server as every library wrote it before the split: its secret values inline.
const OLD: &str = "url: https://docs.example/mcp\nheaders:\n  Authorization: Bearer SECRET-HEADER-VALUE\n  X-Plain: yes\ntags:\n  - docs\nnotes: the docs server\n";

const OLD_ENV: &str =
    "command: npx\nargs:\n  - -y\n  - server\nenv:\n  API_KEY: SECRET-ENV-VALUE\n";

fn parsed(text: &str) -> Value {
    angzarr_yaml::parse(text).expect("it parses")
}

/// The old shape is read through the registry: its header's values become references and its
/// secrets the overlay's, and the step says it ran.
#[test]
fn the_old_inline_shape_is_read_as_references_and_an_overlay() {
    let upcast = super::registry()
        .migrate_from(McpFileV0(OLD.to_string()), tidemark::UNSTAMPED)
        .expect("the old shape reads");
    assert!(upcast.migrated(), "the step ran");
    let read = upcast.object;
    assert!(!read.file.contains("SECRET-HEADER-VALUE"), "{}", read.file);
    assert!(
        read.file.contains("${secret:headers.Authorization}"),
        "{}",
        read.file
    );
    assert_eq!(
        read.overlay
            .get("headers.Authorization")
            .map(String::as_str),
        Some("Bearer SECRET-HEADER-VALUE")
    );
}

/// Everything that is not a secret value stays as it was, in its order.
#[test]
fn what_is_not_a_secret_value_is_kept() {
    let read = current(OLD);
    let kept = parsed(&read.file);
    let was = parsed(OLD);
    for key in ["url", "tags", "notes"] {
        assert_eq!(kept.get(key), was.get(key), "{key}");
    }
    let names: Vec<&str> = match &kept {
        Value::Map(entries) => entries.iter().map(|(k, _)| k.as_str()).collect(),
        other => panic!("a mapping: {other:?}"),
    };
    assert_eq!(names, ["url", "headers", "tags", "notes"]);
    // Both maps' values are secret: a header's and an environment variable's.
    assert!(read.overlay.contains_key("headers.X-Plain"));
    let env = current(OLD_ENV);
    assert_eq!(
        env.overlay.get("env.API_KEY").map(String::as_str),
        Some("SECRET-ENV-VALUE")
    );
}

/// Resolving the split file with its overlay gives the server it was.
#[test]
fn a_split_file_resolves_to_the_server_it_was() {
    for old in [OLD, OLD_ENV] {
        let read = current(old);
        let resolved = resolve(&read.file, &read.overlay);
        assert_eq!(parsed(&resolved), parsed(old), "{old}");
    }
}

/// A file with nothing to split is handed back byte for byte, and splitting is idempotent.
#[test]
fn a_file_with_no_secret_values_is_unchanged_and_a_split_file_splits_to_itself() {
    let plain = "command: ctxloom\nargs:\n  - mcp\n  - serve\n";
    let read = current(plain);
    assert_eq!(read.file, plain);
    assert!(read.overlay.is_empty());
    let once = current(OLD);
    let twice = current(&once.file);
    assert_eq!(twice.file, once.file);
    assert!(twice.overlay.is_empty(), "nothing left to take out");
}

/// A reference with no value in the overlay is left as written: a missing secret is seen, not
/// silently empty.
#[test]
fn a_reference_with_no_value_is_left_as_written() {
    let read = current(OLD);
    let resolved = resolve(&read.file, &BTreeMap::new());
    assert!(resolved.contains(REFERENCE), "{resolved}");
}

/// The overlay is a YAML file of the two maps, and reads back to the names it was written from.
#[test]
fn the_overlay_text_reads_back_to_its_names() {
    let mut overlay = BTreeMap::new();
    overlay.insert("headers.Authorization".to_string(), "Bearer x".to_string());
    overlay.insert("env.API_KEY".to_string(), "k".to_string());
    let text = overlay_text(&overlay);
    assert_eq!(parse_overlay(&text), overlay);
    assert!(text.contains("headers:"), "{text}");
}

/// A file that does not parse has nothing to split and is handed back as it was.
#[test]
fn a_file_that_does_not_parse_is_handed_back() {
    let broken = "headers: [unclosed\n";
    let read = current(broken);
    assert_eq!(read.file, broken);
    assert!(read.overlay.is_empty());
}

/// A server written with literal values is split as the migration splits it: the file keeps
/// references, the overlay (merged over what it held) the values, and only the overlay's entries
/// the file still names are kept.
#[test]
fn a_write_splits_its_values_into_the_overlay_and_prunes_what_is_no_longer_named() {
    let held = BTreeMap::from([
        ("headers.Authorization".to_string(), "OLD-TOKEN".to_string()),
        ("env.GONE".to_string(), "STALE".to_string()),
    ]);
    let (file, overlay) = split_for_write(OLD, &held);
    assert!(!file.contains("SECRET-HEADER-VALUE"), "{file}");
    assert!(file.contains("${secret:headers.Authorization}"), "{file}");
    assert_eq!(
        overlay["headers.Authorization"], "Bearer SECRET-HEADER-VALUE",
        "the new value wins"
    );
    assert!(
        !overlay.contains_key("env.GONE"),
        "a value no reference names is dropped"
    );
}

/// A file that is references already (an edit that left a value alone) keeps its overlay's values.
#[test]
fn a_write_of_references_keeps_the_overlays_values() {
    let file = "url: https://h/x\nheaders:\n  A: ${secret:headers.A}\n";
    let held = BTreeMap::from([("headers.A".to_string(), "V".to_string())]);
    let (written, overlay) = split_for_write(file, &held);
    assert_eq!(written, file);
    assert_eq!(overlay, held);
}
