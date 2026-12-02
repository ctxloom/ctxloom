use super::*;

#[test]
fn test_the_runtime_words_are_host_then_the_two_container_runtimes() {
    assert_eq!(
        runtime_words(),
        ["host", "container-rootless", "container-rootful"]
    );
}

#[test]
fn test_the_workspace_words_are_none_and_worktree() {
    assert_eq!(workspace_words(), ["none", "worktree"]);
}
