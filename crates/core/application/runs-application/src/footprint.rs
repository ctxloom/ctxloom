//! What a run's footprint allows (D-scope, design 5): the library trees and
//! paths its runner may read and write, judged on the library commands it
//! sends, and the default footprint a run is enqueued with.
//!
//! The footprint is recorded evidence on the run (`Grant.footprint`), never
//! supplied by a runner. [`judge`] is the gate's check: it normalises every
//! path lexically, finds a write grant of the command's tree whose path set
//! covers it and whose operation list names the operation, and refuses a
//! replace that carries no `base_oid` where the grant requires one. Anything
//! it cannot judge is refused: a foreign file, a move into another tree, a
//! slot purge (the janitor's), a command with no footprint to judge it by.

use library_tree::{CreateDirectory, LibraryCommand, MovePath, ReplaceFile, RunSequence, Step};
use runs::{Footprint, GrantAccess, GrantOp, TreeGrant};

/// Why a library command is outside a footprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Denied {
    /// The run has no footprint on record, or it holds no write grant of the
    /// command's tree.
    NoGrant { tree: String },
    /// The path is not one the grant's path set covers.
    PathOutside { tree: String, path: String },
    /// A path that is not a plain relative path: empty, absolute, with a
    /// `..` or `.` component, an empty one, a backslash or a NUL.
    PathNotNormal { path: String },
    /// The grant does not list the operation.
    OpNotGranted { tree: String, op: GrantOp },
    /// The grant requires the id the replace was planned on and the command
    /// carries none.
    BaseOidRequired { tree: String, path: String },
    /// Another tool's file, a move into another tree, a slot purge or a
    /// command no run may send.
    NotARunsCommand,
}

/// `path` as a plain relative path, or none: no empty component, no `.`, no
/// `..`, no absolute path, no backslash, no NUL. Lexical only: a symlink is
/// the station's to refuse.
pub fn normalised(path: &str) -> Option<String> {
    runs::normalised(path)
}

/// One place a command touches, and how.
struct Intent {
    tree: String,
    op: GrantOp,
    path: String,
    base_oid: String,
}

fn intent(tree: &str, op: GrantOp, path: &str, base_oid: &str) -> Intent {
    Intent {
        tree: tree.to_string(),
        op,
        path: path.to_string(),
        base_oid: base_oid.to_string(),
    }
}

fn replace_of(replace: &ReplaceFile, tree: &str) -> Result<Vec<Intent>, Denied> {
    if replace.foreign {
        return Err(Denied::NotARunsCommand);
    }
    Ok(vec![intent(
        tree,
        GrantOp::ReplaceFile,
        &replace.path,
        &replace.base_oid,
    )])
}

fn create_of(create: &CreateDirectory, tree: &str) -> Vec<Intent> {
    vec![intent(tree, GrantOp::CreateDirectory, &create.path, "")]
}

fn move_of(moved: &MovePath, tree: &str) -> Result<Vec<Intent>, Denied> {
    if !moved.to_tree.is_empty() {
        return Err(Denied::NotARunsCommand);
    }
    Ok(vec![
        intent(tree, GrantOp::MovePath, &moved.from, ""),
        intent(tree, GrantOp::MovePath, &moved.to, ""),
    ])
}

/// The tree a step is judged on: its own name when it has one, which must
/// then be a tree the run holds a write grant on and the sequence's own.
fn step_tree<'a>(step_name: &'a str, sequence: &'a str) -> &'a str {
    if step_name.is_empty() {
        sequence
    } else {
        step_name
    }
}

fn sequence_of(sequence: &RunSequence) -> Result<Vec<Intent>, Denied> {
    if sequence.steps.is_empty() || !sequence.foreign.is_empty() {
        return Err(Denied::NotARunsCommand);
    }
    let mut found = Vec::new();
    for step in &sequence.steps {
        found.extend(step_of(step, &sequence.name)?);
    }
    Ok(found)
}

fn step_of(step: &Step, sequence: &str) -> Result<Vec<Intent>, Denied> {
    match step {
        Step {
            replace: Some(replace),
            create: None,
            trash: None,
            r#move: None,
            purge: None,
        } => replace_of(replace, step_tree(&replace.name, sequence)),
        Step {
            create: Some(create),
            replace: None,
            trash: None,
            r#move: None,
            purge: None,
        } => Ok(create_of(create, step_tree(&create.name, sequence))),
        Step {
            trash: Some(trash),
            replace: None,
            create: None,
            r#move: None,
            purge: None,
        } => Ok(vec![intent(
            step_tree(&trash.name, sequence),
            GrantOp::TrashPath,
            &trash.path,
            "",
        )]),
        Step {
            r#move: Some(moved),
            replace: None,
            create: None,
            trash: None,
            purge: None,
        } => move_of(moved, step_tree(&moved.name, sequence)),
        // A slot purge is the janitor's, and a step that is none or several
        // is no step.
        _ => Err(Denied::NotARunsCommand),
    }
}

fn intents_of(command: &LibraryCommand) -> Result<Vec<Intent>, Denied> {
    match command {
        LibraryCommand::ReplaceFile(replace) => replace_of(replace, &replace.name),
        LibraryCommand::CreateDirectory(create) => Ok(create_of(create, &create.name)),
        LibraryCommand::TrashPath(trash) => Ok(vec![intent(
            &trash.name,
            GrantOp::TrashPath,
            &trash.path,
            "",
        )]),
        LibraryCommand::MovePath(moved) => move_of(moved, &moved.name),
        LibraryCommand::RunSequence(sequence) => sequence_of(sequence),
        _ => Err(Denied::NotARunsCommand),
    }
}

/// Whether the path set `paths` covers `path`: an entry ending in `/` covers
/// what is below it, any other entry that one file.
fn covers(paths: &[String], path: &str) -> bool {
    paths.iter().any(|entry| match entry.strip_suffix('/') {
        Some(_) => path.starts_with(entry.as_str()),
        None => path == entry,
    })
}

fn judged(footprint: Option<&Footprint>, touched: &Intent) -> Result<(), Denied> {
    let tree = touched.tree.clone();
    let Some(path) = normalised(&touched.path) else {
        return Err(Denied::PathNotNormal {
            path: touched.path.clone(),
        });
    };
    let writes: Vec<&TreeGrant> = footprint
        .into_iter()
        .flat_map(|footprint| footprint.trees.iter())
        .filter(|grant| grant.tree == tree && grant.access == GrantAccess::Write)
        .collect();
    if writes.is_empty() {
        return Err(Denied::NoGrant { tree });
    }
    let covering: Vec<&&TreeGrant> = writes
        .iter()
        .filter(|grant| covers(&grant.paths, &path))
        .collect();
    if covering.is_empty() {
        return Err(Denied::PathOutside { tree, path });
    }
    let listing: Vec<&&&TreeGrant> = covering
        .iter()
        .filter(|grant| grant.ops.contains(&touched.op))
        .collect();
    if listing.is_empty() {
        return Err(Denied::OpNotGranted {
            tree,
            op: touched.op,
        });
    }
    let unplanned = touched.op == GrantOp::ReplaceFile && touched.base_oid.is_empty();
    if unplanned && listing.iter().all(|grant| grant.etag_required) {
        return Err(Denied::BaseOidRequired { tree, path });
    }
    Ok(())
}

/// The tree `command` is for, by its name: the stream its cover must name.
pub(crate) fn tree_of(command: &LibraryCommand) -> Option<&str> {
    match command {
        LibraryCommand::ReplaceFile(c) => Some(&c.name),
        LibraryCommand::CreateDirectory(c) => Some(&c.name),
        LibraryCommand::TrashPath(c) => Some(&c.name),
        LibraryCommand::MovePath(c) => Some(&c.name),
        LibraryCommand::RunSequence(c) => Some(&c.name),
        _ => None,
    }
}

/// Whether `footprint` allows `command`: every place it touches is judged,
/// and one refused refuses the command whole.
pub fn judge(footprint: Option<&Footprint>, command: &LibraryCommand) -> Result<(), Denied> {
    let touched = intents_of(command)?;
    touched
        .iter()
        .try_for_each(|touched| judged(footprint, touched))?;
    // A step that names a tree of its own must be the sequence's: the
    // aggregate of the sequence's tree decides what its steps do.
    if let LibraryCommand::RunSequence(sequence) = command {
        let elsewhere = touched.iter().any(|touched| touched.tree != sequence.name);
        if elsewhere {
            return Err(Denied::NotARunsCommand);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "footprint.test.rs"]
mod tests;
