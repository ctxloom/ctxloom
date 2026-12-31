use serde_json::json;
use test_dir::TestDir;

use super::*;

/// The record of a start as the stand-in agent writes it, for a worker whose place and home lie under `data`.
fn start_in(data: &Path) -> Value {
    let place = data.join("workers/amber-quiet-heron_1");
    json!({
        "ev": "start",
        "args": [
            "--mcp-config", place.join("home/ctxloom-mcp.json").display().to_string(),
            "--settings", place.join("home/ctxloom-hooks.json").display().to_string()
        ],
        "env": {
            "CLAUDE_CONFIG_DIR": place.join("home").display().to_string(),
            "CTXLOOM_DOOR": place.join("door").display().to_string()
        }
    })
}

fn made(data: &Path, rel: &str, text: &str) {
    let file = data.join("workers/amber-quiet-heron_1").join(rel);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("dirs");
    std::fs::write(file, text).expect("file");
}

#[test]
fn the_home_is_where_the_agent_was_started_with_it_and_holds_files() {
    let dir = TestDir::new("places");
    made(dir.path(), "home/settings.json", "{}");
    let start = start_in(dir.path());
    let home = home_in(&start).expect("home");
    assert!(home.ends_with("amber-quiet-heron_1/home"));
    assert_eq!(files_under(&home).expect("files"), ["settings.json"]);
}

#[test]
fn a_home_that_is_not_there_or_holds_nothing_is_a_failure_and_not_an_empty_list() {
    let dir = TestDir::new("places");
    let start = start_in(dir.path());
    let missing = home_in(&start).expect_err("no such home");
    assert!(missing.to_string().contains("amber-quiet-heron_1/home"));
    made(dir.path(), "home/commands/.keep-dir-only", "");
    std::fs::remove_file(
        dir.path()
            .join("workers/amber-quiet-heron_1/home/commands/.keep-dir-only"),
    )
    .expect("remove");
    let home = home_in(&start).expect("home exists now");
    assert!(
        files_under(&home).is_err(),
        "a home with no file proves nothing"
    );
}

#[test]
fn a_start_that_names_no_home_or_door_is_a_failure() {
    let bare = json!({"ev": "start", "args": [], "env": {}});
    assert!(home_in(&bare).is_err());
    assert!(place_in(&bare).is_err());
    assert!(file_after(&bare, "--mcp-config").is_err());
}

#[test]
fn the_worker_place_is_the_folder_of_the_door_and_must_be_there() {
    let dir = TestDir::new("places");
    let start = start_in(dir.path());
    assert!(place_in(&start).is_err());
    made(dir.path(), "runner.lock", "");
    let place = place_in(&start).expect("place");
    assert!(place.ends_with("workers/amber-quiet-heron_1"));
}

#[test]
fn a_file_the_program_was_given_is_read_from_the_path_after_its_flag() {
    let dir = TestDir::new("places");
    let start = start_in(dir.path());
    assert!(file_after(&start, "--mcp-config").is_err(), "no file yet");
    made(dir.path(), "home/ctxloom-mcp.json", "{\"mcpServers\":{}}");
    assert_eq!(
        file_after(&start, "--mcp-config").expect("text"),
        "{\"mcpServers\":{}}"
    );
    assert!(file_after(&start, "--no-such-flag").is_err());
}

#[test]
fn the_newest_place_of_a_worker_without_a_start_is_the_highest_numbered_folder() {
    let dir = TestDir::new("places");
    for place in [
        "amber-quiet-heron_1",
        "amber-quiet-heron_2",
        "amber-quiet-heron_10",
        "other-name_3",
    ] {
        std::fs::create_dir_all(dir.path().join("workers").join(place)).expect("dirs");
    }
    let found = newest_place(dir.path(), "amber-quiet-heron").expect("place");
    assert!(found.ends_with("amber-quiet-heron_10"));
    assert!(newest_place(dir.path(), "nobody").is_none());
}
