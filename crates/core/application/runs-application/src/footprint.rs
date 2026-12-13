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

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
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
    /// The command was sent to the stream of a tree other than the one it
    /// names.
    WrongStream { tree: String },
    /// A station sent a library command as itself: a station reaches a run's
    /// trees only by acting for that run.
    ActingRequired,
}

/// What a runner does next after a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenialClass {
    /// Ask for the grant (`RequestGrant`).
    Ask,
    /// Plan again on the file's current id and send it with that base.
    Replan,
    /// Never send it.
    Never,
}

impl Denied {
    /// What the runner does next: ask, plan again, or never send it.
    pub fn class(&self) -> DenialClass {
        match self {
            Denied::NoGrant { .. } | Denied::PathOutside { .. } | Denied::OpNotGranted { .. } => {
                DenialClass::Ask
            }
            Denied::BaseOidRequired { .. } => DenialClass::Replan,
            Denied::PathNotNormal { .. }
            | Denied::NotARunsCommand
            | Denied::WrongStream { .. }
            | Denied::ActingRequired => DenialClass::Never,
        }
    }
}

/// The word of a library operation, as a refusal says it.
fn op_word(op: GrantOp) -> &'static str {
    match op {
        GrantOp::ReplaceFile => "replace-file",
        GrantOp::CreateDirectory => "create-directory",
        GrantOp::TrashPath => "trash-path",
        GrantOp::MovePath => "move-path",
    }
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for Denied {}

/// Each refusal has a stable code, so a runner can tell what to do next:
/// `no-grant`, `path-outside` and `op-not-granted` are answered by asking
/// (`RequestGrant`); `base-oid-required` by planning again on the file's
/// current id; `path-not-normal`, `not-a-runs-command` and `wrong-stream` by
/// never sending it.
impl Diagnostic for Denied {
    fn code(&self) -> &str {
        match self {
            Denied::NoGrant { .. } => code!("footprint-no-grant"),
            Denied::PathOutside { .. } => code!("footprint-path-outside"),
            Denied::PathNotNormal { .. } => code!("footprint-path-not-normal"),
            Denied::OpNotGranted { .. } => code!("footprint-op-not-granted"),
            Denied::BaseOidRequired { .. } => code!("footprint-base-oid-required"),
            Denied::NotARunsCommand => code!("footprint-not-a-runs-command"),
            Denied::WrongStream { .. } => code!("footprint-wrong-stream"),
            Denied::ActingRequired => code!("footprint-acting-required"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Denied::NoGrant { tree } | Denied::WrongStream { tree } => {
                vec![("tree", tree.as_str().into())]
            }
            Denied::PathOutside { tree, path } | Denied::BaseOidRequired { tree, path } => vec![
                ("tree", tree.as_str().into()),
                ("path", path.as_str().into()),
            ],
            Denied::PathNotNormal { path } => vec![("path", path.as_str().into())],
            Denied::OpNotGranted { tree, op } => {
                vec![("tree", tree.as_str().into()), ("op", op_word(*op).into())]
            }
            Denied::NotARunsCommand | Denied::ActingRequired => Vec::new(),
        }
    }
}

/// One value of every refusal, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn denied_samples() -> Vec<Box<dyn Diagnostic>> {
    let tree = || "users/me/library".to_string();
    let path = || "content/a.md".to_string();
    vec![
        Box::new(Denied::NoGrant { tree: tree() }),
        Box::new(Denied::PathOutside {
            tree: tree(),
            path: path(),
        }),
        Box::new(Denied::PathNotNormal {
            path: "content/../a.md".to_string(),
        }),
        Box::new(Denied::OpNotGranted {
            tree: tree(),
            op: GrantOp::TrashPath,
        }),
        Box::new(Denied::BaseOidRequired {
            tree: tree(),
            path: path(),
        }),
        Box::new(Denied::NotARunsCommand),
        Box::new(Denied::WrongStream { tree: tree() }),
        Box::new(Denied::ActingRequired),
    ]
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
pub fn covers(paths: &[String], path: &str) -> bool {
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

/// Why the step done `payload` carries cannot be recorded under the write
/// `grants` of its tree: a path it observed that none covers, or that is not
/// plain. None for any other fact, or a step done within the grants.
pub(crate) fn observed_denial(
    grants: &[&TreeGrant],
    payload: &angzarr_embedded::Any,
) -> Option<Denied> {
    use angzarr_embedded::markup::DomainMessage;
    type DoneWire = <library_tree::RecordStepDone as DomainMessage>::Wire;
    if payload.type_url != <DoneWire as prost::Name>::type_url() {
        return None;
    }
    let done: DoneWire = prost::Message::decode(payload.value.as_ref()).ok()?;
    let tree = grants.first()?.tree.clone();
    done.observed.iter().find_map(|seen| {
        let Some(path) = normalised(&seen.path) else {
            return Some(Denied::PathNotNormal {
                path: seen.path.clone(),
            });
        };
        let covered = grants.iter().any(|grant| covers(&grant.paths, &path));
        (!covered).then(|| Denied::PathOutside {
            tree: tree.clone(),
            path,
        })
    })
}

/// Whether the footprint holds a write grant on `tree`, any path.
fn writes_tree(footprint: Option<&Footprint>, tree: &str) -> Result<(), Denied> {
    let writes = footprint
        .into_iter()
        .flat_map(|footprint| footprint.trees.iter())
        .any(|grant| grant.tree == tree && grant.access == GrantAccess::Write);
    match writes {
        true => Ok(()),
        false => Err(Denied::NoGrant {
            tree: tree.to_string(),
        }),
    }
}

/// The tree `command` is for, by its name: the stream its cover must name.
pub(crate) fn tree_of(command: &LibraryCommand) -> Option<&str> {
    match command {
        LibraryCommand::ReplaceFile(c) => Some(&c.name),
        LibraryCommand::CreateDirectory(c) => Some(&c.name),
        LibraryCommand::TrashPath(c) => Some(&c.name),
        LibraryCommand::MovePath(c) => Some(&c.name),
        LibraryCommand::RunSequence(c) => Some(&c.name),
        LibraryCommand::AbandonIntent(c) => Some(&c.name),
        _ => None,
    }
}

/// The library's pathspec, relative to a tree's `.ctxloom`: what a run's own
/// tree is writable across (`library_tree::in_library` is its predicate).
const PATHSPEC: [&str; 4] = ["config.yaml", "remotes.yaml", "lock.yaml", "content/"];

/// The name of the predefined home write for a distill run's own target.
pub const DISTILL_TARGET: &str = "distill-target";

/// One entry of the predefined home write set: how the default footprint is
/// populated, never a second gate (design 5, D-home-set).
pub struct HomeWrite {
    pub name: &'static str,
    pub ops: &'static [GrantOp],
    /// A change count per run.
    pub max_changes: u32,
}

impl HomeWrite {
    /// The words of the operations the entry allows, as a refusal says them.
    pub fn op_words(&self) -> Vec<&'static str> {
        self.ops.iter().map(|op| op_word(*op)).collect()
    }
}

/// The set, declared in code and nowhere a run can write (a library file, a
/// profile, `config.yaml`): C1 only, a distill run's own target, replace
/// only. Any later entry is a code change.
pub const HOME_WRITE_SET: [HomeWrite; 1] = [HomeWrite {
    name: DISTILL_TARGET,
    ops: &[GrantOp::ReplaceFile],
    max_changes: 1,
}];

/// The one file a distill run's recorded request names: the evidence the
/// evidence-bound entry resolves from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DistillTarget {
    pub tree: String,
    pub path: String,
    /// The content id the distilled form had at the ask; empty: not there.
    pub base_oid: String,
}

/// What an enqueuing station evidences for a run's footprint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FootprintEvidence {
    /// The tree of the run's own checkout, when it is known: writable.
    pub own_tree: Option<String>,
    /// The recorded distill request, for a distill run.
    pub distill: Option<DistillTarget>,
}

fn pathspec() -> Vec<String> {
    PATHSPEC.iter().map(ToString::to_string).collect()
}

/// The entry of `entry` resolved from `evidence`: none when the evidence it
/// is bound to is absent or names a path that is not plain.
fn resolved(entry: &HomeWrite, evidence: &FootprintEvidence) -> Option<TreeGrant> {
    match entry.name {
        DISTILL_TARGET => {
            let target = evidence.distill.as_ref()?;
            let path = normalised(&target.path).filter(|path| !path.ends_with('/'))?;
            Some(TreeGrant {
                tree: target.tree.clone(),
                paths: vec![path],
                access: GrantAccess::Write,
                ops: entry.ops.to_vec(),
                etag_required: !target.base_oid.is_empty(),
                max_changes: entry.max_changes,
                origin: format!("predefined:{}", entry.name),
            })
        }
        _ => None,
    }
}

/// The footprint a run is enqueued with: write on its own tree where known,
/// read on the home library, plus each predefined entry the user has not
/// disabled (`disabled`, entry names) resolved from `evidence`.
pub fn footprint_for(evidence: &FootprintEvidence, disabled: &[String]) -> Footprint {
    let mut trees = Vec::new();
    if let Some(own) = &evidence.own_tree {
        trees.push(TreeGrant {
            tree: own.clone(),
            paths: pathspec(),
            access: GrantAccess::Write,
            ops: vec![
                GrantOp::ReplaceFile,
                GrantOp::CreateDirectory,
                GrantOp::TrashPath,
                GrantOp::MovePath,
            ],
            etag_required: false,
            max_changes: 0,
            origin: "default".to_string(),
        });
    }
    trees.push(TreeGrant {
        tree: library_tree::HOME_TREE.to_string(),
        paths: pathspec(),
        access: GrantAccess::Read,
        ops: Vec::new(),
        etag_required: false,
        max_changes: 0,
        origin: "default".to_string(),
    });
    trees.extend(
        HOME_WRITE_SET
            .iter()
            .filter(|entry| !disabled.iter().any(|name| name == entry.name))
            .filter_map(|entry| resolved(entry, evidence)),
    );
    Footprint { trees }
}

/// How a container run's mount of the home library is made (D-container-grant):
/// a mount is fixed at the launch, so it is derived from the footprint the run
/// is enqueued with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeMount {
    /// No home write entry: the repo is mounted read-only.
    ReadOnly,
    /// The repo's `.git` is writable, and the working paths of these entries.
    Writable { paths: Vec<String> },
}

/// The home library's mount mode, from `footprint`: read-only unless it holds
/// a write on the home tree.
pub fn home_mount(footprint: Option<&Footprint>) -> HomeMount {
    let mut paths: Vec<String> = footprint
        .into_iter()
        .flat_map(|footprint| footprint.trees.iter())
        .filter(|grant| grant.tree == library_tree::HOME_TREE && grant.access == GrantAccess::Write)
        .flat_map(|grant| grant.paths.iter().cloned())
        .collect();
    paths.sort();
    paths.dedup();
    match paths.is_empty() {
        true => HomeMount::ReadOnly,
        false => HomeMount::Writable { paths },
    }
}

/// Whether `footprint` allows `command`: every place it touches is judged,
/// and one refused refuses the command whole.
pub fn judge(footprint: Option<&Footprint>, command: &LibraryCommand) -> Result<(), Denied> {
    // Putting an intent of a tree it writes to the aggregate as abandoned
    // names no path: it needs the write grant alone.
    if let LibraryCommand::AbandonIntent(abandon) = command {
        return writes_tree(footprint, &abandon.name);
    }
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
