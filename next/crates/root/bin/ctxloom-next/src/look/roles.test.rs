//! `role show` against what a start records: the same function answers both, for the same role and folder, trusted and not.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use process_env::EnvSnapshot;
use serde_json::Value;
use session::domain::StartWanted;
use test_dir::TestDir;
use words_v2::domain::{Kind as OpeningKind, Opening, Setup, StartWhy};
use worker_host::Places;

use super::super::{Ctx, Looked};
use super::*;
use crate::session_making::ConfigMaking;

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

/// A project whose role brings a fragment, a command, a skill, a server and a hook, and whose second role has its prompts off.
fn project(dir: &Path) -> PathBuf {
    let app = dir.join("project/.ctxloom");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: acceptEdits\n  loose:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: bypassPermissions\n",
    );
    let bundles = app.join("content/bundles/v2");
    put(
        &bundles.join("project/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundles.join("project/profiles/writing.yaml"),
        "bundles: [house]\n",
    );
    let house = bundles.join("house");
    put(
        &house.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(&house.join("fragments/tone.md"), "TONE-TEXT\n");
    put(&house.join("prompts/plan.md"), "PLAN\n");
    put(
        &house.join("skills/review/SKILL.md"),
        "---\nname: review\ndescription: d\n---\nREVIEW\n",
    );
    put(
        &house.join("mcp/search.yaml"),
        "command: search\nenv:\n  TOKEN: \"${secret:env.TOKEN}\"\n",
    );
    put(
        &app.join("secrets/house/search.yaml"),
        "env:\n  TOKEN: PLANTED-SECRET-VALUE\n",
    );
    put(
        &house.join("hooks/pre_shell/check.yaml"),
        "command: check\nargs: [--fast]\n",
    );
    dir.join("project")
}

struct Rig {
    dir: TestDir,
    places: Places,
    folder: PathBuf,
}

fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let places = Places::at(dir.path().join("data")).unwrap();
    let folder = project(dir.path());
    Rig {
        dir,
        places,
        folder,
    }
}

fn env(rig: &Rig) -> EnvSnapshot {
    let home = rig.dir.path().join("account").display().to_string();
    let flavor = EnvSnapshot::of([("X", "y")]).flavor();
    EnvSnapshot::from_parts(
        flavor,
        Ok(rig.folder.clone()),
        rig.dir.path().join("tmp"),
        [("HOME".into(), home.into())],
    )
}

fn looked(
    rig: &Rig,
    run: impl FnOnce(&Ctx<'_>) -> Result<Looked, crate::error::Failure>,
) -> (Value, Vec<String>) {
    let fs = fs();
    let env = env(rig);
    let ctx = Ctx {
        fs: &fs,
        places: &rig.places,
        env: &env,
        json: true,
        terminal: false,
    };
    let looked = run(&ctx)
        .map_err(|f| crate::messages::say(&*f))
        .expect("looked");
    (
        serde_json::from_slice(&looked.out).expect("json"),
        looked.faults,
    )
}

/// Says yes to the project as it is: what `project trust` keeps after her yes.
fn trust(rig: &Rig) {
    let fs = fs();
    let env = env(rig);
    let libraries = libraries_of(&fs, &env, "");
    let home = libraries.home_for("");
    let shown = libraries
        .shown(&rig.folder, &home)
        .unwrap()
        .expect("a project");
    worker_config::trust_project(fs.as_ref(), rig.places.root(), &shown.app, &shown.digest)
        .unwrap();
}

/// What the start-maker of the new core admits of the role: the items of its judgment, the ones every start gives, holds back or
/// finds missing.
fn recorded(rig: &Rig, role: &str) -> Vec<loadout::Item> {
    let fs = fs();
    let env = env(rig);
    let config = FileConfig::new(Arc::clone(&fs), rig.places.root().to_owned())
        .with_libraries(libraries_of(&fs, &env, ""));
    let folder = rig.folder.display().to_string();
    let wanted = StartWanted {
        for_message: false,
        again: false,
        run: "show-1.1".into(),
        why: StartWhy::First,
        opening: Opening {
            name: "show-1".into(),
            worker: String::new(),
            kind: OpeningKind::OneOff,
            role: role.into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: folder.clone(),
            directory: folder,
            own_directory: true,
            branch: String::new(),
        },
        setup: Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: angzarr_embedded::Timestamp::constant(0, 0),
    };
    ConfigMaking::new(Arc::new(config))
        .judged(&wanted)
        .expect("a start admits it")
        .items
}

fn agrees(shown: &Value, record: &[loadout::Item]) {
    let items = shown["items"].as_array().expect("items");
    assert_eq!(items.len(), record.len(), "{shown}");
    for (item, kept) in items.iter().zip(record) {
        assert_eq!(item["kind"], kept.kind.word());
        assert_eq!(item["name"], kept.name.as_str());
        assert_eq!(item["bundle"], kept.bundle.as_str());
        assert_eq!(item["state"], kept.state.word());
        let id = item["id"].as_str().unwrap_or_default();
        assert_eq!(id, kept.id, "{item}");
    }
}

fn states(shown: &Value, kind: &str) -> Vec<String> {
    shown["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == kind)
        .map(|i| i["state"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn what_role_show_lists_is_what_a_run_then_records_for_the_same_role_and_folder_trusted_and_not() {
    let rig = rig("role-show-records");
    let (untrusted, faults) = looked(&rig, |ctx| show(ctx, "scribe"));
    assert!(faults.is_empty(), "{faults:?}");
    agrees(&untrusted, &recorded(&rig, "scribe"));
    // The project's server and hook are held back until she says yes: the list says so, and so does the record.
    assert_eq!(states(&untrusted, "server"), ["held_back"]);
    assert_eq!(states(&untrusted, "hook"), ["held_back"]);
    assert_eq!(states(&untrusted, "fragment"), ["given"]);

    trust(&rig);
    let (trusted, faults) = looked(&rig, |ctx| show(ctx, "scribe"));
    assert!(faults.is_empty(), "{faults:?}");
    agrees(&trusted, &recorded(&rig, "scribe"));
    assert_eq!(states(&trusted, "server"), ["given"]);
    assert_eq!(states(&trusted, "hook"), ["given"]);
    // What it runs is shown, and no value of its secret.
    let text = trusted.to_string();
    assert!(!text.contains("PLANTED-SECRET-VALUE"), "{text}");
    let server = trusted["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "server")
        .unwrap();
    assert_eq!(server["runs"], "search");
    assert!(trusted["tokens"].as_u64().unwrap() > 0);
}

#[test]
fn role_show_in_a_subfolder_whose_own_settings_were_not_shown_gives_what_a_start_there_does() {
    let mut rig = rig("role-show-subfolder");
    trust(&rig);
    rig.folder = rig.folder.join("sub");
    put(
        &rig.folder.join(".claude/settings.json"),
        r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"unseen"}]}]}}"#,
    );
    let (shown, _) = looked(&rig, |ctx| show(ctx, "scribe"));
    agrees(&shown, &recorded(&rig, "scribe"));
    assert_eq!(states(&shown, "hook"), ["given"], "{shown}");
}

#[test]
fn a_role_that_a_start_would_refuse_is_shown_with_why_and_what_it_would_have_been_given() {
    let rig = rig("role-show-refused");
    // A project's own permissions count only once she has said yes to the project: then the role with its prompts off is refused.
    trust(&rig);
    let (shown, _) = looked(&rig, |ctx| show(ctx, "loose"));
    let refused = shown["refused"].as_str().expect("why it is refused");
    assert!(refused.contains("loose"), "{refused}");
    assert_eq!(shown["prompts_off"], true);
    assert!(!shown["items"].as_array().unwrap().is_empty());
    // The list says the same of it, and of the one that starts.
    let (list, _) = looked(&rig, list);
    let by_name = |name: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name} in {list}"))
            .clone()
    };
    assert_eq!(by_name("scribe")["refused"], Value::Null);
    assert_eq!(by_name("scribe")["from"], "project");
    assert_eq!(by_name("scribe")["program"], "claude");
    assert_eq!(
        by_name("scribe")["profiles"],
        serde_json::json!(["writing"])
    );
    assert_eq!(by_name("loose")["refused"], refused);
    assert!(by_name("scribe")["file"]
        .as_str()
        .unwrap()
        .ends_with(".ctxloom/config.yaml"));
}
