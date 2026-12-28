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

/// The launch was answered and the child is ready, and the notice is a message that the orchestrator's agent takes when it next
/// takes a prompt: the step waits for it. It is written once the step is waiting (its bell is listened on), never before.
#[test]
fn the_notice_that_a_childs_prompts_are_off_is_waited_for_when_it_comes_after_the_launch_was_answered(
) {
    let mut world = world_with(
        ORCHESTRATOR,
        &[(
            10,
            json!({"ev":"mcp-answered","label":"launch-brisk-copper-moth","text":"opened brisk-copper-moth"}),
        )],
    );
    world.last_launch = Some(
        json!({"ev":"mcp-answered","label":"launch-brisk-copper-moth","text":"opened brisk-copper-moth"}),
    );
    world.cur = ORCHESTRATOR.to_string();
    child_given(&mut world, "bypassPermissions");
    let (watchers, dir) = (
        AgentDir::of(&world.d.test, ORCHESTRATOR).watchers(),
        AgentDir::of(&world.d.test, ORCHESTRATOR),
    );
    let told = std::thread::spawn(move || {
        while std::fs::read_dir(&watchers).map_or(0, Iterator::count) == 0 {
            std::thread::yield_now();
        }
        dir.event(
            10,
            received("brisk-copper-moth runs with its permission prompts off: the setting allows it on the host"),
        );
    });
    passes(&mut world, TOLD_PROMPTS_OFF);
    told.join().expect("the writer");
}

/// The notice says the prompts are off: the file that the child's program was given must say so, or the notice is no proof.
#[test]
fn a_child_given_a_mode_that_asks_is_not_one_whose_prompts_are_off() {
    let mut world = world_with(
        ORCHESTRATOR,
        &[
            (
                10,
                json!({"ev":"mcp-answered","label":"launch-brisk-copper-moth","text":"opened brisk-copper-moth"}),
            ),
            (
                11,
                received(
                    "brisk-copper-moth runs with its permission prompts off: the setting allows it",
                ),
            ),
        ],
    );
    world.last_launch = Some(
        json!({"ev":"mcp-answered","label":"launch-brisk-copper-moth","text":"opened brisk-copper-moth"}),
    );
    world.cur = ORCHESTRATOR.to_string();
    child_given(&mut world, "default");
    fails_as_wrong(&mut world, TOLD_PROMPTS_OFF);
}
