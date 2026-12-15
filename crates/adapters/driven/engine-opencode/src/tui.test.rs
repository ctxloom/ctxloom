//! The ask indicator's TUI plugin: the files the session home carries for it,
//! and its logic run under node with a fake `ctxloom` on its PATH.

use std::process::Command;

use file_system::{Fs, Perms, Rooted};
use os::Mode;
use surface_ports::Json;

use super::*;
use crate::home::tests::runs_scripts;

fn written(dir: &Rooted, path: &str, text: &str) -> std::path::PathBuf {
    if let Some((parent, _)) = path
        .rsplit_once('/')
        .filter(|(parent, _)| !parent.is_empty())
    {
        dir.create_dir_all(&os::fixture(parent), Mode::DIR).unwrap();
    }
    let path = os::fixture(path);
    dir.write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::FILE))
        .unwrap();
    dir.real_path(&path).unwrap()
}

fn node(driver: &std::path::Path, args: &[&str], bin: Option<&std::path::Path>) -> String {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(r#"PATH="${FAKE_BIN:+$FAKE_BIN:}$PATH" exec node "$@""#)
        .arg("sh")
        .arg(driver)
        .args(args)
        .env_remove("OPENCODE_CONFIG_DIR");
    if let Some(bin) = bin {
        command.env("FAKE_BIN", bin);
    }
    let out = command.output().expect("node runs (is it on PATH?)");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// The home carries a `tui.json` that lists the view module by a path relative to it, and no other plugin.
#[test]
fn test_the_tui_config_lists_the_view_module_alone() {
    let doc = Json::parse(CONFIG).unwrap();
    let plugins = doc.get("plugin").and_then(Json::as_array).unwrap();
    assert_eq!(plugins, &[Json::text(format!("./{VIEW_FILE}"))]);
    assert_eq!(CONFIG_FILE, "tui.json");
}

/// The view is a TUI module only (a default export of `id` and `tui`, never `server`), outside `plugins/` where opencode's server loader would pick it up.
#[test]
fn test_the_view_is_a_tui_module_that_the_server_loader_does_not_find() {
    assert!(VIEW.contains("export default"));
    assert!(VIEW.contains("tui,") || VIEW.contains("tui }"));
    assert!(!VIEW.contains("server:") && !VIEW.contains("server,"));
    assert!(!VIEW_FILE.starts_with("plugins/") && !LOGIC_FILE.starts_with("plugins/"));
    assert!(VIEW.contains(&format!("./{}", LOGIC_FILE.rsplit('/').next().unwrap())));
}

/// The view uses the names opencode 1.18.4's tagged source has: `api.ui.toast`, `api.slots.register` with the `app_bottom` slot, and `api.lifecycle.onDispose`.
#[test]
fn test_the_view_uses_the_names_opencode_1_18_4_has() {
    assert!(VIEW.contains("api.ui.toast"));
    assert!(VIEW.contains("api.slots.register"));
    assert!(VIEW.contains("app_bottom"));
    assert!(VIEW.contains("api.lifecycle.onDispose"));
}

/// The logic runs the program the engine was told to call, as the plugin does, and the authored name is the logic as written.
#[test]
fn test_the_logic_runs_the_program_the_engine_calls() {
    assert_eq!(logic("ctxloom"), LOGIC);
    assert!(logic(r#"odd"name\"#).contains(r#"const COMMAND = "odd\"name\\""#));
}

/// The files laid are the config, the view and the logic, each once.
#[test]
fn test_the_files_are_the_config_the_view_and_the_logic() {
    let laid = files("ctxloom-other");
    let rels: Vec<&str> = laid.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(rels, [CONFIG_FILE, VIEW_FILE, LOGIC_FILE]);
    assert_eq!(laid[2].bytes, logic("ctxloom-other").as_bytes());
}

/// The logic runs the hook event `asks` of the opencode engine and reads its one number, and anything else it prints, or a failure, is no reading at all.
#[test]
fn test_the_logic_reads_the_count_the_asks_hook_prints() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let logic_file = written(&dir, "/tui/asks.js", LOGIC);
    let driver = written(
        &dir,
        "/driver.mjs",
        r#"import { pathToFileURL } from "node:url"
const m = await import(pathToFileURL(process.argv[2]).href)
console.log(JSON.stringify([await m.readCount(), await m.readCount()]))
"#,
    );
    dir.create_dir_all(&os::fixture("/bin"), Mode::DIR).unwrap();
    let fake = fixture_program::install_program(
        &dir,
        &os::fixture("/bin/ctxloom"),
        r#"#!/bin/sh
echo "$*" > "$(dirname "$0")/../args"
n=$(cat "$(dirname "$0")/../count")
echo "$n"
"#,
    )
    .unwrap();
    written(&dir, "/count", "3");
    let bin = fake.parent().unwrap();
    assert_eq!(
        node(&driver, &[logic_file.to_str().unwrap()], Some(bin)),
        "[3,3]"
    );
    let args = dir.read_to_string(&os::fixture("/args")).unwrap();
    assert_eq!(args.trim(), "hook opencode execute asks");
    written(&dir, "/count", "not a number");
    assert_eq!(
        node(&driver, &[logic_file.to_str().unwrap()], Some(bin)),
        "[null,null]"
    );
}

const WATCH_DRIVER: &str = r#"import { pathToFileURL } from "node:url"
const m = await import(pathToFileURL(process.argv[2]).href)
const readings = JSON.parse(process.argv[3])
const toasts = []
const shown = []
const w = m.watcher({
  read: async () => readings.shift(),
  toast: (message) => toasts.push(message),
  show: (n) => shown.push(n),
})
while (readings.length) await w.poll()
console.log(JSON.stringify({ toasts, shown }))
"#;

fn watched(readings: &str) -> Json {
    let dir = Rooted::temp().unwrap();
    let logic_file = written(&dir, "/tui/asks.js", LOGIC);
    let driver = written(&dir, "/driver.mjs", WATCH_DRIVER);
    let logic_file = logic_file.to_str().unwrap();
    Json::parse(&node(&driver, &[logic_file, readings], None)).unwrap()
}

/// The human is told once per CHANGE of the count: a count that stays is not told again, a first reading of none says nothing, a count that falls to none is told, and a failed reading changes nothing.
#[test]
fn test_the_watcher_tells_each_change_once_and_a_failed_reading_none() {
    if !runs_scripts() {
        return;
    }
    let got = watched("[0,0,2,2,2,1,null,1,0,0]");
    let toasts: Vec<&str> = got
        .get("toasts")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(
        toasts,
        [
            "2 permission asks waiting: ctxloom deck",
            "1 permission ask waiting: ctxloom deck",
            "No permission asks waiting",
        ]
    );
    // The footer shows every reading that is one, and keeps the last through a failure.
    assert_eq!(got.get("shown").unwrap().compact(), "[0,0,2,2,2,1,1,0,0]");
}

const RACE_DRIVER: &str = r#"import { pathToFileURL } from "node:url"
const m = await import(pathToFileURL(process.argv[2]).href)
const toasts = []
let release
let reads = 0
const w = m.watcher({
  read: () => { reads++; return new Promise((resolve) => { release = () => resolve(2) }) },
  toast: (message) => toasts.push(message),
  show: () => {},
})
// A second poll while the first is still reading must not read, or tell, again.
const first = w.poll()
const second = w.poll()
release()
await Promise.all([first, second])
console.log(JSON.stringify({ reads, toasts }))
"#;

/// A poll that starts while the previous one is still reading does nothing, so a slow reader never makes two readings or two toasts for one change.
#[test]
fn test_a_poll_while_one_is_reading_is_skipped() {
    if !runs_scripts() {
        return;
    }
    let dir = Rooted::temp().unwrap();
    let logic_file = written(&dir, "/tui/asks.js", LOGIC);
    let driver = written(&dir, "/race.mjs", RACE_DRIVER);
    let got = Json::parse(&node(&driver, &[logic_file.to_str().unwrap()], None)).unwrap();
    assert_eq!(
        got.compact(),
        r#"{"reads":1,"toasts":["2 permission asks waiting: ctxloom deck"]}"#
    );
}

/// The poll cadence is 5 seconds, the same as claude's statusline refresh, and the logic never imports anything but node's builtins.
#[test]
fn test_the_logic_polls_every_5_seconds_and_imports_node_builtins_alone() {
    assert!(LOGIC.contains("export const POLL_MS = 5000"));
    for line in LOGIC.lines().filter(|l| l.starts_with("import ")) {
        assert!(line.contains("from \"node:"), "{line}");
    }
}
