//! The checks of where a child works, given folders and branches that git itself made, and a wrong answer for each.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: its files are the test's own"
)]

mod common;

use common::{fails_as_wrong, passes, received, start, world_with};
use next_acceptance::stand_in::AgentDir;
use next_acceptance::world::World;
use serde_json::json;

const ORCHESTRATOR: &str = "amber-quiet-heron";
const CHILDREN: [&str; 2] = ["brisk-copper-moth", "quiet-silver-fern"];
const TWO_FILES: &str = r#"the two files are in two folders, on two new branches that start at the commit "amber-quiet-heron" is on"#;

/// The agent of `worker` said that it works in `folder`.
fn works_in(world: &World, worker: &str, folder: &std::path::Path) {
    let dir = AgentDir::of(&world.d.test, worker);
    dir.create().expect("folder");
    let mut begun = start(0);
    begun["cwd"] = json!(folder.display().to_string());
    dir.event(10, begun);
}

/// A world whose project is a repository, with a worktree on a branch of its own for each child, a file `notes.md` in each.
fn worktrees(branches: [&str; 2], folders: [&str; 2]) -> World {
    let mut world = World::new();
    world.d.with_uncommitted_change();
    let project = world.d.project.clone();
    let _ = world
        .d
        .git(&project, &["checkout", "-q", "--", "README.md"]);
    works_in(&world, ORCHESTRATOR, &project);
    let root = world.d.root().to_path_buf();
    for (child, (branch, folder)) in CHILDREN.iter().zip(branches.iter().zip(folders)) {
        let at = root.join(folder);
        if !at.exists() {
            world
                .d
                .git(
                    &project,
                    &[
                        "worktree",
                        "add",
                        "-q",
                        "-b",
                        branch,
                        &at.display().to_string(),
                    ],
                )
                .or_else(|_| {
                    world.d.git(
                        &project,
                        &["worktree", "add", "-q", &at.display().to_string(), branch],
                    )
                })
                .expect("a worktree");
        }
        std::fs::write(at.join("notes.md"), format!("notes of {child}")).expect("file");
        works_in(&world, child, &at);
    }
    world
}

#[test]
fn two_children_are_in_two_folders_on_two_new_branches() {
    passes(&mut worktrees(["one", "two"], ["c1", "c2"]), TWO_FILES);
    // Wrong: the same folder (and so the same branch).
    fails_as_wrong(&mut worktrees(["one", "one"], ["c1", "c1"]), TWO_FILES);
}

#[test]
fn a_child_on_its_orchestrators_own_folder_is_no_worktree() {
    let mut world = World::new();
    world.d.with_uncommitted_change();
    let project = world.d.project.clone();
    std::fs::write(project.join("notes.md"), "notes").expect("file");
    for worker in [ORCHESTRATOR, CHILDREN[0], CHILDREN[1]] {
        works_in(&world, worker, &project);
    }
    fails_as_wrong(&mut world, TWO_FILES);
}

#[test]
fn what_the_orchestrator_holds_is_not_what_a_child_wrote() {
    let sentence = r#"the folder of "amber-quiet-heron" has no "notes.md""#;
    let mut clean = worktrees(["one", "two"], ["c1", "c2"]);
    passes(&mut clean, sentence);
    let mut dirty = worktrees(["one", "two"], ["c1", "c2"]);
    let project = dirty.d.project.clone();
    std::fs::write(project.join("notes.md"), "leaked").expect("file");
    fails_as_wrong(&mut dirty, sentence);
}

/// The child of the role "developer" was started with `mode` as the `defaultMode` of the settings file its program was given.
fn child_given(world: &mut World, mode: &str) {
    let child = "brisk-copper-moth";
    let dir = AgentDir::of(&world.d.test, child);
    dir.create().expect("folder");
    let mut begun = start(0);
    begun["home_settings"] = json!({"permissions": {"defaultMode": mode}});
    dir.event(5, begun);
    world.workers.insert(
        child.into(),
        next_acceptance::world::Worker {
            own: false,
            orchestrator: Some(ORCHESTRATOR.into()),
            role: "developer".into(),
            terminal: None,
        },
    );
}

const TOLD_PROMPTS_OFF: &str =
    "the child runs, and its orchestrator is told that its prompts are off";

/// An orchestrator whose launch of the child was answered with `answer`, and which was then given `message` as a prompt, if any.
fn launched_with(answer: &str, message: Option<&str>) -> World {
    let answered = json!({"ev":"mcp-answered","label":"launch-brisk-copper-moth","text":answer});
    let mut events = vec![(10, answered.clone())];
    events.extend(message.map(|text| (11, received(text))));
    let mut world = world_with(ORCHESTRATOR, &events);
    world.last_launch = Some(answered);
    world.cur = ORCHESTRATOR.to_string();
    world
}

const OPENED: &str = r#"{"launched":"brisk-copper-moth"}"#;
const OPENED_PROMPTS_OFF: &str = r#"{"launched":"brisk-copper-moth","notes":["brisk-copper-moth runs with its permission prompts off: the setting allows it on the host"]}"#;

/// The answer of the launch says it. A message that says it would cost the orchestrator a turn of its own, and is no proof.
#[test]
fn that_a_childs_prompts_are_off_is_told_in_the_answer_of_the_launch_and_not_by_a_message() {
    let mut told = launched_with(OPENED_PROMPTS_OFF, None);
    child_given(&mut told, "bypassPermissions");
    passes(&mut told, TOLD_PROMPTS_OFF);

    let mut by_message = launched_with(
        OPENED,
        Some("brisk-copper-moth runs with its permission prompts off: the setting allows it on the host"),
    );
    child_given(&mut by_message, "bypassPermissions");
    fails_as_wrong(&mut by_message, TOLD_PROMPTS_OFF);
}

/// The answer says the prompts are off: the file that the child's program was given must say so, or the answer is no proof.
#[test]
fn a_child_given_a_mode_that_asks_is_not_one_whose_prompts_are_off() {
    let mut world = launched_with(OPENED_PROMPTS_OFF, None);
    child_given(&mut world, "default");
    fails_as_wrong(&mut world, TOLD_PROMPTS_OFF);
}
