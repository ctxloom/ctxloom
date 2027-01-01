//! A companion's loadout document (Go's `bundles.ParseLoadout`): what a
//! binary on the `PATH` prints for `<bin> loadout --format yaml`. One document
//! with sections of different lifecycles: `run:`, a bundle consumed every
//! session, `init:`, typed fields consumed once at setup, and `container:`, what
//! the companion needs inside a container at each start there.
//!
//! Tolerant of keys, strict of structure (owner ruling 2026-11-28): a key
//! the document does not model is skipped at every level and reported in
//! [`Loadout::ignored`], so a companion that adds a field does not lose its
//! loadout to a ctxloom that does not know it yet; a value of the wrong
//! shape, a section that is no mapping and text that is no YAML are still
//! refused. A bare bundle at the top level is all unknown keys, so a
//! loadout with neither section: a document with neither contributed
//! nothing and fails loudly.

use angzarr_yaml::Value;

use crate::document::{self, parse_document};
use crate::error::BundleError;
use crate::model::Bundle;
use crate::profile::{HOOKS_CONFIG_KEYS, PROFILE_KEYS};
use crate::yamlx::{self, key_line, nearest};

/// The sections a loadout may declare.
pub(crate) const TOP_KEYS: [&str; 3] = ["container", "init", "run"];
pub(crate) const CONTAINER_KEYS: [&str; 2] = ["directories", "variables"];
pub(crate) const DIRECTORY_KEYS: [&str; 2] = ["path", "writable"];
pub(crate) const INIT_KEYS: [&str; 4] =
    ["legacy_context", "questions", "setup_guidance", "tooling"];
pub(crate) const QUESTION_KEYS: [&str; 2] = ["id", "prompt"];

/// A companion's advertised loadout.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Loadout {
    /// The `run:` bundle; empty where the document declares none.
    pub run: Bundle,
    /// The `init:` section; zero where the document declares none.
    pub init: InitLoadout,
    /// The `container:` section; zero where the document declares none.
    pub container: ContainerLoadout,
    /// The keys the document has that this ctxloom does not know, skipped,
    /// section by section (a section's own keys before its items').
    pub ignored: Vec<IgnoredKey>,
}

/// A key of a loadout that the parser does not know and skipped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct IgnoredKey {
    /// The key as written.
    pub key: String,
    /// Where it stands, as a dotted path of the document
    /// (`run.fragments.guide`, `init`, `run.hooks.pre_tool[]`).
    pub site: String,
    /// Its line in the document.
    pub line: u64,
    /// The known key nearest to it.
    pub suggestion: String,
}

/// The setup-time half of a loadout, every field read by name.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct InitLoadout {
    /// Text spliced into the init prompt after the built-in body.
    pub setup_guidance: String,
    /// The tools the companion's content needs where agents run.
    pub tooling: String,
    /// Where the companion's pre-existing project context lives.
    pub legacy_context: Vec<String>,
    /// What init should put to the human on the companion's behalf.
    pub questions: Vec<InitQuestion>,
}

impl InitLoadout {
    /// Whether the section declares nothing at all.
    pub fn is_zero(&self) -> bool {
        self.setup_guidance.is_empty()
            && self.tooling.is_empty()
            && self.legacy_context.is_empty()
            && self.questions.is_empty()
    }
}

/// What a companion needs inside a container, as it works it out for the project at hand: finished paths and values, with no place left
/// to fill in. Whether a path is absolute, exists or may be given is for whoever starts the container to say.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct ContainerLoadout {
    /// The directories, in the order the document has them.
    pub directories: Vec<ContainerDirectory>,
    /// The variables and their values.
    pub variables: std::collections::BTreeMap<String, String>,
}

impl ContainerLoadout {
    /// Whether the section asks for nothing at all.
    pub fn is_zero(&self) -> bool {
        self.directories.is_empty() && self.variables.is_empty()
    }
}

/// A directory that a companion needs in a container.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ContainerDirectory {
    /// The path as written.
    pub path: String,
    /// It may be changed; read-only where the document leaves it out.
    pub writable: bool,
}

/// One question a companion asks init to put to the human.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InitQuestion {
    /// Keys the answer; stable across the companion's releases.
    pub id: String,
    /// The question as the human sees it.
    pub prompt: String,
}

/// Parse a loadout document.
pub fn parse_loadout(text: &str) -> Result<Loadout, BundleError> {
    let root = yamlx::parse(text).map_err(|cause| BundleError::Syntax { cause })?;
    let sections = match &root {
        Value::Null => &[][..],
        Value::Map(entries) => entries,
        other => {
            return Err(bad(
                "(document)",
                format!(
                    "expected a mapping at the top level, found {}",
                    yamlx::kind(other)
                ),
            ))
        }
    };
    let mut ignored = Vec::new();
    let known = Known { text };
    known.skip(sections, &[], "the top level", &TOP_KEYS, &mut ignored);
    let init = match root.get("init") {
        Some(value) => init_of(value, &known, &mut ignored)?,
        None => InitLoadout::default(),
    };
    let container = match root.get("container") {
        Some(value) => container_of(value, &known, &mut ignored)?,
        None => ContainerLoadout::default(),
    };
    let run = root.get("run").filter(|value| **value != Value::Null);
    let Some(run) = run else {
        if init.is_zero() && container.is_zero() {
            return Err(BundleError::LoadoutEmpty {
                bytes: text.len() as u64,
            });
        }
        return Ok(Loadout {
            run: Bundle::default(),
            init,
            container,
            ignored,
        });
    };
    // The run section takes exactly the path every bundle takes, once the
    // keys it does not know are taken out.
    let run = known.prune_run(run, &mut ignored);
    let run = parse_document(&angzarr_yaml::write(&run, usize::MAX))?;
    Ok(Loadout {
        run,
        init,
        container,
        ignored,
    })
}

/// The document's text, to place the keys it skips.
struct Known<'a> {
    text: &'a str,
}

impl Known<'_> {
    /// Notes each key of `entries` (at `path`) that is not in `valid`.
    fn skip(
        &self,
        entries: &[(String, Value)],
        path: &[&str],
        site: &str,
        valid: &[&str],
        ignored: &mut Vec<IgnoredKey>,
    ) {
        for (key, _) in entries {
            if valid.contains(&key.as_str()) {
                continue;
            }
            let mut full: Vec<&str> = path.to_vec();
            full.push(key);
            ignored.push(IgnoredKey {
                key: key.clone(),
                site: site.to_string(),
                line: key_line(self.text, &full),
                suggestion: nearest(key, valid),
            });
        }
    }

    /// `value` with the keys of `valid` alone, where it is a mapping; any
    /// other value as it is (its shape is refused where it is read).
    fn keep(
        &self,
        value: &Value,
        path: &[&str],
        site: &str,
        valid: &[&str],
        ignored: &mut Vec<IgnoredKey>,
    ) -> Value {
        let Value::Map(entries) = value else {
            return value.clone();
        };
        self.skip(entries, path, site, valid, ignored);
        Value::Map(
            entries
                .iter()
                .filter(|(key, _)| valid.contains(&key.as_str()))
                .cloned()
                .collect(),
        )
    }

    /// The items of `kind` (`fragments`, ...) each held to `valid`.
    fn keep_items(
        &self,
        items: &Value,
        kind: &str,
        valid: &[&str],
        ignored: &mut Vec<IgnoredKey>,
    ) -> Value {
        let Value::Map(entries) = items else {
            return items.clone();
        };
        Value::Map(
            entries
                .iter()
                .map(|(name, item)| {
                    let site = format!("run.{kind}.{name}");
                    let item = self.keep(item, &["run", kind, name], &site, valid, ignored);
                    (name.clone(), item)
                })
                .collect(),
        )
    }

    /// The `run:` bundle without the keys the bundle format does not have, at
    /// every level it reads keys.
    fn prune_run(&self, run: &Value, ignored: &mut Vec<IgnoredKey>) -> Value {
        let run = self.keep(run, &["run"], "run", &document::TOP_KEYS, ignored);
        let Value::Map(entries) = run else {
            return run;
        };
        Value::Map(
            entries
                .into_iter()
                .map(|(key, value)| {
                    let value = match key.as_str() {
                        "fragments" => {
                            self.keep_items(&value, &key, &document::FRAGMENT_KEYS, ignored)
                        }
                        "commands" => {
                            self.keep_items(&value, &key, &document::COMMAND_KEYS, ignored)
                        }
                        "mcp" => self.keep_items(&value, &key, &document::MCP_KEYS, ignored),
                        "skills" => self.keep_items(&value, &key, &document::SKILL_KEYS, ignored),
                        "profiles" => self.prune_profiles(&value, ignored),
                        "requires" => self.keep(
                            &value,
                            &["run", "requires"],
                            "run.requires",
                            &document::REQUIRES_KEYS,
                            ignored,
                        ),
                        "hooks" => self.prune_hooks(&value, ignored),
                        _ => value,
                    };
                    (key, value)
                })
                .collect(),
        )
    }

    /// The profiles each held to the profile keys, and each one's own `hooks`
    /// mapping held to `ext` and `unified`.
    fn prune_profiles(&self, profiles: &Value, ignored: &mut Vec<IgnoredKey>) -> Value {
        let kept = self.keep_items(profiles, "profiles", &PROFILE_KEYS, ignored);
        let Value::Map(entries) = kept else {
            return kept;
        };
        Value::Map(
            entries
                .into_iter()
                .map(|(name, profile)| {
                    let Value::Map(fields) = profile else {
                        return (name, profile);
                    };
                    let fields = fields
                        .into_iter()
                        .map(|(key, value)| {
                            if key != "hooks" {
                                return (key, value);
                            }
                            let site = format!("run.profiles.{name}.hooks");
                            let path = ["run", "profiles", name.as_str(), "hooks"];
                            let value =
                                self.keep(&value, &path, &site, &HOOKS_CONFIG_KEYS, ignored);
                            (key, value)
                        })
                        .collect();
                    (name, Value::Map(fields))
                })
                .collect(),
        )
    }

    fn prune_hooks(&self, hooks: &Value, ignored: &mut Vec<IgnoredKey>) -> Value {
        let hooks = self.keep(
            hooks,
            &["run", "hooks"],
            "run.hooks",
            &document::HOOKS_KEYS,
            ignored,
        );
        let Value::Map(events) = hooks else {
            return hooks;
        };
        Value::Map(
            events
                .into_iter()
                .map(|(event, list)| {
                    let list = match list {
                        Value::Seq(items) => {
                            let site = format!("run.hooks.{event}[]");
                            Value::Seq(
                                items
                                    .iter()
                                    .map(|item| {
                                        self.keep(
                                            item,
                                            &["run", "hooks", &event, "[]"],
                                            &site,
                                            &document::HOOK_KEYS,
                                            ignored,
                                        )
                                    })
                                    .collect(),
                            )
                        }
                        other => other,
                    };
                    (event, list)
                })
                .collect(),
        )
    }
}

fn init_of(
    value: &Value,
    known: &Known<'_>,
    ignored: &mut Vec<IgnoredKey>,
) -> Result<InitLoadout, BundleError> {
    match value {
        Value::Null => return Ok(InitLoadout::default()),
        Value::Map(_) => {}
        other => {
            return Err(bad(
                "init",
                format!("expected a mapping, found {}", yamlx::kind(other)),
            ))
        }
    }
    let value = &known.keep(value, &["init"], "init", &INIT_KEYS, ignored);
    let scalar = |key: &str| -> Result<String, BundleError> {
        match value.get(key) {
            Some(v) => yamlx::string(v).map_err(|detail| bad(format!("init.{key}"), detail)),
            None => Ok(String::new()),
        }
    };
    let legacy_context = match value.get("legacy_context") {
        Some(v) => yamlx::string_list(v).map_err(|detail| bad("init.legacy_context", detail))?,
        None => Vec::new(),
    };
    Ok(InitLoadout {
        setup_guidance: scalar("setup_guidance")?,
        tooling: scalar("tooling")?,
        legacy_context,
        questions: match value.get("questions") {
            Some(v) => questions_of(v, known, ignored)?,
            None => Vec::new(),
        },
    })
}

fn container_of(
    value: &Value,
    known: &Known<'_>,
    ignored: &mut Vec<IgnoredKey>,
) -> Result<ContainerLoadout, BundleError> {
    match value {
        Value::Null => return Ok(ContainerLoadout::default()),
        Value::Map(_) => {}
        other => {
            return Err(bad(
                "container",
                format!("expected a mapping, found {}", yamlx::kind(other)),
            ))
        }
    }
    let value = &known.keep(value, &["container"], "container", &CONTAINER_KEYS, ignored);
    let variables = match value.get("variables") {
        Some(v) => yamlx::string_map(v).map_err(|detail| bad("container.variables", detail))?,
        None => Default::default(),
    };
    let directories = match value.get("directories") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Seq(items)) => items
            .iter()
            .map(|item| directory_of(item, known, ignored))
            .collect::<Result<_, _>>()?,
        Some(other) => {
            return Err(bad(
                "container.directories",
                format!("expected a list, found {}", yamlx::kind(other)),
            ))
        }
    };
    Ok(ContainerLoadout {
        directories,
        variables,
    })
}

fn directory_of(
    item: &Value,
    known: &Known<'_>,
    ignored: &mut Vec<IgnoredKey>,
) -> Result<ContainerDirectory, BundleError> {
    if !matches!(item, Value::Map(_)) {
        return Err(bad(
            "container.directories[]",
            format!("expected a mapping, found {}", yamlx::kind(item)),
        ));
    }
    let item = &known.keep(
        item,
        &["container", "directories", "[]"],
        "container.directories[]",
        &DIRECTORY_KEYS,
        ignored,
    );
    let path = match item.get("path") {
        Some(v) => {
            yamlx::string(v).map_err(|detail| bad("container.directories[].path", detail))?
        }
        None => String::new(),
    };
    if path.is_empty() {
        return Err(bad(
            "container.directories[].path",
            "a directory has a path, and it is not empty",
        ));
    }
    let writable = match item.get("writable") {
        Some(v) => {
            yamlx::boolean(v).map_err(|detail| bad("container.directories[].writable", detail))?
        }
        None => false,
    };
    Ok(ContainerDirectory { path, writable })
}

fn questions_of(
    value: &Value,
    known: &Known<'_>,
    ignored: &mut Vec<IgnoredKey>,
) -> Result<Vec<InitQuestion>, BundleError> {
    let items = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Seq(items) => items,
        other => {
            return Err(bad(
                "init.questions",
                format!("expected a list, found {}", yamlx::kind(other)),
            ))
        }
    };
    items
        .iter()
        .map(|item| {
            if !matches!(item, Value::Map(_)) {
                return Err(bad(
                    "init.questions[]",
                    format!("expected a mapping, found {}", yamlx::kind(item)),
                ));
            }
            let item = &known.keep(
                item,
                &["init", "questions", "[]"],
                "init.questions[]",
                &QUESTION_KEYS,
                ignored,
            );
            let field = |key: &str| -> Result<String, BundleError> {
                match item.get(key) {
                    Some(v) => yamlx::string(v)
                        .map_err(|detail| bad(format!("init.questions[].{key}"), detail)),
                    None => Ok(String::new()),
                }
            };
            Ok(InitQuestion {
                id: field("id")?,
                prompt: field("prompt")?,
            })
        })
        .collect()
}

fn bad(path: impl Into<String>, detail: impl Into<String>) -> BundleError {
    BundleError::BadValue {
        path: path.into(),
        detail: detail.into(),
    }
}

#[cfg(test)]
#[path = "loadout.test.rs"]
mod tests;
