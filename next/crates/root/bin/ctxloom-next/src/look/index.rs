//! What the library knows of an item beyond its name: where its file stands, its id, its tags, what it runs. Read from the catalog that
//! `library-application` hands over (`Materials`), with the ids that `gives` makes for the loadout, so that an item listed here carries the
//! id that the record of a run holds for it.

use std::path::{Path, PathBuf};

use ctxloom_ports::ContentRepo;
use file_system::Fs;
use library::catalog::Entry;
use library::tokens;
use library_application::Materials;
use loadout::{Item, Kind, State};

use super::shape::{self, Shown};

/// The catalog and the places of its bundles.
pub(crate) struct Index<'a> {
    materials: &'a Materials,
    /// The bundles of the loadout's input, in the order of the catalog's entries.
    pieces: Vec<loadout::Bundle>,
    dirs: Vec<PathBuf>,
    fs: &'a dyn Fs,
}

/// A kind of item as the shape names it, and where its file lies below the bundle.
fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Fragment => "fragment",
        Kind::Command => "command",
        Kind::Skill => "skill",
        Kind::Server => "server",
        Kind::Hook => "hook",
        Kind::Bundle => "bundle",
        Kind::Profile => "profile",
        Kind::Tag => "tag",
    }
}

fn file_below(kind: Kind, name: &str) -> Option<String> {
    match kind {
        Kind::Fragment => Some(format!("fragments/{name}.md")),
        Kind::Command => Some(format!("prompts/{name}.md")),
        Kind::Skill => Some(format!("skills/{name}/SKILL.md")),
        Kind::Server => Some(format!("mcp/{name}.yaml")),
        // A hook is named `event/name`, and lies at `hooks/event/name.yaml`.
        Kind::Hook => Some(format!("hooks/{name}.yaml")),
        _ => None,
    }
}

impl<'a> Index<'a> {
    pub fn of(
        materials: &'a Materials,
        bundle_dir: &dyn Fn(&str) -> PathBuf,
        fs: &'a dyn Fs,
    ) -> Index<'a> {
        let (input, _) = crate::gives::input_of(materials);
        let dirs = materials
            .catalog
            .entries()
            .iter()
            .map(|entry| bundle_dir(&entry.name))
            .collect();
        Index {
            materials,
            pieces: input.bundles,
            dirs,
            fs,
        }
    }

    /// The bundle a reference names, as the library spells it (`ctxloom+local:house`, or the plain name), with its pieces and its place.
    fn bundle(&self, ask: &str) -> Option<(&Entry, &loadout::Bundle, &Path)> {
        let entry = self.materials.catalog.lookup(ask).ok()?;
        let at = self
            .materials
            .catalog
            .entries()
            .iter()
            .position(|e| e.name == entry.name)?;
        Some((entry, self.pieces.get(at)?, self.dirs.get(at)?))
    }

    /// The word of a bundle's source: its own, from the catalog.
    fn source_of(&self, entry: &Entry, recorded: &str) -> &'static str {
        let catalog = &self.materials.catalog;
        match () {
            () if catalog.companion_of(&entry.name).is_some() => "companion",
            () if catalog.is_builtin(&entry.name) => "builtin",
            () if catalog.origin(&entry.name).is_some() => "pulled",
            () if recorded.is_empty() => "project",
            () => shape::source_of_record(recorded),
        }
    }

    /// The reference of an item: the bundle as the record holds it, then the kind's own folder and the name.
    pub fn reference(kind: Kind, bundle: &str, name: &str) -> String {
        Item {
            kind,
            name: name.to_owned(),
            bundle: bundle.to_owned(),
            source: String::new(),
            id: String::new(),
            state: State::Given,
            reason: loadout::Reason::None,
        }
        .reference()
    }

    /// The item of `kind` called `name` in the bundle `bundle`, as the shape has it, without a state.
    pub fn shown(&self, kind: Kind, bundle: &str, name: &str, recorded_source: &str) -> Shown {
        let mut shown = Shown {
            kind: kind_word(kind),
            name: name.to_owned(),
            bundle: bundle.to_owned(),
            reference: Self::reference(kind, bundle, name),
            source: shape::source_of_record(recorded_source),
            file: None,
            id: String::new(),
            tags: Vec::new(),
            runs: None,
            state: None,
            why: None,
        };
        if let Some((entry, pieces, dir)) = self.bundle(bundle) {
            shown.source = self.source_of(entry, recorded_source);
            shown.file = file_below(kind, name)
                .map(|below| dir.join(below))
                .filter(|path| self.fs.exists(path).unwrap_or(false))
                .map(|path| path.display().to_string());
            let list = match kind {
                Kind::Fragment => &pieces.fragments,
                Kind::Command => &pieces.commands,
                Kind::Skill => &pieces.skills,
                Kind::Server => &pieces.servers,
                _ => &pieces.hooks,
            };
            if let Some(piece) = list.iter().find(|p| p.name == name) {
                shown.id.clone_from(&piece.id);
            }
            let bundle = &entry.bundle;
            match kind {
                Kind::Fragment => {
                    shown.tags = bundle
                        .fragments
                        .get(name)
                        .map(|f| library::catalog::item_tags(&bundle.tags, &f.body.tags))
                        .unwrap_or_default();
                }
                Kind::Skill => {
                    shown.tags = bundle
                        .skills
                        .get(name)
                        .map(|s| s.tags.clone())
                        .unwrap_or_default();
                }
                Kind::Server => {
                    if let Some(server) = bundle.mcp.get(name) {
                        shown.tags.clone_from(&server.tags);
                        shown.runs = shape::runs_of(&server.command, &server.args, &server.url);
                    }
                }
                Kind::Hook => {
                    if let Some(hook) = bundle
                        .hooks
                        .iter()
                        .find(|h| format!("{}/{}", h.event, h.name) == name)
                    {
                        shown.tags.clone_from(&hook.tags);
                        shown.runs = shape::runs_of(&hook.command, &hook.args, "");
                    }
                }
                _ => {}
            }
        } else if let Some(profile) = bundle.strip_prefix("profile:") {
            // A hook that a profile brings by itself lies in the profile's own file, which is the profile's to name.
            shown.source = "project";
            if kind == Kind::Hook {
                shown.runs = self.profile_hook_runs(profile, name);
            }
        }
        shown
    }

    /// What a hook of a profile (`event/place`) runs.
    fn profile_hook_runs(&self, profile: &str, name: &str) -> Option<String> {
        let (event, place) = name.split_once('/')?;
        let place: usize = place.parse().ok()?;
        let resolved = self.materials.profiles.iter().find(|p| p.name == profile)?;
        let unified = resolved.hooks.read().unified;
        let hook = unified.get(event)?.get(place.checked_sub(1)?)?;
        shape::runs_of(&hook.command, &hook.args, "")
    }

    /// An item of a loadout, with its state and why.
    pub fn of_item(&self, item: &Item) -> Shown {
        let mut shown = self.shown(item.kind, &item.bundle, &item.name, &item.source);
        shown.state = Some(item.state.word());
        shown.why = item.is_said().then(|| item.say());
        if !item.id.is_empty() {
            shown.id.clone_from(&item.id);
        }
        shown
    }

    /// The estimate of the tokens that the fragments given by `items` are worth: the text of each as it is given.
    pub fn tokens(&self, given: &[loadout::Block]) -> usize {
        given.iter().map(|b| tokens::estimate(&b.block)).sum()
    }
}

/// The folder of a bundle, by the catalog's own names, as the content repository of `app` says it.
pub(crate) fn dirs_of(content: &content_fs::ContentFs) -> impl Fn(&str) -> PathBuf + '_ {
    move |name| PathBuf::from(content.bundle_dir(name))
}
