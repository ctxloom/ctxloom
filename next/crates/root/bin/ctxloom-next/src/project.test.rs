//! `project trust` by its words: what it shows, what it keeps, who may answer it. A terminal is a pair of buffers.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use process_env::EnvSnapshot;
use test_dir::TestDir;
use worker_host::Places;

use super::{trust, Io};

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

/// A project with a role whose prompts are off, and a hook whose text holds a control character.
fn project(dir: &Path) -> PathBuf {
    let app = dir.join("project/.ctxloom");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        permissions:\n          defaultMode: bypassPermissions\n",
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
    put(&bundle.join("fragments/tone.md"), "TONE\n");
    put(
        &bundle.join("hooks/pre_shell/check.yaml"),
        "command: \"./check.sh\\u009b2J\"\n",
    );
    dir.join("project")
}

struct Rig {
    dir: TestDir,
    places: Places,
}

fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let places = Places::at(dir.path().join("data")).unwrap();
    Rig { dir, places }
}

fn env(rig: &Rig, extra: &[(&str, &str)]) -> EnvSnapshot {
    let home = rig.dir.path().join("account").display().to_string();
    let mut vars = vec![("HOME", home.as_str())];
    vars.extend_from_slice(extra);
    let flavor = EnvSnapshot::of([("X", "y")]).flavor();
    EnvSnapshot::from_parts(
        flavor,
        Ok(rig.dir.path().to_path_buf()),
        rig.dir.path().join("tmp"),
        vars.into_iter().map(|(k, v)| (k.into(), v.into())),
    )
}

fn answer(
    rig: &Rig,
    folder: &Path,
    env: &EnvSnapshot,
    terminal: bool,
    says: &str,
) -> (Result<(), String>, String) {
    let mut input = Cursor::new(says.as_bytes().to_vec());
    let mut output = Vec::new();
    let result = trust(
        &fs(),
        &rig.places,
        env,
        folder,
        &mut Io {
            terminal,
            input: &mut input,
            output: &mut output,
        },
    )
    .map_err(|e| e.code().to_owned());
    (result, String::from_utf8(output).unwrap())
}

fn trusted(rig: &Rig) -> Vec<String> {
    worker_config::read_settings(fs().as_ref(), rig.places.root())
        .unwrap()
        .trusted
        .into_iter()
        .map(|t| t.path)
        .collect()
}

#[test]
fn a_yes_shows_what_the_project_would_run_as_text_and_keeps_the_project_with_its_digest() {
    let rig = rig("project-trust-yes");
    let folder = project(rig.dir.path());
    let (result, shown) = answer(&rig, &folder, &env(&rig, &[]), true, "y\n");
    assert_eq!(result, Ok(()), "{shown}");
    assert!(shown.contains("role scribe"), "{shown}");
    assert!(shown.contains("bypassPermissions"), "{shown}");
    assert!(shown.contains("hook pre_shell: ./check.sh 2J"), "{shown}");
    assert!(
        !shown.chars().any(|c| c.is_control() && c != '\n'),
        "a control character of the project reached the terminal: {shown:?}"
    );
    assert!(
        shown.contains("a moved folder, a copy or another checkout"),
        "{shown}"
    );
    // What the command says of a change is what the code does: the yes covers what the project brings later, until it is taken back.
    assert!(
        shown.contains("also what this project brings later, until you take it back"),
        "{shown}"
    );
    let kept = trusted(&rig);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].ends_with("project/.ctxloom"), "{kept:?}");
    // The files of the project are as they were.
    assert!(fs()
        .read_to_string(&folder.join(".ctxloom/config.yaml"))
        .unwrap()
        .contains("bypassPermissions"));
}

#[test]
fn any_answer_but_a_yes_keeps_nothing() {
    for says in ["n\n", "\n", "", "no\n", "yes please\n", "maybe\n"] {
        let rig = rig("project-trust-no");
        let folder = project(rig.dir.path());
        let (result, _) = answer(&rig, &folder, &env(&rig, &[]), true, says);
        assert_eq!(
            result,
            Err("ctxloom-next-not-trusted".to_owned()),
            "{says:?}"
        );
        assert!(trusted(&rig).is_empty(), "{says:?}");
    }
}

#[test]
fn an_agent_of_ctxlooms_is_refused_before_anything_is_shown_or_asked_and_nothing_is_kept() {
    for variable in ["CTXLOOM_DOOR", "CTXLOOM_RUN", "CTXLOOM_SESSION"] {
        let rig = rig("project-trust-agent");
        let folder = project(rig.dir.path());
        let (result, shown) = answer(&rig, &folder, &env(&rig, &[(variable, "x")]), true, "y\n");
        assert_eq!(
            result,
            Err("ctxloom-next-trust-by-agent".to_owned()),
            "{variable}"
        );
        assert_eq!(shown, "", "{variable}");
        assert!(trusted(&rig).is_empty(), "{variable}");
    }
}

#[test]
fn without_a_terminal_it_is_refused_whatever_is_piped_in() {
    let rig = rig("project-trust-pipe");
    let folder = project(rig.dir.path());
    let (result, shown) = answer(&rig, &folder, &env(&rig, &[]), false, "y\n");
    assert_eq!(result, Err("ctxloom-next-trust-needs-terminal".to_owned()));
    assert_eq!(shown, "");
    assert!(trusted(&rig).is_empty());
}

#[test]
fn a_folder_in_no_project_has_nothing_to_trust() {
    let rig = rig("project-trust-bare");
    let bare = rig.dir.path().join("bare");
    put(&bare.join("x"), "");
    let (result, _) = answer(&rig, &bare, &env(&rig, &[]), true, "y\n");
    assert_eq!(result, Err("ctxloom-next-no-project-here".to_owned()));
}

#[test]
fn a_project_with_more_files_than_are_read_is_refused_the_yes_with_the_count_and_the_folder_that_holds_most(
) {
    let rig = rig("trust-too-many-files");
    let folder = project(rig.dir.path());
    for n in 0..450 {
        put(
            &folder.join(format!(".claude/commands/c{n:04}.md")),
            "tidy\n",
        );
    }
    for n in 0..10 {
        put(&folder.join(format!(".claude/skills/s{n}/SKILL.md")), "x\n");
    }
    let env = env(&rig, &[]);

    let (result, shown) = answer(&rig, &folder, &env, true, "yes\n");

    assert_eq!(
        result,
        Err("ctxloom-next-trust-partly-read".to_owned()),
        "{shown}"
    );
    assert!(shown.contains("not read"), "{shown}");
    assert!(shown.contains("460 files found"), "{shown}");
    assert!(
        shown.contains(".claude/commands holds most (450)"),
        "{shown}"
    );
    assert_eq!(trusted(&rig), Vec::<String>::new(), "nothing is kept");
}
