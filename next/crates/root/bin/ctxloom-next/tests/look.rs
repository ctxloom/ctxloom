//! The commands that look at the library, as real processes of this crate's binary: they read the files in their own process and
//! start nothing and ask nothing (no daemon, no bus). Each runs in a folder of the test's own, with a home and a data directory of its
//! own and an environment that holds nothing of the person's.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use test_dir::TestDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");

/// A home, a data directory and a project folder, all under one temporary folder.
struct Place {
    dir: TestDir,
}

impl Place {
    fn new(name: &str) -> Place {
        let place = Place {
            dir: TestDir::new(name),
        };
        std::fs::create_dir_all(place.project()).expect("the project");
        std::fs::create_dir_all(place.home()).expect("the home");
        place
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    /// The program with `args`, in the project, in an environment of its own: its home, nothing else.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .arg("--data")
            .arg(self.data())
            .current_dir(self.project())
            .env_clear()
            .env("HOME", self.home())
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("the program runs")
    }

    /// The JSON the program printed, and that it said it was done.
    fn json(&self, args: &[&str]) -> Value {
        let mut all = args.to_vec();
        all.extend(["--format", "json"]);
        let out = self.run(&all);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("one JSON value")
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

const PLUM_FRAGMENT: &str = "---\ntags: [rust]\n---\nPLUM-TEXT of the fragment\n\nwith two lines\n";
const PLUM_COMMAND: &str = "---\ndescription: the plum command\n---\nPLUM-COMMAND-BODY\n";
const PLUM_SKILL: &str = "---\nname: plum\ndescription: peels a plum\n---\nPLUM-SKILL-BODY\n";
const PLUM_SERVER: &str = "command: plum-server\nargs: [--serve, \"${secret:env.KEY}\"]\nenv:\n  KEY: ${secret:env.KEY}\n";

/// A project whose library has one role, one profile that names the bundle `house`, and `house` with an item of each kind.
fn house(place: &Place) {
    let app = place.project().join(".ctxloom");
    write(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  developer:\n    engine: claude-code\n    profiles: [dev]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    let bundles = app.join("content/bundles/v2");
    write(
        &bundles.join("project/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    write(
        &bundles.join("project/profiles/dev.yaml"),
        "bundles: [house]\n",
    );
    let house = bundles.join("house");
    write(
        &house.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    write(&house.join("fragments/plum.md"), PLUM_FRAGMENT);
    write(&house.join("fragments/rust-colours.md"), "RUST-COLOURS\n");
    write(&house.join("prompts/plum.md"), PLUM_COMMAND);
    write(&house.join("skills/plum/SKILL.md"), PLUM_SKILL);
    write(&house.join("mcp/plum.yaml"), PLUM_SERVER);
    write(
        &app.join("secrets/house/plum.yaml"),
        "env:\n  KEY: PLANTED-SECRET-VALUE\n",
    );
}

fn file_of(place: &Place, below: &str) -> String {
    place
        .project()
        .join(".ctxloom/content/bundles/v2/house")
        .join(below)
        .display()
        .to_string()
}

const KINDS: [(&str, &str, &str, &str); 4] = [
    (
        "fragment",
        "fragments/plum.md",
        PLUM_FRAGMENT,
        "ctxloom+local:house#fragments/plum",
    ),
    (
        "command",
        "prompts/plum.md",
        PLUM_COMMAND,
        "ctxloom+local:house#commands/plum",
    ),
    (
        "skill",
        "skills/plum/SKILL.md",
        PLUM_SKILL,
        "ctxloom+local:house#skills/plum",
    ),
    (
        "server",
        "mcp/plum.yaml",
        PLUM_SERVER,
        "ctxloom+local:house#mcp/plum",
    ),
];

#[test]
fn an_item_of_each_kind_is_listed_found_and_shown_byte_for_byte() {
    let place = Place::new("look-kinds");
    house(&place);
    for (kind, below, text, reference) in KINDS {
        let listed = place.json(&[kind, "list"]);
        let found = place.json(&[kind, "search", "plum"]);
        for answer in [&listed, &found] {
            let rows: Vec<&Value> = answer
                .as_array()
                .expect("a list")
                .iter()
                .filter(|row| row["name"] == "plum")
                .collect();
            assert_eq!(rows.len(), 1, "{kind}: {answer}");
            let row = rows[0];
            assert_eq!(row["kind"], kind);
            assert_eq!(row["bundle"], "ctxloom+local:house", "{kind}");
            assert_eq!(row["reference"], reference);
            assert_eq!(row["source"], "project");
            assert_eq!(row["file"], file_of(&place, below), "{kind}");
            assert!(
                row["id"].as_str().is_some_and(|id| id.len() == 64),
                "{kind}: {row}"
            );
        }
        // Shown by its reference, and by its name: the file as it stands, every byte.
        for ask in [reference, "plum"] {
            let out = place.run(&[kind, "show", ask, "--format", "text"]);
            assert!(
                out.status.success(),
                "{kind} {ask}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.stdout, text.as_bytes(), "{kind} {ask}");
        }
        let shown = place.json(&[kind, "show", "plum"]);
        assert_eq!(shown["name"], "plum");
        assert_eq!(shown["file"], file_of(&place, below));
    }
}

#[test]
fn a_search_for_a_tag_finds_what_carries_it_and_not_what_only_looks_like_it() {
    let place = Place::new("look-tag");
    house(&place);
    let found = place.json(&["fragment", "search", "--tag", "rust"]);
    let names: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["name"].as_str())
        .collect();
    assert_eq!(names, ["plum"], "{found}");
    assert_eq!(found[0]["tags"], serde_json::json!(["rust"]));
}

#[test]
fn a_search_that_finds_nothing_says_so_and_is_done() {
    let place = Place::new("look-nothing");
    house(&place);
    let out = place.run(&["fragment", "search", "no-such-thing", "--format", "text"]);
    assert!(out.status.success());
    let said = String::from_utf8_lossy(&out.stdout).to_lowercase();
    assert!(said.contains("nothing found"), "{said}");
    assert_eq!(
        place.json(&["fragment", "search", "no-such-thing"]),
        serde_json::json!([])
    );
    // A search that asks for nothing is not an answer of nothing: it is refused.
    let none = place.run(&["fragment", "search"]);
    assert_eq!(none.status.code(), Some(1));
}

#[test]
fn a_server_lists_what_it_runs_and_no_value_of_its_secret() {
    let place = Place::new("look-secret");
    house(&place);
    let mut said = String::new();
    for args in [
        vec!["server", "list"],
        vec!["server", "search", "plum"],
        vec!["server", "show", "plum"],
        vec!["server", "list", "--format", "text"],
        vec!["server", "show", "plum", "--format", "json"],
    ] {
        let out = place.run(&args);
        assert!(out.status.success(), "{args:?}");
        said.push_str(&String::from_utf8_lossy(&out.stdout));
        said.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    assert!(!said.contains("PLANTED-SECRET-VALUE"), "{said}");
    let server = place.json(&["server", "show", "plum"]);
    assert_eq!(server["runs"], "plum-server --serve ${secret:env.KEY}");
}

#[test]
fn a_file_that_cannot_be_read_does_not_hide_the_rest_and_is_named_with_its_fault() {
    let place = Place::new("look-broken");
    house(&place);
    let broken = place
        .project()
        .join(".ctxloom/content/bundles/v2/broken/bundle.yaml");
    write(&broken, "schema_version: 4\nversion: [unclosed\n");
    let out = place.run(&["fragment", "list", "--format", "json"]);
    let rows: Value = serde_json::from_slice(&out.stdout).expect("the rest is listed");
    assert!(
        rows.as_array().unwrap().iter().any(|r| r["name"] == "plum"),
        "{rows}"
    );
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(said.contains(&broken.display().to_string()), "{said}");
    assert_eq!(
        out.status.code(),
        Some(1),
        "the program's own code for a failure: {said}"
    );
}

#[test]
fn what_an_author_wrote_cannot_steer_a_terminal_in_a_list() {
    let place = Place::new("look-escape");
    house(&place);
    write(
        &place
            .project()
            .join(".ctxloom/content/bundles/v2/house/fragments/steer.md"),
        "---\ntags: [\"red\\u001b[31m\"]\n---\nSTEER\n",
    );
    for format in ["text", "json"] {
        let out = place.run(&["fragment", "list", "--format", format]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(said.contains("steer"), "{said}");
        assert!(
            !said.contains('\u{1b}') && !said.contains("\\u001b"),
            "{format}: {said:?}"
        );
    }
}

#[test]
fn looking_starts_nothing_and_asks_nothing() {
    let place = Place::new("look-nothing-started");
    house(&place);
    for args in [
        vec!["fragment", "list"],
        vec!["command", "list"],
        vec!["skill", "list"],
        vec!["server", "list"],
        vec!["version"],
    ] {
        assert!(place.run(&args).status.success(), "{args:?}");
    }
    // No daemon, no bus, no home of a worker: the data directory holds nothing of a run.
    let held: Vec<String> = std::fs::read_dir(place.data())
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(held.is_empty(), "{held:?}");
}

#[test]
fn version_names_the_program_and_the_number_of_the_form_of_its_json() {
    let place = Place::new("look-version");
    let said = place.json(&["version"]);
    assert_eq!(said["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(said["form"], 1);
    let text = place.run(&["version", "--format", "text"]);
    assert!(text.status.success());
    let text = String::from_utf8_lossy(&text.stdout).into_owned();
    assert!(
        text.contains(env!("CARGO_PKG_VERSION")) && text.contains("form 1"),
        "{text}"
    );
    // Nothing was started to say it.
    assert!(!place.data().join("daemon").exists());
}
