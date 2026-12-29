//! The commands that look at the library, as real processes of this crate's binary: they read the files in their own process and
//! start nothing and ask nothing (no daemon, no bus). Each runs in a folder of the test's own, with a home and a data directory of its
//! own and an environment that holds nothing of the person's.

#![allow(
    clippy::disallowed_methods,
    reason = "a test of what is on a disk: it reads and writes the files of its own folder as they are"
)]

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
        &house.join("hooks/pre_shell/check.yaml"),
        "command: check\nargs: [--fast]\n",
    );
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

fn item<'a>(shown: &'a Value, kind: &str, name: &str) -> &'a Value {
    shown["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|i| i["kind"] == kind && i["name"] == name)
        .unwrap_or_else(|| panic!("no {kind} {name} in {shown}"))
}

#[test]
fn a_role_is_shown_with_every_item_where_it_comes_from_and_what_is_held_back_until_she_trusts_the_project(
) {
    let place = Place::new("look-role");
    house(&place);
    let shown = place.json(&["role", "show", "developer"]);
    assert_eq!(shown["name"], "developer");
    assert_eq!(shown["from"], "project");
    assert_eq!(shown["program"], "claude");
    assert_eq!(shown["place"], "host");
    assert_eq!(shown["profiles"], serde_json::json!(["dev"]));
    assert_eq!(shown["refused"], Value::Null);
    assert_eq!(shown["prompts_off"], false);
    assert!(shown["tokens"].as_u64().unwrap() > 0, "{shown}");
    // Only guidance text loads without her yes: a command and a skill can hold lines that run something.
    for (kind, name, state) in [
        ("fragment", "plum", "given"),
        ("fragment", "rust-colours", "given"),
        ("command", "plum", "held_back"),
        ("skill", "plum", "held_back"),
    ] {
        let one = item(&shown, kind, name);
        assert_eq!(one["state"], state, "{one}");
        assert_eq!(one["bundle"], "ctxloom+local:house");
        assert_eq!(one["source"], "project");
        assert!(
            one["file"].as_str().is_some_and(|f| f.contains("/house/")),
            "{one}"
        );
    }
    // The project is not trusted: what acts on the machine is held back, named with what it would run, and the answer says why.
    let server = item(&shown, "server", "plum");
    assert_eq!(server["state"], "held_back");
    assert_eq!(server["runs"], "plum-server --serve ${secret:env.KEY}");
    assert!(
        server["why"].as_str().unwrap().contains("trust"),
        "{server}"
    );
    let hook = item(&shown, "hook", "pre_shell/check");
    assert_eq!(hook["state"], "held_back");
    assert_eq!(hook["runs"], "check --fast");
    assert!(!shown.to_string().contains("PLANTED-SECRET-VALUE"));
    // Nothing was started to say it.
    assert!(!place.data().join("daemon").exists());
}

#[test]
fn a_person_reads_a_role_as_a_table_and_a_role_that_is_not_there_is_refused_with_the_names_there_are(
) {
    let place = Place::new("look-role-text");
    house(&place);
    let out = place.run(&["role", "show", "developer", "--format", "text"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    for want in ["name: developer", "items (", "held_back", "plum"] {
        assert!(text.contains(want), "{want} in {text}");
    }
    let none = place.run(&["role", "show", "nobody"]);
    assert_eq!(none.status.code(), Some(1));
    let said = String::from_utf8_lossy(&none.stderr).into_owned();
    assert!(
        said.contains("nobody") && said.contains("developer"),
        "{said}"
    );
}

#[test]
fn the_list_of_roles_has_the_roles_of_the_project_and_of_the_person_and_why_one_cannot_start() {
    let place = Place::new("look-role-list");
    house(&place);
    // A role of her own library, which says the project's profile and has its prompts off.
    write(
        &place.home().join(".ctxloom/library/config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [dev]\n    runtime: host\n    engines:\n      claude-code:\n        model: opus\n        permissions:\n          defaultMode: bypassPermissions\n",
    );
    let list = place.json(&["role", "list"]);
    let by = |name: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name} in {list}"))
            .clone()
    };
    let dev = by("developer");
    assert_eq!(dev["from"], "project");
    assert_eq!(
        dev["file"],
        place
            .project()
            .join(".ctxloom/config.yaml")
            .display()
            .to_string()
    );
    assert_eq!(dev["refused"], Value::Null);
    let own = by("scribe");
    assert_eq!(own["from"], "user");
    assert_eq!(
        own["file"],
        place
            .home()
            .join(".ctxloom/library/config.yaml")
            .display()
            .to_string()
    );
    assert_eq!(own["model"], "opus");
    // Its prompts are off, which the person's settings do not allow on the host: it cannot start now, and the list says why.
    assert!(
        own["refused"]
            .as_str()
            .is_some_and(|why| why.contains("scribe")),
        "{own}"
    );
}

#[test]
fn a_role_of_a_program_that_is_not_here_is_listed_refused_by_name_and_the_others_are_shown() {
    let place = Place::new("look-opencode");
    house(&place);
    let config = place.project().join(".ctxloom/config.yaml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("  titler:\n    engine: opencode\n    engines:\n      opencode:\n        model: ollama/qwen\n    runtime: host\n");
    write(&config, &text);
    let list = place.json(&["role", "list"]);
    let by = |name: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name} in {list}"))
            .clone()
    };
    assert_eq!(by("developer")["refused"], Value::Null);
    let titler = by("titler");
    assert!(
        titler["refused"]
            .as_str()
            .is_some_and(|why| why.contains("titler") && why.contains("engine")),
        "{titler}"
    );
    let shown = place.json(&["role", "show", "developer"]);
    assert_eq!(shown["refused"], Value::Null);
    let other = place.json(&["role", "show", "titler"]);
    assert!(other["refused"].is_string());
    assert_eq!(other["items"], serde_json::json!([]));
}

#[test]
fn a_profile_is_listed_and_shown_as_it_is_written_and_as_it_works_out() {
    let place = Place::new("look-profile");
    house(&place);
    let list = place.json(&["profile", "list"]);
    let dev = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "dev")
        .unwrap_or_else(|| panic!("dev in {list}"));
    assert!(
        dev["file"]
            .as_str()
            .unwrap()
            .ends_with("project/profiles/dev.yaml"),
        "{dev}"
    );
    assert!(
        dev["reference"]
            .as_str()
            .unwrap()
            .ends_with("#profiles/dev"),
        "{dev}"
    );
    let shown = place.json(&["profile", "show", "dev"]);
    assert_eq!(shown["takes"], serde_json::json!(["house"]));
    assert_eq!(shown["parents"], serde_json::json!([]));
    assert_eq!(item(&shown, "fragment", "plum")["state"], "given");
    assert!(shown["tokens"].as_u64().unwrap() > 0);
    let none = place.run(&["profile", "show", "nobody"]);
    assert_eq!(none.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&none.stderr).contains("dev"));
}

#[test]
fn the_programs_a_role_can_name_are_listed_with_whether_each_is_on_this_machine() {
    let place = Place::new("look-program");
    let missing = place.json(&["program", "list"]);
    assert_eq!(
        missing,
        serde_json::json!([{"name": "claude", "found": false}])
    );
    let bin = place.dir.path().join("bin");
    write(&bin.join("claude"), "#!/bin/sh\n");
    std::fs::set_permissions(
        bin.join("claude"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let out = place
        .command(&["program", "list", "--format", "json"])
        .env("PATH", &bin)
        .output()
        .unwrap();
    let found: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        found,
        serde_json::json!([{"name": "claude", "found": true}])
    );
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
