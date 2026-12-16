//! `cli/library_layout.feature` (D-layout, D-secrets, R-commits): the home
//! library's directory, its migration and its repository.

use std::path::PathBuf;

use cucumber::{given, then};

use super::World;
use crate::tests::deps::git_in;
use crate::tests::files;

/// What the home's root held of its library before the layout moved.
const MOVED: [&str; 6] = [
    "config.yaml",
    "remotes.yaml",
    "lock.yaml",
    "content",
    "state",
    "cache",
];

fn data_dir(w: &World) -> PathBuf {
    w.common.project.home().join(".ctxloom")
}

fn library(w: &World) -> PathBuf {
    data_dir(w).join("library")
}

#[given("the home keeps its library files at its root, as before the library directory")]
fn old_layout(w: &mut World) {
    let (data, library) = (data_dir(w), library(w));
    for name in MOVED {
        if files::exists(library.join(name)) {
            files::rename(library.join(name), data.join(name));
        }
    }
    if files::exists(&library) {
        files::remove_tree(&library);
    }
    // A home that held nothing yet still holds its config where it was.
    if !files::exists(data.join("config.yaml")) {
        files::put(data.join("config.yaml"), "schema_version: 9\n");
    }
}

#[given("the home keeps a lock at its root, as before the library directory")]
fn old_lock(w: &mut World) {
    files::put(data_dir(w).join("lock.yaml"), "locked: {}\n");
}

#[given("the home keeps only its config at its root, as before the library directory")]
fn old_config_only(w: &mut World) {
    old_layout(w);
    let data = data_dir(w);
    for name in MOVED.iter().filter(|name| **name != "config.yaml") {
        if files::exists(data.join(name)) {
            files::remove_tree(data.join(name));
        }
    }
    files::put(data.join("state/checkout"), "OLD-ROOT-HARP");
}

#[given("the home library holds only a config of its own, written since")]
fn written_library_config(w: &mut World) {
    files::put(
        library(w).join("config.yaml"),
        "schema_version: 9\n# written since\n",
    );
}

#[given(expr = "the home's tree has the identity {string}")]
fn tree_identity(w: &mut World, harp: String) {
    files::put(data_dir(w).join("state/checkout"), harp);
}

#[given(expr = "the home's MCP server {string} holds the inline header secret {string}")]
fn inline_secret(w: &mut World, server: String, secret: String) {
    // As every release before the layout moved wrote it: at the root of the home.
    files::put(
        data_dir(w).join(format!("content/bundles/v2/demo/mcp/{server}.yaml")),
        format!("url: https://docs.example/mcp\nheaders:\n  Authorization: Bearer {secret}\n"),
    );
}

#[then(expr = "the home library's file {string} is private and holds {string}")]
fn private_and_holds(w: &mut World, rel: String, text: String) {
    let at = library(w).join(&rel);
    assert!(
        files::read(&at).unwrap_or_default().contains(&text),
        "{rel} lacks {text:?}"
    );
    if files::unix_only() {
        assert_eq!(files::mode_of(&at).map(|m| m & 0o777), Some(0o600), "{rel}");
    }
}

#[then(expr = "no file of the home library holds {string} but its secrets overlay")]
fn only_the_overlay_holds(w: &mut World, secret: String) {
    fn walk(dir: &std::path::Path, secret: &str, found: &mut Vec<PathBuf>) {
        for child in files::children(dir) {
            if files::is_dir(&child) {
                walk(&child, secret, found);
            } else if files::read(&child).is_ok_and(|text| text.contains(secret)) {
                found.push(child);
            }
        }
    }
    let library = library(w);
    let mut found = Vec::new();
    walk(&library, &secret, &mut found);
    let overlay = library.join("secrets");
    let outside: Vec<_> = found.iter().filter(|p| !p.starts_with(&overlay)).collect();
    assert!(outside.is_empty(), "{secret:?} is in {outside:?}");
    assert!(!found.is_empty(), "the overlay holds it");
}

#[then("the home library is a repository of ctxloom's own")]
fn owned_repository(w: &mut World) {
    let library = library(w);
    assert!(files::exists(library.join(".git")), "no repository");
    assert_eq!(
        git_in(&library, &["config", "--local", "--get", "ctxloom.owned"]).trim(),
        "true"
    );
}

#[then(expr = "the home library's last commit carries a {string} trailer")]
fn last_commit_trailer(w: &mut World, trailer: String) {
    let message = git_in(&library(w), &["log", "-1", "--format=%B"]);
    assert!(message.contains(&format!("{trailer}: ")), "{message}");
}
