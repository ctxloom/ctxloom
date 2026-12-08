//! What each write answers, as data: the shapes are the JSON the commands
//! print (Go's `--format json`, field for field, in its order), and the text
//! forms are written from the same values. A command Go answers in text only
//! (its format debt) has data for the text and no JSON shape.

use serde::Serialize;

fn no_text(s: &str) -> bool {
    s.is_empty()
}

fn no_items<T>(items: &[T]) -> bool {
    items.is_empty()
}

/// A remove that did not apply: what would go, and the command that applies
/// it. Nothing was removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    /// Always `preview`.
    pub status: String,
    /// Always false: nothing was applied.
    pub applied: bool,
    pub target: String,
    #[serde(skip_serializing_if = "no_items")]
    pub detail: Vec<String>,
    pub apply: String,
    /// What a run would be refused on once the target is gone (a bundle
    /// removal's, owner ruling 2026-11-19); empty for every other removal.
    #[serde(skip_serializing_if = "no_items")]
    pub dependents: Vec<Dependent>,
}

/// A profile or an agent that includes a bundle being removed: its run is
/// refused once the bundle is gone, until it is edited.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Dependent {
    pub kind: DependentKind,
    /// The profile as a profile's `parents` names it (a project profile
    /// bare, another bundle's `<bundle>#profiles/<name>`), or the agent's
    /// name.
    pub name: String,
}

/// What kind of thing a [`Dependent`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DependentKind {
    Profile,
    Agent,
}

impl DependentKind {
    /// The word a person reads it by.
    pub fn word(self) -> &'static str {
        match self {
            DependentKind::Profile => "profile",
            DependentKind::Agent => "agent",
        }
    }
}

impl Preview {
    /// The preview of removing `target`, naming `apply` as the command that does.
    pub fn of(target: String, detail: Vec<String>, apply: String) -> Preview {
        Preview {
            status: "preview".to_string(),
            applied: false,
            target,
            detail,
            apply,
            dependents: Vec::new(),
        }
    }
}

/// A remove: the preview, or the removal done.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Removal<T> {
    Preview(Preview),
    Done(T),
}

/// `agent edit --engine` that would give up something the old engine
/// carried, without `--yes`: what would be given up, and the command that
/// applies it. Nothing was written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SwapPreview {
    /// Always `preview`.
    pub status: String,
    /// Always false: nothing was applied.
    pub applied: bool,
    pub agent: String,
    /// The engine the agent is on.
    pub from: String,
    /// The engine the edit moves it to.
    pub to: String,
    /// What `to` cannot carry that `from` did.
    pub not_carried: Vec<crate::NotCarried>,
    pub apply: String,
}

impl SwapPreview {
    pub fn of(
        agent: &str,
        from: &str,
        to: &str,
        not_carried: Vec<crate::NotCarried>,
        apply: String,
    ) -> SwapPreview {
        SwapPreview {
            status: "preview".to_string(),
            applied: false,
            agent: agent.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            not_carried,
            apply,
        }
    }
}

/// `agent edit`: the swap's preview, or the binding written.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum AgentWritten {
    Preview(SwapPreview),
    Done(crate::AgentRow),
}

/// `bundle create`.
#[derive(Clone, Debug, Serialize)]
pub struct BundleCreated {
    pub status: String,
    pub name: String,
    pub path: String,
}

/// `bundle edit`: `updated`, or `no_changes`.
#[derive(Clone, Debug, Serialize)]
pub struct BundleEdited {
    pub status: String,
    pub name: String,
    #[serde(skip_serializing_if = "no_items")]
    pub changes: Vec<String>,
    #[serde(skip_serializing_if = "no_text")]
    pub path: String,
}

/// `bundle remove --yes`.
#[derive(Clone, Debug, Serialize)]
pub struct BundleRemoved {
    pub status: String,
    pub name: String,
    pub path: String,
}

/// `bundle export`.
#[derive(Clone, Debug, Serialize)]
pub struct BundleExported {
    pub status: String,
    pub name: String,
    pub source: String,
    pub dest: String,
}

/// A local `bundle move` into another project (step 10b U9): where the
/// bundle's manifest was, as shown, and the directory it lands at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BundleMoved {
    pub name: String,
    pub source: String,
    pub dest: String,
}

/// `bundle import`.
#[derive(Clone, Debug, Serialize)]
pub struct BundleImported {
    pub status: String,
    pub source: String,
    pub dest: String,
    pub version: String,
    pub fragments: u64,
    pub commands: u64,
    pub mcp: u64,
}

/// `fragment create` and `command create`.
#[derive(Clone, Debug, Serialize)]
pub struct ItemCreated {
    pub status: String,
    pub bundle: String,
    pub name: String,
    pub path: String,
    /// `fragment` or `command`, for the text.
    #[serde(skip)]
    pub kind: String,
    /// The bundle was made for the item (`create <bundle>#...` into a
    /// bundle nobody had).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bundle_created: bool,
}

/// `fragment remove --yes` and `command remove --yes`.
#[derive(Clone, Debug, Serialize)]
pub struct ItemRemoved {
    pub status: String,
    pub bundle: String,
    pub name: String,
    pub path: String,
    #[serde(skip)]
    pub kind: String,
}

/// `fragment edit` and `command edit`: `updated`, or `unchanged`.
#[derive(Clone, Debug, Serialize)]
pub struct ItemEdited {
    pub status: String,
    pub bundle: String,
    pub name: String,
    pub path: String,
    /// Whether the distilled form was refreshed.
    pub distilled: bool,
    #[serde(skip)]
    pub kind: String,
    /// The reference the user typed, for the advice that names it.
    #[serde(skip)]
    pub reference: String,
    /// `--no-distill` skipped a distillation the item would have had.
    #[serde(skip)]
    pub distill_skipped: bool,
}

/// `skill create`.
#[derive(Clone, Debug, Serialize)]
pub struct SkillCreated {
    pub status: String,
    pub bundle: String,
    pub name: String,
    pub dir: String,
}

/// `skill remove --yes`.
#[derive(Clone, Debug, Serialize)]
pub struct SkillRemoved {
    pub status: String,
    pub bundle: String,
    pub name: String,
    pub dir: String,
}

/// `skill export`.
#[derive(Clone, Debug, Serialize)]
pub struct SkillExported {
    pub name: String,
    pub zip_path: String,
    pub bytes: u64,
}

/// `skill import`.
#[derive(Clone, Debug, Serialize)]
pub struct SkillImported {
    pub status: String,
    pub bundle: String,
    pub name: String,
    pub dir: String,
    pub file_count: u64,
}

/// `mcp server set`: `created`, or `updated`.
#[derive(Clone, Debug, Serialize)]
pub struct McpSet {
    pub status: String,
    pub bundle: String,
    pub name: String,
    pub path: String,
}

/// `mcp server edit`: what it said (text only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpEdited {
    Unchanged,
    Updated { name: String, bundle: String },
}

/// `profile create` (text only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileCreated {
    pub name: String,
    pub parents: Vec<String>,
    pub bundles: Vec<String>,
    pub path: String,
}

/// `profile edit` (text only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileModified {
    pub name: String,
    pub changes: Vec<String>,
}

/// `profile edit` (text only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileEdited {
    Unchanged,
    Updated { path: String },
}

/// `profile export` (text only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileExported {
    pub source: String,
    pub dest: String,
}

/// `profile import` (text only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileImported {
    pub source: String,
    pub dest: String,
}

/// `profile remove --yes`.
#[derive(Clone, Debug, Serialize)]
pub struct ProfileRemoved {
    pub status: String,
    pub profile: String,
}

/// `agent default <name>`: the agent now bound, and whether it is defined
/// yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultAgent {
    pub name: String,
    pub defined: bool,
}

/// `agent remove --yes`.
#[derive(Clone, Debug, Serialize)]
pub struct AgentRemoved {
    pub status: String,
    pub name: String,
}

/// `companion add`.
#[derive(Clone, Debug, Serialize)]
pub struct CompanionAdded {
    pub name: String,
    /// The program its name stands for, which answered the probe.
    pub program: String,
    /// Whether the registration is new; false when it was registered
    /// already (and is left as it was, its state too).
    pub added: bool,
}

/// `companion enable|disable` (OD-9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompanionStateSet {
    pub name: String,
    /// The program its name stands for.
    pub program: String,
    /// The state it is in now.
    pub state: library::companion::State,
    /// Whether the state changed; false when it was so already.
    pub changed: bool,
}

/// `companion remove --yes`.
#[derive(Clone, Debug, Serialize)]
pub struct CompanionRemoved {
    pub name: String,
    pub removed: bool,
}

/// `config edit`, served (step 10b U3): the layer edited, and whether the
/// editor changed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigEdited {
    pub path: String,
    pub changed: bool,
}

/// What a re-run of `init`'s gitignore step did (step 10c U5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitignoreInstalled {
    /// The `.ctxloom` the file is in.
    pub app_dir: String,
    /// Whether it was written: it was not what ctxloom writes.
    pub written: bool,
}

/// What a first init's scaffold came to (step 10c U6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInitialized {
    /// The project's `.ctxloom`.
    pub app_dir: String,
    /// It was there already with its config: nothing was written.
    pub existed: bool,
    /// The files of the scaffold a directory that is there lacks, its
    /// config among them: init makes the project in what a failed command
    /// left, one file a call. Empty for a new directory and for a project.
    pub missing: Vec<String>,
}
