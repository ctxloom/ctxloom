# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

worktree-git-unadoptable = { $path } already exists but cannot be shown to be this agent's own checkout on { $branch } ({ $why }); it is not adopted, and the run is not moved elsewhere
worktree-git-unadoptable-fix = inspect { $path } by hand: if it is this agent's work, check out { $branch } there; otherwise remove it (git worktree remove) and resume the agent again
worktree-git-unreadable = cannot read { $path }: { $why }
worktree-git-git-timed-out = git { $command } did not finish within { $timeout } and was killed
worktree-git-git-timed-out-fix = check that the repository is reachable and that no other git process holds it (a stale index.lock, a hung hook or a stalled network mount), then run again
worktree-git-library-vcs = the library's version control could not { $operation } ({ $why })
worktree-git-library-vcs-fix = check that the library repository is intact and that no other git process holds it, then run again
worktree-git-tree-locked = { $tree } is being recorded into by another step ({ $why })
worktree-git-tree-locked-fix = wait for it to finish, then run the command again
worktree-git-step-changed = { $path } no longer holds what this change wrote (another change replaced it), so it was not recorded as this change's revision
worktree-git-step-changed-fix = nothing is lost: the other change records the file as it holds it
worktree-git-head-moved = another change was recorded in { $tree } while this one was being made, so this one was not recorded as a revision
worktree-git-mode-unknown = a file moved out of { $tree } was not recorded where it arrived: { $tree } is no repository ctxloom owns, so there is no record of whether it was executable
worktree-git-mode-unknown-fix = nothing is lost: the file is where it was moved to; its mode is as it was
worktree-git-head-moved-fix = nothing is lost: the files are in the tree; run the command again to record them
