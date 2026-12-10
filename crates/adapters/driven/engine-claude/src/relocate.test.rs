//! What claude keeps by path in its config dir, followed when directories
//! move (owner ruling 2026-12-09: a project's id moving to its harp).

use super::{relocated_folder, relocated_state, transcripts_folder, Relocation, RELOCATED_FILES};

const OLD: &str = "/h/.ctxloom/worktrees/high-tight-gulf";
const NEW: &str = "/h/.ctxloom/projects/crushing-unhappy-switch/worktrees";

fn moves() -> Vec<Relocation> {
    vec![
        Relocation::new(OLD, NEW),
        Relocation::new(
            "/h/.ctxloom/projects/high-tight-gulf",
            "/h/.ctxloom/projects/crushing-unhappy-switch",
        ),
    ]
}

// claude's own layout: every character that is not an ASCII letter, digit
// or `-` is a `-` (the transcripts' folder `transcripts_of` names).
#[test]
fn a_cwds_transcripts_folder_is_its_path_with_each_other_character_a_dash() {
    assert_eq!(
        transcripts_folder("/home/u/.ctxloom/worktrees/a-b/c_d"),
        "-home-u--ctxloom-worktrees-a-b-c-d"
    );
}

// A checkout's folder, and a folder of a directory inside it, follow the
// move; a folder of anywhere else does not.
#[test]
fn a_transcripts_folder_under_a_moved_directory_is_renamed_to_its_new_place() {
    let moves = moves();
    let checkout = transcripts_folder(&format!("{OLD}/rocky/developer-opus"));
    assert_eq!(
        relocated_folder(&checkout, &moves).as_deref(),
        Some(transcripts_folder(&format!("{NEW}/rocky/developer-opus")).as_str())
    );
    let inside = transcripts_folder(&format!("{OLD}/rocky/developer-opus/crates/x"));
    assert_eq!(
        relocated_folder(&inside, &moves),
        Some(transcripts_folder(&format!(
            "{NEW}/rocky/developer-opus/crates/x"
        )))
    );
    for elsewhere in [
        "/home/u/workspace/ctxloom/main",
        "/h/.ctxloom/worktrees",
        "/h/.ctxloom/worktrees/high-tight-gulfx/a",
    ] {
        assert_eq!(
            relocated_folder(&transcripts_folder(elsewhere), &moves),
            None,
            "{elsewhere}"
        );
    }
}

// claude's state file: its per-project entries are keyed by absolute path,
// and its plugin records name paths under its config dir. Each key and value
// under a moved directory follows it, in place; the rest is as it was.
#[test]
fn a_state_files_paths_under_a_moved_directory_follow_it_and_the_rest_stays() {
    let old_checkout = format!("{OLD}/rocky/dev");
    let new_checkout = format!("{NEW}/rocky/dev");
    let state = format!(
        r#"{{"hasCompletedOnboarding": true, "projects": {{"{old_checkout}": {{"allowedTools": ["Bash"]}}, "/work/main": {{"x": 1}}}}, "installPath": "/h/.ctxloom/projects/high-tight-gulf/sessions/s/home/plugins/p", "other": "/h/.ctxloom/projects/high-tight-gulfx/y"}}"#
    );
    let moved = relocated_state(state.as_bytes(), &moves()).expect("it changed");
    let moved = surface_ports::Json::parse(std::str::from_utf8(&moved).unwrap()).unwrap();
    let projects = moved.get("projects").unwrap();
    assert!(projects.get(&old_checkout).is_none());
    assert_eq!(
        projects.get(&new_checkout).unwrap().get("allowedTools"),
        Some(&surface_ports::Json::strings(["Bash"]))
    );
    assert!(projects.get("/work/main").is_some());
    assert_eq!(
        moved.get("installPath").and_then(|v| v.as_str()),
        Some("/h/.ctxloom/projects/crushing-unhappy-switch/sessions/s/home/plugins/p")
    );
    assert_eq!(
        moved.get("other").and_then(|v| v.as_str()),
        Some("/h/.ctxloom/projects/high-tight-gulfx/y")
    );
    assert_eq!(
        moved.get("hasCompletedOnboarding"),
        Some(&surface_ports::Json::Bool(true))
    );
}

// Nothing under a moved directory, or a file that is not JSON: nothing to
// write, and it is left as it is.
#[test]
fn a_state_file_with_nothing_moved_or_not_json_is_left_alone() {
    assert_eq!(
        relocated_state(br#"{"projects": {"/work": {}}}"#, &moves()),
        None
    );
    assert_eq!(relocated_state(b"not json", &moves()), None);
}

// The files claude keeps paths in: its state file and its plugin records.
#[test]
fn the_relocated_files_are_the_state_file_and_the_plugin_records() {
    assert_eq!(
        RELOCATED_FILES,
        [
            ".claude.json",
            "plugins/installed_plugins.json",
            "plugins/known_marketplaces.json"
        ]
    );
}
