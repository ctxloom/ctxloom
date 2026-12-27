//! What a child is told that it is one, in the system prompt of every run of it, before the role's own guidance (the Seats design,
//! "How a child learns that it is one"). Told at launch and by the program's own system prompt, not in a message, so that a clear
//! of the conversation leaves it alone. A seat that a person started is told none of this.
//!
//! [inferred] The words, which are short and say only what is so of the tools that exist (`agent-tools/tools`): its own name and its
//! orchestrator's; that its answer at the end of a turn is sent to nobody (the turn's answer is recorded in the seat, and nothing
//! sends it on: `a_childs_plain_answer_reaches_nobody_by_itself`); that it reports with `message_send`, which is also how it asks
//! (`message_send.md`: "a child has no way to ask the human a question itself"); and where it works.

/// Where a child works.
pub enum Works<'a> {
    /// A git worktree of its own, on a branch of its own.
    OwnTree { folder: &'a str, branch: &'a str },
    /// Its orchestrator's folder: its role says so, or the project has no version control.
    SameFolder { folder: &'a str },
}

/// The words a child is told, then the role's guidance after them.
pub fn child_told(seat: &str, orchestrator: &str, works: &Works<'_>, guidance: &str) -> String {
    let place = match works {
        Works::OwnTree { folder, branch } => {
            format!("You work in {folder}, a git worktree of your own, on the branch {branch}.")
        }
        Works::SameFolder { folder } => format!(
            "You work in {folder}, the same folder as {orchestrator}: no worktree of your own separates your files from its."
        ),
    };
    let told = format!(
        "You are {seat}, a child seat of ctxloom. {orchestrator} started you and is your orchestrator.\n\
         What you answer at the end of a turn is not sent to {orchestrator} or to anybody. To report a result, ask a question or say that you are blocked, send {orchestrator} a message with the message_send tool (`to`: {orchestrator}). You have no way to ask the person anything yourself: ask {orchestrator} the same way.\n\
         {place}"
    );
    match guidance.is_empty() {
        true => told,
        false => format!("{told}\n\n{guidance}"),
    }
}
