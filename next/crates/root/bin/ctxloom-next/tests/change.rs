//! The commands that change the library, as the person runs the program: in a project folder, with a home and a data directory of the
//! test's own, and no daemon. What they print is read as JSON; what they write is read back from the files.
#![allow(
    clippy::disallowed_methods,
    reason = "a test of the program as a process: it starts it, and reads the files it wrote"
)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use test_dir::TestDir;

struct Rig {
    dir: TestDir,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let app = dir.path().join("project/.ctxloom");
    write(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n",
    );
    let bundle = app.join("content/bundles/v2/house");
    write(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    write(&bundle.join("profiles/writing.yaml"), "bundles: [house]\n");
    write(&bundle.join("fragments/rules.md"), "RULES-OLD\n");
    // An editor that is a script: it writes what the test says into the file it is given.
    let editor = dir.path().join("editor.sh");
    write(&editor, "#!/bin/sh\nprintf 'RULES-EDITED\\n' > \"$1\"\n");
    std::fs::set_permissions(&editor, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    Rig { dir }
}

impl Rig {
    fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    fn bundle(&self) -> PathBuf {
        self.project().join(".ctxloom/content/bundles/v2/house")
    }

    /// The program run in the project, with an environment of its own and nothing of the machine's.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ctxloom-next"))
            .args(["--format", "json", "--data"])
            .arg(self.dir.path().join("data"))
            .args(args)
            .current_dir(self.project())
            .env_clear()
            .env("HOME", self.dir.path().join("home"))
            .env("EDITOR", self.dir.path().join("editor.sh"))
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("the program runs")
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }
}

#[test]
fn test_a_fragment_is_created_edited_copied_and_removed_by_command() {
    let rig = rig("change-cli-fragment");
    let tone = rig.bundle().join("fragments/tone.md");

    let created = rig.json(&["fragment", "create", "house", "tone"]);
    assert_eq!(created["done"], true);
    assert_eq!(created["changed"].as_array().unwrap().len(), 1);
    assert_eq!(created["changed"][0]["before"], "");
    assert_eq!(
        created["changed"][0]["file"],
        tone.display().to_string().as_str()
    );
    assert!(tone.exists());

    let edited = rig.json(&["fragment", "edit", "house#fragments/rules"]);
    assert_eq!(edited["changed"].as_array().unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(rig.bundle().join("fragments/rules.md")).unwrap(),
        "RULES-EDITED\n"
    );

    let copied = rig.json(&[
        "fragment",
        "copy",
        "house#fragments/rules",
        "house#fragments/rules-too",
    ]);
    assert_eq!(copied["done"], true);
    assert_eq!(
        std::fs::read_to_string(rig.bundle().join("fragments/rules-too.md")).unwrap(),
        "RULES-EDITED\n"
    );

    let first = rig.json(&["fragment", "remove", "house#fragments/rules-too"]);
    assert_eq!(first["done"], false);
    assert!(rig.bundle().join("fragments/rules-too.md").exists());
    let then = rig.json(&["fragment", "remove", "house#fragments/rules-too", "--yes"]);
    assert_eq!(then["done"], true);
    assert!(!rig.bundle().join("fragments/rules-too.md").exists());
}

#[test]
fn test_a_profile_and_a_role_are_created_edited_copied_and_removed_by_command() {
    let rig = rig("change-cli-profile-role");

    rig.json(&[
        "profile", "create", "review", "--bundle", "house", "--into", "house", "-d", "reviews",
    ]);
    let profile = rig.bundle().join("profiles/review.yaml");
    assert!(std::fs::read_to_string(&profile)
        .unwrap()
        .contains("reviews"));
    rig.json(&[
        "profile",
        "edit",
        "house#profiles/review",
        "--description",
        "reviews all",
    ]);
    assert!(std::fs::read_to_string(&profile)
        .unwrap()
        .contains("reviews all"));
    rig.json(&["profile", "remove", "house#profiles/review", "--yes"]);
    assert!(!profile.exists());

    rig.json(&[
        "role",
        "create",
        "checker",
        "--engine",
        "claude-code",
        "--profile",
        "writing",
        "--runtime",
        "host",
    ]);
    let config = rig.project().join(".ctxloom/config.yaml");
    assert!(std::fs::read_to_string(&config)
        .unwrap()
        .contains("checker:"));
    rig.json(&["role", "copy", "checker", "checker-too"]);
    assert!(std::fs::read_to_string(&config)
        .unwrap()
        .contains("checker-too:"));
    rig.json(&["role", "edit", "checker", "--description", "checks"]);
    assert!(std::fs::read_to_string(&config).unwrap().contains("checks"));
    rig.json(&["role", "remove", "checker", "--yes"]);
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(!text.contains("\n  checker:"), "{text}");
    assert!(text.contains("checker-too:") && text.contains("scribe:"));
}

#[test]
fn test_a_refusal_is_a_sentence_that_ends_in_a_code_and_changes_nothing() {
    let rig = rig("change-cli-refusal");

    let out = rig.run(&["fragment", "remove", "house#fragments/nothing", "--yes"]);

    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(said.trim_end().ends_with(']'), "{said}");
    assert!(rig.bundle().join("fragments/rules.md").exists());
}
