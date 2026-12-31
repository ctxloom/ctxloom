//! Files that an agent made are read without following a link. The agent writes in the folders it works in and in its own home; a link
//! that it puts where ctxloom reads (the conversation file, or a folder on the way to it) would make ctxloom read what the link names:
//! a secret of the person's, not a file of the agent. So the way from the folder that ctxloom made down to the file is looked at, link
//! by link, before the read, and a link refuses the read and is named.
//!
//! The look and the read are two calls (`file_system::Fs` has no open that refuses a link), so a link put between them is followed once.
//! `[inferred]` That window is the agent's own speed against ours; the container's wall, not this, keeps a hostile agent from the files
//! of the person.

use std::path::Path;

use file_system::{Fs, Kind};
use program_ports::AgentProgram;

use crate::error::NextError;

/// Whether the way from `base` (a folder that ctxloom made) down to `path` holds a link, in a folder or in the file: the first one found,
/// named. What is not there is no link: the read says that it is not there.
pub fn clear(fs: &dyn Fs, base: &Path, path: &Path) -> Result<(), NextError> {
    let Ok(below) = path.strip_prefix(base) else {
        // Not under the folder ctxloom made: nothing to judge by, and nothing of an agent's.
        return Ok(());
    };
    let mut at = base.to_path_buf();
    for part in below.components() {
        at.push(part);
        match fs.symlink_metadata(&at) {
            Ok(meta) if meta.kind == Kind::Symlink => {
                return Err(NextError::ConversationLink {
                    link: at.display().to_string(),
                });
            }
            Ok(_) => {}
            Err(_) => return Ok(()),
        }
    }
    Ok(())
}

/// [`clear`], and when it refuses, the refusal said on the runner's own log, in words that name the link.
pub fn clear_or_say(fs: &dyn Fs, base: &Path, path: &Path) -> bool {
    match clear(fs, base, path) {
        Ok(()) => true,
        Err(refused) => {
            eprintln!(
                "runner: {}",
                worker_cli::plain::line(&crate::messages::say(&refused))
            );
            false
        }
    }
}

/// The guidance that a conversation of `program` was begun with, as its own file holds it: the file is the agent's, so a link in it or
/// on the way to it from `home` is not followed (the read is refused, and says which link).
#[allow(
    dead_code,
    reason = "reads a conversation by its own file; the old runner used it and the children and the resume of an own worker will"
)]
pub fn system_prompt_of(
    program: &dyn AgentProgram,
    fs: &dyn Fs,
    home: &Path,
    folder: &str,
    conversation: &str,
) -> Option<String> {
    let file = program.conversation_file(home, folder, conversation)?;
    clear_or_say(fs, home, &file)
        .then(|| program.system_prompt_of(fs, home, folder, conversation))
        .flatten()
}

/// The folder of a run, as the program names its conversations by it: the working directory without a trailing separator. A folder
/// that ends in one (the daemon's tree path does) is named by the program as the one without, and its conversation is not found.
#[allow(
    dead_code,
    reason = "reads a conversation by its own file; the old runner used it and the children and the resume of an own worker will"
)]
pub fn program_folder(folder: &str) -> std::path::PathBuf {
    Path::new(folder).components().collect()
}

#[cfg(test)]
#[path = "links.test.rs"]
mod tests;

#[cfg(test)]
#[path = "links_conversations.test.rs"]
mod conversation_tests;
