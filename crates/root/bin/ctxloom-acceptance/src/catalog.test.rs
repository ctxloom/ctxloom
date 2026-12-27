//! The catalog test (CLAUDE.md, "Errors are localizable"): every diagnostic
//! code is prefixed with its crate's name, has an en-US message in that
//! crate's `locales/en-US/*.ftl`, and the message uses exactly the
//! diagnostic's args.
//!
//! Taskloom's form of this test calls each crate's `diagnostic_samples()`
//! and the binary's `catalog()`. S0 has not added the pins that give those
//! types (coded-diagnostic, presentation), so this reads the same
//! facts from outside: the binary's `test diagnostics` (every sample, as the
//! envelope the binary renders from its catalog), `cargo metadata` for the
//! crates, and their catalogs' text.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;

use super::run;
use crate::tests::files;

/// A crate of the dependency graph: its name and its directory.
struct Package {
    name: String,
    dir: PathBuf,
}

fn packages() -> Vec<Package> {
    let meta: Value = super::cargo_metadata();
    meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| Package {
            name: p["name"].as_str().expect("a name").to_string(),
            dir: PathBuf::from(p["manifest_path"].as_str().expect("a path"))
                .parent()
                .expect("a directory")
                .to_path_buf(),
        })
        .collect()
}

/// The crate `code` is prefixed with: the longest crate name `<name>-` begins it.
fn owner<'a>(code: &str, packages: &'a [Package]) -> Option<&'a Package> {
    packages
        .iter()
        .filter(|p| code.starts_with(&format!("{}-", p.name)))
        .max_by_key(|p| p.name.len())
}

/// The crates whose catalog holds the messages of codes that begin with another crate's name: the
/// holder, then that name. `engine-ports` was written inside `run-ports`, so its codes begin
/// `run-ports-` (a code is stable, catalogs and clients spell it) and its messages lie in its own
/// catalog.
const HELD_FOR: [(&str, &str); 1] = [("engine-ports", "run-ports")];

/// The directories whose en-US catalogs may hold the message of a code `owner`'s name begins: its
/// own, and each holder's that [`HELD_FOR`] names for it.
fn catalog_dirs(owner: &Package, packages: &[Package]) -> Vec<PathBuf> {
    let held = HELD_FOR
        .iter()
        .filter(|(_, name)| *name == owner.name)
        .filter_map(|(holder, _)| packages.iter().find(|p| p.name == *holder));
    std::iter::once(owner)
        .chain(held)
        .map(|p| p.dir.join("locales/en-US"))
        .collect()
}

/// The `$variables` of `code`'s message in the en-US catalogs of `dirs`, the code beginning with
/// `name`: the message's own lines, up to the next message. None when no catalog has it.
/// A crate whose build prefixes its catalog with its name (rust-support's, as
/// taskloom's) writes the id without that prefix.
fn message_vars(dirs: &[PathBuf], name: &str, code: &str) -> Option<BTreeSet<String>> {
    let bare = code.strip_prefix(&format!("{name}-"));
    let wanted: Vec<&str> = std::iter::once(code).chain(bare).collect();
    let catalogs = dirs.iter().flat_map(files::children);
    for entry in catalogs {
        if entry.extension().is_none_or(|e| e != "ftl") {
            continue;
        }
        let text = files::read(&entry).ok()?;
        let Some((id, mut used)) = wanted
            .iter()
            .find_map(|id| block(&text, id).map(|b| (*id, vars(&b))))
        else {
            continue;
        };
        // A code's `-fix` is rendered with the same args as its message, so
        // the args are exactly what the two use between them.
        if let Some(fix) = block(&text, &format!("{id}-fix")) {
            used.extend(vars(&fix));
        }
        return Some(used);
    }
    None
}

/// The message `id` of a catalog's `text`: its first line and the indented
/// lines that continue it.
fn block(text: &str, id: &str) -> Option<String> {
    let mut lines = text
        .lines()
        .skip_while(|l| !l.starts_with(&format!("{id} =")));
    let first = lines.next()?;
    let rest = lines.take_while(|l| l.starts_with(' ') || l.is_empty());
    Some(
        std::iter::once(first)
            .chain(rest)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// The names after each `$` in `text`.
fn vars(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        let name: String = rest[at + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if !name.is_empty() {
            found.insert(name);
        }
        rest = &rest[at + 1..];
    }
    found
}

fn diagnostics() -> Vec<Value> {
    let ran = run(&["test", "diagnostics"]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    let all = ran.json();
    let all: Vec<Value> = all
        .as_array()
        .expect("an array of lines")
        .iter()
        .map(|line| {
            serde_json::json!({
                "code": line["code"],
                "message": line["message"],
                "args": line["ext"]["args"],
            })
        })
        .collect();
    assert!(!all.is_empty(), "the binary reports no diagnostic at all");
    all
}

/// Every diagnostic the binary reports has a code prefixed with the name of a crate in the graph.
#[test]
fn test_every_diagnostic_code_is_prefixed_with_its_crate_s_name() {
    let packages = packages();
    let unprefixed: Vec<String> = diagnostics()
        .iter()
        .map(|d| d["code"].as_str().expect("a code").to_string())
        .filter(|code| owner(code, &packages).is_none())
        .collect();
    assert!(unprefixed.is_empty(), "no crate owns: {unprefixed:#?}");
}

/// Every diagnostic's en-US message and fix use exactly the args the diagnostic carries, no more and no fewer.
#[test]
fn test_every_en_us_message_uses_exactly_its_args() {
    let packages = packages();
    let mut wrong = Vec::new();
    for d in diagnostics() {
        let code = d["code"].as_str().expect("a code");
        let args: BTreeSet<String> = d["args"]
            .as_object()
            .unwrap_or_else(|| panic!("{code}: args is not an object"))
            .keys()
            .cloned()
            .collect();
        let used = owner(code, &packages)
            .and_then(|p| message_vars(&catalog_dirs(p, &packages), &p.name, code));
        if used.as_ref() != Some(&args) {
            wrong.push(format!("{code}: args {args:?}, message uses {used:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Every diagnostic renders a real message from the catalog, not its code and not an unfilled placeable.
#[test]
fn test_every_diagnostic_renders_from_the_catalog_not_its_key() {
    for d in diagnostics() {
        let code = d["code"].as_str().expect("a code");
        let message = d["message"].as_str().expect("a message");
        assert!(
            !message.is_empty() && message != code,
            "{code}: {message:?}"
        );
        assert!(
            !message.contains('$') && unfilled_placeable(message).is_none(),
            "{code}: an unfilled placeable in {message:?}"
        );
    }
}

/// The first placeable Fluent left unfilled in `message`, if any, in the form fluent-bundle
/// renders it: `{` then the missing variable (`$name`), message (`id`, `id.attribute`), term
/// (`-term`) or function (`NAME()`), then `}`. A brace that opens anything else, a JSON object
/// an arg carried say, is a literal and is not one.
fn unfilled_placeable(message: &str) -> Option<&str> {
    let mut rest = message;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        if let Some(close) = after.find('}') {
            if is_unfilled_reference(&after[..close]) {
                return Some(&rest[open..open + close + 2]);
            }
        }
        rest = after;
    }
    None
}

/// Whether `inside`, what a pair of braces holds, is what fluent-bundle writes for a missing
/// reference.
fn is_unfilled_reference(inside: &str) -> bool {
    let name = |text: &str| {
        let mut chars = text.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let reference = |text: &str| text.split('.').all(name);
    match inside {
        text if text.ends_with("()") => name(&text[..text.len() - 2]),
        text if text.starts_with('$') => name(&text[1..]),
        text if text.starts_with('-') => reference(&text[1..]),
        text => reference(text),
    }
}

/// What fluent-bundle writes for each kind of missing reference is flagged, and a literal brace
/// (a JSON object an arg carried, as the store transfer's stream key is) is not.
#[test]
fn test_an_unfilled_placeable_is_told_from_a_literal_brace() {
    for unfilled in [
        "the stream {$stream} is",
        "see {message-id} for",
        "see {message-id.attribute} for",
        "the {-term} is",
        "the {NUMBER()} is",
        r#"a literal {"a":1} then {$gone}"#,
    ] {
        assert!(unfilled_placeable(unfilled).is_some(), "{unfilled:?}");
    }
    for literal in [
        r#"the records of stream {"aggregate":"tasks"} are not"#,
        "a set {a, b} and {} and { spaced }",
        "an object {a: 1} and {x.y: 2}",
        "an unclosed { brace",
        "no braces at all",
    ] {
        assert_eq!(unfilled_placeable(literal), None, "{literal:?}");
    }
}

/// The codes of refusals the binary really raises are among its sampled diagnostics.
#[test]
fn test_the_codes_the_binary_raises_are_among_its_diagnostics() {
    let known: BTreeSet<String> = diagnostics()
        .iter()
        .map(|d| d["code"].as_str().expect("a code").to_string())
        .collect();
    for args in [
        &["--format", "json", "test", "refuse"][..],
        &["--format", "json", "frobnicate"],
        &["--format", "json", "version", "--format", "yaml"],
    ] {
        let ran = run(args);
        let code = ran.envelope()["code"].as_str().expect("a code").to_string();
        assert!(known.contains(&code), "{args:?}: {code} has no sample");
    }
}

/// The binary's diagnostic samples cover exactly the listed crates, so a crate left out of the samples is caught.
#[test]
fn test_the_binary_reports_the_diagnostics_of_every_crate_composed_in() {
    let packages = packages();
    let owners: BTreeSet<String> = diagnostics()
        .iter()
        .filter_map(|d| owner(d["code"].as_str()?, &packages).map(|p| p.name.clone()))
        .collect();
    // A crate with diagnostics joins the binary's samples (CLAUDE.md), and
    // this list: a crate left out of `diagnostic_samples()` is missed here.
    // "angzarr-ports" is the store's own error the opener carries
    // (`OpenError::Store`), sampled with the opener's. "angzarr-store-transfer"
    // is the store carry's transfer (the export and the import of a store's
    // rows), sampled with the store adapter's. "ctxloom" is the binary's own (an
    // unusable version stamp).
    let composed = [
        "angzarr-ports",
        "angzarr-store-transfer",
        "auth-application",
        "bearer-token",
        "cache-files",
        "config-files",
        "container-application",
        "container-cli",
        "container-runtime",
        "content-fs",
        "ctxloom",
        "ctxloom-cli",
        "ctxloom-compose",
        "ctxloom-daemon",
        "ctxloom-policies",
        "ctxloom-store-sqlite",
        "ctxloom-wiring",
        "daemon-api",
        "daemon-api-client",
        "daemon-api-contract",
        "daemon-ports",
        "deps",
        "deps-application",
        "deps-files",
        "duration-text",
        "editor-process",
        "engine-claude",
        "engine-opencode",
        "forge-github",
        "held-projection",
        "hook-cli",
        "isolation-application",
        "isolation-axes",
        "isolation-ports",
        "key-cli",
        "library",
        "library-api",
        "library-application",
        "library-station",
        "library-tree",
        "mcp-server",
        "project-dir",
        "projection-ports",
        "projects",
        "reclaim-application",
        "remote-git",
        "run-application",
        "run-cli",
        "run-control",
        "run-launcher",
        "scheduler",
        "scheduler-loop",
        "scope-systemd",
        "session-cli",
        "session-files",
        "sessions",
        "sessions-application",
        "setup-application",
        "setup-cli",
        "sqlite-store-opener",
        "station-cli",
        "surface-ports",
        "tasks-ports",
        "worktree-git",
    ];
    assert_eq!(
        owners.iter().map(String::as_str).collect::<Vec<_>>(),
        composed
    );
}

/// A catalog directory holding `text`, under a temporary root.
fn catalog_with(text: &str) -> (file_system::Rooted, PathBuf) {
    let root = files::root();
    let dir = root.root().join("locales/en-US");
    files::mkdirs(&dir);
    files::put(dir.join("messages.ftl"), text);
    (root, dir)
}

/// A message is found in the catalog of the crate whose name the code begins, with its fix's args.
#[test]
fn test_a_message_is_found_with_the_args_of_it_and_its_fix() {
    let (_root, dir) = catalog_with("a-b-c = x { $one }\na-b-c-fix = y { $two }\n");
    let found = message_vars(&[dir], "a-b", "a-b-c");
    assert_eq!(
        found,
        Some(BTreeSet::from(["one".to_string(), "two".to_string()]))
    );
}

/// A message that no catalog holds is not found, whichever crates hold messages for the name.
#[test]
fn test_a_missing_message_is_not_found() {
    let (_root, dir) = catalog_with("a-b-c = x\n");
    let (_other, held) = catalog_with("a-b-d = x\n");
    assert_eq!(message_vars(&[dir, held], "a-b", "a-b-gone"), None);
}

/// A message in the catalog of a holder is found for the name it holds, and one that lies in a
/// crate that holds nothing for that name is not.
#[test]
fn test_a_message_in_a_holders_catalog_is_found_and_in_a_stranger_s_is_not() {
    let (_root, held) = catalog_with("a-b-c = x { $one }\n");
    let package = |name: &str, dir: PathBuf| Package {
        name: name.to_string(),
        dir,
    };
    let packages = [
        package("run-ports", PathBuf::from("/nowhere")),
        package(
            "engine-ports",
            held.parent().unwrap().parent().unwrap().into(),
        ),
        package("stranger", PathBuf::from("/elsewhere")),
    ];
    let dirs = catalog_dirs(&packages[0], &packages);
    assert_eq!(dirs.len(), 2);
    assert!(dirs.contains(&held));
    assert_eq!(catalog_dirs(&packages[2], &packages).len(), 1);
}

/// What [`HELD_FOR`] says is true of the real catalogs: every message a holder's catalog has begins with the name it holds
/// for, and the name's own crate has none of the holder's messages left (a message in both would be said twice).
#[test]
fn test_a_holders_catalog_holds_only_messages_of_the_name_it_holds_for() {
    let packages = packages();
    let ids = |name: &str| -> BTreeSet<String> {
        let package = packages.iter().find(|p| p.name == name).expect(name);
        files::children(package.dir.join("locales/en-US"))
            .iter()
            .filter_map(|f| files::read(f).ok())
            .flat_map(|text| {
                text.lines()
                    .filter_map(|l| l.split_once(" =").map(|(id, _)| id.to_string()))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    for (holder, name) in HELD_FOR {
        let held = ids(holder);
        assert!(!held.is_empty(), "{holder} holds no message");
        let strangers: Vec<&String> = held
            .iter()
            .filter(|id| !id.starts_with(&format!("{name}-")))
            .collect();
        assert!(strangers.is_empty(), "{holder}: {strangers:?}");
        let theirs = ids(name);
        let twice: Vec<&String> = held.intersection(&theirs).collect();
        assert!(twice.is_empty(), "said by {holder} and {name}: {twice:?}");
    }
}
