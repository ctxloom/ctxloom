//! The engine ports, the Claude engine and the host launcher are the part of
//! ctxloom a daemon and runner built beside angzarr reuse: none of them may
//! reach an angzarr crate, through any chain of normal or build dependencies.
//! `arch-lint` reads direct edges only, and `cargo deny` bans a crate for the
//! whole workspace, so this walks the resolved graph from each of them.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use serde_json::Value;

/// The crates that must stay free of angzarr, with everything they pull in.
const FREE: [&str; 5] = [
    "engine-ports",
    "agent-feed-port",
    "engine-claude",
    "host-launcher",
    "surface-ports",
];

/// A crate is angzarr's when it is named so.
fn is_angzarr(name: &str) -> bool {
    name.starts_with("angzarr")
}

/// The package names reachable from `root` over normal and build edges, with the first path that reaches each.
fn reached(meta: &Value, root: &str) -> BTreeMap<String, Vec<String>> {
    let names: BTreeMap<&str, &str> = meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["name"].as_str().unwrap()))
        .collect();
    let edges: BTreeMap<&str, Vec<&str>> = meta["resolve"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|n| {
            let to = n["deps"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| {
                    d["dep_kinds"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|k| k["kind"].is_null() || k["kind"] == "build")
                })
                .map(|d| d["pkg"].as_str().unwrap())
                .collect();
            (n["id"].as_str().unwrap(), to)
        })
        .collect();
    let start = names
        .iter()
        .find(|(_, name)| **name == root)
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("{root} is not in the workspace"));
    let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen = BTreeSet::from([start]);
    let mut queue = vec![(start, vec![root.to_string()])];
    while let Some((id, path)) = queue.pop() {
        for next in &edges[id] {
            if seen.insert(next) {
                let mut through = path.clone();
                through.push(names[next].to_string());
                paths.insert(names[next].to_string(), through.clone());
                queue.push((next, through));
            }
        }
    }
    paths
}

/// None of the crates a daemon and runner beside angzarr reuse reaches an angzarr crate by a normal or a build dependency.
#[test]
fn test_no_reused_crate_reaches_angzarr() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--offline"])
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: Value = serde_json::from_slice(&out.stdout).expect("metadata is JSON");
    let mut found = Vec::new();
    for root in FREE {
        for (name, path) in reached(&meta, root) {
            if is_angzarr(&name) {
                found.push(path.join(" -> "));
            }
        }
    }
    assert!(
        found.is_empty(),
        "angzarr is reached:\n{}",
        found.join("\n")
    );
}
