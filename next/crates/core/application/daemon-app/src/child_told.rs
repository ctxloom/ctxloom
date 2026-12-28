//! What a child is told that it is one, in the system prompt of every run of it, before the role's own guidance (the Workers design,
//! "How a child learns that it is one"). Told at launch and by the program's own system prompt, not in a message, so that a clear
//! of the conversation leaves it alone. A worker that a person started is told none of this.
//!
//! The words are the Captain's, approved word for word (Workers design, "What a child is told").

/// Where a child works.
pub enum Works<'a> {
    /// A git worktree of its own, on a branch of its own.
    OwnTree { folder: &'a str, branch: &'a str },
    /// Its orchestrator's folder: its role says so, or the project has no version control.
    SameFolder { folder: &'a str },
}

/// The words a child is told, then the role's guidance after them.
pub fn child_told(worker: &str, orchestrator: &str, works: &Works<'_>, guidance: &str) -> String {
    let place = match works {
        Works::OwnTree { folder, branch } => {
            format!("You work in {folder}, your own git worktree, on branch {branch}.")
        }
        Works::SameFolder { folder } => {
            format!("You work in {folder}, which you share with {orchestrator}.")
        }
    };
    let told = format!(
        "You are {worker}, a child of {orchestrator}. Only message_send reaches {orchestrator}: send it your results, questions and blockers. Your plain answers reach nobody.\n{place}"
    );
    match guidance.is_empty() {
        true => told,
        false => format!("{told}\n\n{guidance}"),
    }
}

#[cfg(test)]
#[path = "child_told.test.rs"]
mod tests;
