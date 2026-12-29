use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use words::wire::{Loadout, LoadoutItem};

use super::Brought;
use crate::library::Libraries;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn put(path: &Path, text: &str) {
    let fs = fs();
    fs.create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs.write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

fn libraries(dir: &Path) -> Libraries {
    Libraries::new(
        fs(),
        dir.join("account/.ctxloom"),
        Some(dir.join("account")),
        dir.join("tmp"),
    )
}

/// A project whose role `scribe` brings a command and a server.
fn project(dir: &Path) -> PathBuf {
    let app = dir.join("project/.ctxloom");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    let bundle = app.join("content/bundles/v2/project");
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\n",
    );
    put(&bundle.join("prompts/build.md"), "BUILD\n");
    put(&bundle.join("mcp/search.yaml"), "command: search\n");
    dir.join("project")
}

fn loadout(folder: &Path, trusted: bool, given: &[(&str, &str)]) -> Loadout {
    Loadout {
        role: "scribe".to_owned(),
        folder: folder.display().to_string(),
        trusted,
        items: given
            .iter()
            .map(|(kind, name)| LoadoutItem {
                kind: (*kind).to_owned(),
                name: (*name).to_owned(),
                state: "given".to_owned(),
                ..LoadoutItem::default()
            })
            .collect(),
        ..Loadout::default()
    }
}

#[test]
fn the_runner_makes_what_the_daemon_said_is_given_from_the_files() {
    let dir = TestDir::new("brought-files");
    let folder = project(dir.path());
    let given = [("command", "build"), ("server", "search")];
    let asked = |trusted| {
        Brought::of(libraries(dir.path()), &loadout(&folder, trusted, &given))
            .surfaces()
            .expect("the surfaces")
            .0
    };
    let trusted = asked(true);
    assert_eq!((trusted.commands.len(), trusted.mcp.len()), (1, 1));
    // The fact that rides the start decides: the same files, not trusted, bring no server and no command.
    let held = asked(false);
    assert_eq!((held.commands.len(), held.mcp.len()), (0, 0));
}

#[test]
fn a_library_that_cannot_be_read_stops_a_start_that_was_to_bring_something_and_no_other() {
    let dir = TestDir::new("brought-unreadable");
    let bare = dir.path().join("bare");
    put(&bare.join("x"), "");
    let brought = |given: &[(&str, &str)]| {
        Brought::of(libraries(dir.path()), &loadout(&bare, true, given)).surfaces()
    };
    let refused = brought(&[("hook", "pre_shell/check")]).expect_err("a start that cannot bring");
    assert!(
        refused.contains("scribe") && refused.contains("cannot be read"),
        "{refused}"
    );
    assert!(brought(&[("fragment", "tone")]).unwrap().0.mcp.is_empty());
    assert!(brought(&[]).is_ok());
}
