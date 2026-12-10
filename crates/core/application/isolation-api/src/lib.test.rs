use super::*;

/// The runtime vocabulary offered to users is exactly host plus the two container runtimes, in that order.
#[test]
fn test_the_runtime_words_are_host_then_the_two_container_runtimes() {
    assert_eq!(
        runtime_words(),
        ["host", "container-rootless", "container-rootful"]
    );
}

/// The workspace vocabulary offered to users is exactly none and worktree.
#[test]
fn test_the_workspace_words_are_none_and_worktree() {
    assert_eq!(workspace_words(), ["none", "worktree"]);
}
