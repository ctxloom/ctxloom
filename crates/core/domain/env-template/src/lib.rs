//! The engine environment's template grammar (owner ruling 2026-11-27, task
//! folic-kennel; `docs/plans/engine-env-templating.plan.md`).
//!
//! A value is text with embedded references:
//!
//! ```text
//! ${env:NAME}            the caller's variable NAME, else the project's .env
//! ${dotenv:NAME}         NAME from the project's .env alone
//! ${env:NAME:-default}   NAME, else `default` when NAME is unset or empty
//! ${file:PATH}           the whole file at PATH as one secret, one trailing
//!                        newline trimmed; PATH is absolute or `~/...`
//! ${ctxloom:<value>}     a value ctxloom provides (see [`Ctx`])
//! $$                     a literal `$`
//! ```
//!
//! Everything else is literal text: no nesting, no other operators, no shell
//! expansion, and a resolved value is never scanned again. Pure: a
//! [`Lookup`] answers what the world holds, and nothing here reads it.
//!
//! A template's `Debug` shows the reference names and the word `literal`,
//! never a literal's text (a literal can be a secret too), and a resolved
//! value is only ever a `String` returned to the caller.

use std::collections::BTreeMap;
use std::fmt;

pub mod dotenv;

/// A value ctxloom provides, a closed set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctx {
    /// The user's real home, never the engine's relocated HOME.
    UserHome,
    /// The project's root.
    ProjectRoot,
    /// The session home the engine's HOME is (unset under `session_home: host`).
    SessionHome,
    /// ctxloom's own data directory.
    CtxloomHome,
    /// taskloom's data directory, as its own variable says, else under the
    /// user's home.
    TaskloomHome,
}

impl Ctx {
    /// Every value, in the order the documentation lists them.
    pub const ALL: [Ctx; 5] = [
        Ctx::UserHome,
        Ctx::ProjectRoot,
        Ctx::SessionHome,
        Ctx::CtxloomHome,
        Ctx::TaskloomHome,
    ];

    /// The name a template writes after `ctxloom:`.
    pub fn name(self) -> &'static str {
        match self {
            Ctx::UserHome => "user_home",
            Ctx::ProjectRoot => "project_root",
            Ctx::SessionHome => "session_home",
            Ctx::CtxloomHome => "ctxloom_home",
            Ctx::TaskloomHome => "taskloom_home",
        }
    }

    fn of(name: &str) -> Option<Ctx> {
        Ctx::ALL.into_iter().find(|ctx| ctx.name() == name)
    }
}

/// Where a reference reads from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The caller's environment, then the project's `.env`.
    Env,
    /// The project's `.env` alone.
    Dotenv,
    /// A secret file, read whole by the plan (see [`file_key`]).
    File,
    /// A value ctxloom provides.
    Ctxloom(Ctx),
}

/// One piece of a template.
#[derive(Clone, PartialEq, Eq)]
pub enum Part {
    Literal(String),
    Ref {
        source: Source,
        /// The variable's name; for a ctxloom value, its name.
        name: String,
        /// What stands in when the variable is unset or empty.
        default: Option<String>,
    },
}

impl fmt::Debug for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // A literal can be a credential: only its presence is shown.
            Part::Literal(_) => f.write_str("literal"),
            Part::Ref { source, name, .. } => match source {
                Source::Env => write!(f, "${{env:{name}}}"),
                Source::Dotenv => write!(f, "${{dotenv:{name}}}"),
                Source::File => write!(f, "${{file:{name}}}"),
                Source::Ctxloom(_) => write!(f, "${{ctxloom:{name}}}"),
            },
        }
    }
}

/// Why a template does not parse. Every case names a place or a word of the
/// template, never a literal's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateError {
    /// A `${` with no closing `}`.
    Unclosed,
    /// A reference with no `namespace:` (`${NAME}`).
    NoNamespace,
    /// A namespace other than `env`, `dotenv`, `file` or `ctxloom`.
    UnknownNamespace(String),
    /// A `ctxloom:` value that is not one of [`Ctx::ALL`].
    UnknownCtxloom(String),
    /// A variable name that is not an environment variable's.
    BadName(String),
    /// A `ctxloom:` value with a default (it is always known or refused).
    CtxloomDefault(String),
    /// A `file:` path that is neither absolute nor under `~/`.
    FileNotAbsolute(String),
    /// A `file:` reference with a default (a secret file is read or refused).
    FileDefault(String),
}

impl fmt::Display for TemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TemplateError::Unclosed => f.write_str("a `${` is never closed with `}`"),
            TemplateError::NoNamespace => {
                f.write_str("a reference names no source: write ${env:NAME}")
            }
            TemplateError::UnknownNamespace(ns) => write!(
                f,
                "`{ns}` is not a source of a template: use env, dotenv, file or ctxloom"
            ),
            TemplateError::UnknownCtxloom(name) => write!(
                f,
                "`ctxloom:{name}` is not a value ctxloom provides: {}",
                Ctx::ALL.map(Ctx::name).join(", ")
            ),
            TemplateError::BadName(name) => {
                write!(f, "`{name}` is not an environment variable name")
            }
            TemplateError::CtxloomDefault(name) => {
                write!(f, "`ctxloom:{name}` takes no default")
            }
            TemplateError::FileNotAbsolute(path) => write!(
                f,
                "`file:{path}` is not an absolute path or one under `~/`: a relative path has no fixed meaning in a daemon"
            ),
            TemplateError::FileDefault(path) => write!(f, "`file:{path}` takes no default"),
        }
    }
}

impl std::error::Error for TemplateError {}

/// Whether `name` is an environment variable name.
pub fn is_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What a resolution reads from the world.
pub trait Lookup {
    /// The caller's variable, as the real environment holds it.
    fn env(&self, name: &str) -> Option<String>;
    /// The project's `.env` entry, when the project is trusted and the file read.
    fn dotenv(&self, name: &str) -> Option<String>;
    /// The text of the secret file at `path` (as the template wrote it), when
    /// the plan read it. The file's own bytes: [`Template::resolve`] trims.
    fn file(&self, path: &str) -> Option<String>;
    /// A value ctxloom provides.
    fn ctxloom(&self, value: Ctx) -> Option<String>;
}

/// The key under which a plan holds the text of the secret file a template
/// wrote as `path`, among the entries it read for a launch (a variable name
/// never holds a `:`, so no `.env` entry collides).
pub fn file_key(path: &str) -> String {
    format!("file:{path}")
}

/// A reference that resolved to nothing: what the run says by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unset {
    /// Where it read: `env`, `dotenv` or `ctxloom`.
    pub namespace: &'static str,
    /// The variable's name, or the ctxloom value's.
    pub name: String,
}

/// A parsed template.
#[derive(Clone, PartialEq, Eq)]
pub struct Template {
    parts: Vec<Part>,
    /// The text it was parsed from, which [`Template::source`] gives back for
    /// a record that must read it again.
    source: String,
}

impl fmt::Debug for Template {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Template").field(&self.parts).finish()
    }
}

impl Template {
    /// Parse `text`.
    pub fn parse(text: &str) -> Result<Template, TemplateError> {
        let mut parts: Vec<Part> = Vec::new();
        let mut literal = String::new();
        let mut rest = text;
        while let Some(at) = rest.find('$') {
            literal.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            if let Some(tail) = after.strip_prefix('$') {
                literal.push('$');
                rest = tail;
            } else if let Some(inner) = after.strip_prefix('{') {
                let end = inner.find('}').ok_or(TemplateError::Unclosed)?;
                if !literal.is_empty() {
                    parts.push(Part::Literal(std::mem::take(&mut literal)));
                }
                parts.push(reference(&inner[..end])?);
                rest = &inner[end + 1..];
            } else {
                literal.push('$');
                rest = after;
            }
        }
        literal.push_str(rest);
        if !literal.is_empty() {
            parts.push(Part::Literal(literal));
        }
        Ok(Template {
            parts,
            source: text.to_string(),
        })
    }

    /// The pass-through of `name`: `${env:NAME}`.
    pub fn pass_through(name: &str) -> Template {
        Template {
            parts: vec![Part::Ref {
                source: Source::Env,
                name: name.to_string(),
                default: None,
            }],
            source: format!("${{env:{name}}}"),
        }
    }

    /// The text this was parsed from. It may be a secret (a literal): it is
    /// for a record that must parse it again, never for display.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The parts, in order.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Whether the template has no reference.
    pub fn is_literal(&self) -> bool {
        self.parts
            .iter()
            .all(|part| matches!(part, Part::Literal(_)))
    }

    /// The literal text of a template with no reference, for a check that it
    /// is not a secret; none when it has a reference.
    pub fn literal_text(&self) -> Option<String> {
        self.is_literal().then(|| {
            self.parts
                .iter()
                .map(|part| match part {
                    Part::Literal(text) => text.as_str(),
                    Part::Ref { .. } => "",
                })
                .collect()
        })
    }

    /// The caller variables the template reads, in order, once each: those
    /// named through `env:`, and those a `ctxloom:` value is moved by (the
    /// user's own `TASKLOOM_HOME` moves `taskloom_home`; see [`World`]).
    pub fn caller_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for part in &self.parts {
            let name = match part {
                Part::Ref {
                    source: Source::Env,
                    name,
                    ..
                } => name.as_str(),
                Part::Ref {
                    source: Source::Ctxloom(Ctx::TaskloomHome),
                    ..
                } => DataDir::Taskloom.variable(),
                Part::Ref {
                    source: Source::Ctxloom(Ctx::CtxloomHome),
                    ..
                } => DataDir::Ctxloom.variable(),
                _ => continue,
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// The secret files the template reads, as written, in order, once each.
    pub fn file_paths(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = Vec::new();
        for part in &self.parts {
            if let Part::Ref {
                source: Source::File,
                name,
                ..
            } = part
            {
                if !paths.contains(&name.as_str()) {
                    paths.push(name);
                }
            }
        }
        paths
    }

    /// Whether the template reads a program's data directory
    /// (`${ctxloom:taskloom_home}`, `${ctxloom:ctxloom_home}`).
    pub fn reads_data_dir(&self) -> bool {
        self.parts.iter().any(|part| {
            matches!(
                part,
                Part::Ref {
                    source: Source::Ctxloom(Ctx::TaskloomHome | Ctx::CtxloomHome),
                    ..
                }
            )
        })
    }

    /// The path of a template that is one `${file:PATH}` and nothing else: its
    /// whole value is a secret file, which a container can show where it
    /// reads it. None for a composed template or any other source.
    pub fn sole_file(&self) -> Option<&str> {
        match self.parts.as_slice() {
            [Part::Ref {
                source: Source::File,
                name,
                ..
            }] => Some(name),
            _ => None,
        }
    }

    /// Whether the template reads the project's `.env`: a `dotenv:` reference,
    /// or an `env:` one the real environment may not satisfy.
    pub fn reads_dotenv(&self) -> bool {
        self.parts.iter().any(|part| {
            matches!(
                part,
                Part::Ref {
                    source: Source::Env | Source::Dotenv,
                    ..
                }
            )
        })
    }

    /// Where the value comes from, said by names alone: `literal`,
    /// `env:MY_KEY`, `env:A,B` for a composed entry, `dotenv:KEY`,
    /// `ctxloom:user_home`. Never a value, never a literal's text.
    pub fn from(&self) -> String {
        let mut said: Vec<String> = Vec::new();
        for part in &self.parts {
            if let Part::Ref { source, name, .. } = part {
                let (ns, shown) = match source {
                    Source::Env => ("env", name.as_str()),
                    Source::Dotenv => ("dotenv", name.as_str()),
                    Source::File => ("file", name.as_str()),
                    Source::Ctxloom(_) => ("ctxloom", name.as_str()),
                };
                let entry = (ns, shown.to_string());
                if !said
                    .iter()
                    .any(|s| *s == format!("{}:{}", entry.0, entry.1))
                {
                    said.push(format!("{}:{}", entry.0, entry.1));
                }
            }
        }
        if said.is_empty() {
            return "literal".to_string();
        }
        // `env:A,B`: one namespace's names joined, each namespace once.
        let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
        for item in said {
            let (ns, name) = item.split_once(':').unwrap_or((&item, ""));
            match grouped.iter_mut().find(|(g, _)| g == ns) {
                Some((_, names)) => names.push(name.to_string()),
                None => grouped.push((ns.to_string(), vec![name.to_string()])),
            }
        }
        grouped
            .into_iter()
            .map(|(ns, names)| format!("{ns}:{}", names.join(",")))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The value the template resolves to, or the first reference that is
    /// unset. `env:` reads the real environment, then the `.env`; a value
    /// that is empty is unset; `:-default` stands in for an unset one.
    pub fn resolve(&self, world: &dyn Lookup) -> Result<String, Unset> {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Literal(text) => out.push_str(text),
                Part::Ref {
                    source,
                    name,
                    default,
                } => {
                    let held = match source {
                        Source::Env => {
                            non_empty(world.env(name)).or_else(|| non_empty(world.dotenv(name)))
                        }
                        Source::Dotenv => non_empty(world.dotenv(name)),
                        // The whole file is one secret; the one newline a
                        // secret-file convention ends it with is not part of it.
                        Source::File => non_empty(world.file(name).map(|text| trimmed(&text))),
                        Source::Ctxloom(ctx) => non_empty(world.ctxloom(*ctx)),
                    };
                    match held.or_else(|| default.clone()) {
                        Some(value) => out.push_str(&value),
                        None => {
                            return Err(Unset {
                                namespace: match source {
                                    Source::Env => "env",
                                    Source::Dotenv => "dotenv",
                                    Source::File => "file",
                                    Source::Ctxloom(_) => "ctxloom",
                                },
                                name: name.clone(),
                            })
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

/// `text` less the one line ending that ends it.
fn trimmed(text: &str) -> String {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.strip_suffix('\r').unwrap_or(text).to_string()
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

/// One `${...}`'s inside.
fn reference(inner: &str) -> Result<Part, TemplateError> {
    let (namespace, rest) = inner.split_once(':').ok_or(TemplateError::NoNamespace)?;
    let (name, default) = match rest.split_once(":-") {
        Some((name, default)) => (name, Some(default.to_string())),
        None => (rest, None),
    };
    match namespace {
        "env" | "dotenv" => {
            if !is_variable_name(name) {
                return Err(TemplateError::BadName(name.to_string()));
            }
            Ok(Part::Ref {
                source: if namespace == "env" {
                    Source::Env
                } else {
                    Source::Dotenv
                },
                name: name.to_string(),
                default,
            })
        }
        "file" => {
            if default.is_some() {
                return Err(TemplateError::FileDefault(name.to_string()));
            }
            if !is_secret_path(name) {
                return Err(TemplateError::FileNotAbsolute(name.to_string()));
            }
            Ok(Part::Ref {
                source: Source::File,
                name: name.to_string(),
                default: None,
            })
        }
        "ctxloom" => {
            let ctx =
                Ctx::of(name).ok_or_else(|| TemplateError::UnknownCtxloom(name.to_string()))?;
            if default.is_some() {
                return Err(TemplateError::CtxloomDefault(name.to_string()));
            }
            Ok(Part::Ref {
                source: Source::Ctxloom(ctx),
                name: name.to_string(),
                default: None,
            })
        }
        other => Err(TemplateError::UnknownNamespace(other.to_string())),
    }
}

/// Whether `path` is one a template may name: absolute, or under the user's
/// home as `~/...`. A relative path means the process's directory, and a
/// daemon's is nobody's (nothing here resolves it).
fn is_secret_path(path: &str) -> bool {
    path.strip_prefix('/')
        .or_else(|| path.strip_prefix("~/"))
        .is_some_and(|rest| !rest.is_empty())
}

/// A data directory a template can name: each program's own, moved by that
/// program's own variable and by no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DataDir {
    Ctxloom,
    Taskloom,
}

impl DataDir {
    /// The variable that moves this directory.
    fn variable(self) -> &'static str {
        match self {
            DataDir::Ctxloom => "CTXLOOM_DATA_DIR",
            DataDir::Taskloom => "TASKLOOM_HOME",
        }
    }
}

/// What ctxloom knows when it resolves a launch's templates: the caller's
/// real environment, the project's `.env` (when the project is trusted and
/// the file read), and the places the launch provides. It is the one
/// [`Lookup`] a launch uses, so the values behind `${ctxloom:...}` (which
/// name the user's tools' data directories) are defined in one place.
#[derive(Clone, Copy, Debug)]
pub struct World<'a> {
    /// The caller's environment, as the launch holds it.
    pub caller: &'a BTreeMap<String, String>,
    /// What the plan read for the launch: the project's `.env` entries by
    /// name and the secret files' text by [`file_key`]; none when nothing was.
    pub dotenv: Option<&'a BTreeMap<String, String>>,
    /// The user's real home.
    pub user_home: Option<&'a str>,
    /// The live project's root.
    pub project_root: Option<&'a str>,
    /// The session home the engine's HOME is; none under `session_home: host`.
    pub session_home: Option<&'a str>,
}

/// Where taskloom keeps its data and whether a value was set aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskloomHome {
    /// The directory; none with neither the variable nor a user home.
    pub path: Option<String>,
    /// The value of `TASKLOOM_HOME` that named ctxloom's own directory and so
    /// counted as not set, for the caller to say.
    pub ignored: Option<String>,
}

fn same_place(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// taskloom's data directory: `taskloom_var` (its `TASKLOOM_HOME`) where set,
/// else `<user home>/.taskloom`. Every session the earlier ctxloom started has
/// `TASKLOOM_HOME` at ctxloom's own directory (`ctxloom_home`, else
/// `<user home>/.ctxloom`), and a daemon may have been started in one: a value
/// that names ctxloom's own directory counts as not set, and is returned in
/// [`TaskloomHome::ignored`]. taskloom's lists are never in ctxloom's directory.
pub fn taskloom_home(
    taskloom_var: Option<&str>,
    ctxloom_home: Option<&str>,
    user_home: Option<&str>,
) -> TaskloomHome {
    let under = |name: &str| {
        user_home
            .filter(|h| !h.is_empty())
            .map(|h| format!("{}/{name}", h.trim_end_matches('/')))
    };
    let own = ctxloom_home
        .filter(|h| !h.is_empty())
        .map(ToString::to_string)
        .or_else(|| under(".ctxloom"));
    match taskloom_var.filter(|v| !v.is_empty()) {
        Some(set) if own.as_deref().is_some_and(|own| same_place(set, own)) => TaskloomHome {
            path: under(".taskloom"),
            ignored: Some(set.to_string()),
        },
        Some(set) => TaskloomHome {
            path: Some(set.to_string()),
            ignored: None,
        },
        None => TaskloomHome {
            path: under(".taskloom"),
            ignored: None,
        },
    }
}

impl World<'_> {
    /// ctxloom's data directory: where `CTXLOOM_DATA_DIR` puts it (as cargo's
    /// `CARGO_HOME` moves `~/.cargo`), else `<user home>/.ctxloom`.
    fn ctxloom_dir(&self) -> Option<String> {
        self.caller
            .get(DataDir::Ctxloom.variable())
            .filter(|v| !v.is_empty())
            .cloned()
            .or_else(|| {
                self.user_home
                    .filter(|h| !h.is_empty())
                    .map(|h| format!("{}/.ctxloom", h.trim_end_matches('/')))
            })
    }

    fn taskloom(&self) -> TaskloomHome {
        taskloom_home(
            self.caller
                .get(DataDir::Taskloom.variable())
                .map(String::as_str),
            self.ctxloom_dir().as_deref(),
            self.user_home,
        )
    }

    /// taskloom's data directory ([`taskloom_home`]), never ctxloom's.
    fn taskloom_dir(&self) -> Option<String> {
        self.taskloom().path
    }

    /// The variable of a program's data directory, and its caller's value,
    /// when the value names ctxloom's own directory and so counts as not set
    /// ([`TaskloomHome::ignored`]).
    pub fn set_aside_data_dir(&self) -> Option<(&'static str, String)> {
        self.taskloom()
            .ignored
            .map(|value| (DataDir::Taskloom.variable(), value))
    }
}

impl Lookup for World<'_> {
    fn env(&self, name: &str) -> Option<String> {
        self.caller.get(name).cloned()
    }

    fn dotenv(&self, name: &str) -> Option<String> {
        self.dotenv.and_then(|file| file.get(name)).cloned()
    }

    fn file(&self, path: &str) -> Option<String> {
        self.dotenv
            .and_then(|read| read.get(&file_key(path)))
            .cloned()
    }

    fn ctxloom(&self, value: Ctx) -> Option<String> {
        let some = |v: Option<&str>| v.filter(|v| !v.is_empty()).map(ToString::to_string);
        match value {
            Ctx::UserHome => some(self.user_home),
            Ctx::ProjectRoot => some(self.project_root),
            Ctx::SessionHome => some(self.session_home),
            Ctx::CtxloomHome => self.ctxloom_dir(),
            Ctx::TaskloomHome => self.taskloom_dir(),
        }
    }
}

/// One entry of an engine's environment: the variable the engine receives,
/// and the template that says where its value comes from.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub variable: String,
    pub template: Template,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} <- {:?}", self.variable, self.template)
    }
}

impl Entry {
    /// The pass-through entry of `name`.
    pub fn pass_through(name: &str) -> Entry {
        Entry {
            variable: name.to_string(),
            template: Template::pass_through(name),
        }
    }

    /// The entry as one line, `VARIABLE=<template>`: how a launch records it
    /// and a runner is told it.
    pub fn line(&self) -> String {
        format!("{}={}", self.variable, self.template.source())
    }

    /// The entry a line says; a bare name (a record from before templates)
    /// is the pass-through of that name. None when its template does not
    /// parse: every line read was written by [`Entry::line`].
    pub fn of_line(line: &str) -> Option<Entry> {
        match line.split_once('=') {
            Some((variable, template)) => Some(Entry {
                variable: variable.to_string(),
                template: Template::parse(template).ok()?,
            }),
            None => Some(Entry::pass_through(line)),
        }
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
