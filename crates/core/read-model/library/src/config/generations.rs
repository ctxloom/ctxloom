//! The config file's generations, as tidemark's registry: one type per
//! generation (the document tree, stamped with that generation) and one
//! forward step between each pair. Pure and in memory: a layer is carried up
//! to [`CURRENT`] when it is read and nothing is written back.
//!
//! A step touches only the shapes its generation changed, and keeps every key
//! it does not name, with its type. A value of another shape is left as
//! written, for the strict decode to refuse in its own words.

use std::any::Any;
use std::sync::OnceLock;

use isolation_axes::Runtime;
use tidemark::{MigrateError, Registry};
use tidemark_files::Value;

use super::value_ops::{entry_mut, is_empty_map, map, remove, set, text};
use super::{CURRENT, OLDEST};
use crate::error::ConfigError;

macro_rules! generation {
    ($($(#[$doc:meta])* $name:ident),+) => {$(
        $(#[$doc])*
        #[derive(Clone, PartialEq, Debug)]
        pub(super) struct $name(pub(super) Value);
    )+};
}

generation!(
    /// The document at generation 7, where Go's `config.essence_max_chars` was still read.
    Generation7,
    /// Generation 8: a companion is registered by a bare name in a list.
    Generation8,
    /// Generation 9: a companion is a mapping keyed by its name; an `env` is a name list.
    Generation9,
    /// Generation 10: an `env` is a mapping of templates; an engine binding, an
    /// `auth`, a `runtime` and `isolation.base` are single words.
    Generation10,
    /// Generation 11, the current one: a setting with variants is `{ use: KEY,
    /// KEY: {..} }` (an agent's `engine`, an engine's `auth`, a `runtime`, an image `base`).
    Generation11
);

fn stamped(mut value: Value, generation: u32) -> Value {
    set(
        &mut value,
        "schema_version",
        Value::Int(i64::from(generation)),
    );
    value
}

/// 7 to 8: `config.essence_max_chars` is retired; a section the key alone
/// filled leaves with it. A `config` that is not a mapping is left alone.
impl From<Generation7> for Generation8 {
    fn from(Generation7(mut value): Generation7) -> Generation8 {
        if let Some(config @ Value::Map(_)) = entry_mut(&mut value, "config") {
            remove(config, "essence_max_chars");
            if is_empty_map(config) {
                remove(&mut value, "config");
            }
        }
        Generation8(stamped(value, 8))
    }
}

/// 8 to 9: a companion's registration is a mapping keyed by its name (OD-9,
/// OD-10): each name of the list registered, enabled; an empty or null list
/// registers nothing.
impl From<Generation8> for Generation9 {
    fn from(Generation8(mut value): Generation8) -> Generation9 {
        match value.entry("companions") {
            Some(Value::Seq(names)) => {
                let registered: Vec<(String, Value)> = names
                    .iter()
                    .filter_map(Value::text)
                    .map(|name| (name, Value::Map(Vec::new())))
                    .collect();
                if registered.is_empty() {
                    remove(&mut value, "companions");
                } else {
                    set(&mut value, "companions", Value::Map(registered));
                }
            }
            Some(Value::Null) => {
                remove(&mut value, "companions");
            }
            _ => {}
        }
        Generation9(stamped(value, 9))
    }
}

/// 9 to 10: `env` of an engine block or an agent is a mapping of templates;
/// each name of the old list is the pass-through entry it always meant. A
/// declared `distiller` agent, which titling and distilling used to find by
/// that name, is named for both in `infrastructure` (a key already written is
/// kept), so what each launches is unchanged.
///
/// LOAD-BEARING: this step is pure and loses nothing (a name N becomes
/// `N: "${env:N}"`, exactly the old meaning), so a read of any older layer is
/// safe and never touches the file.
impl From<Generation9> for Generation10 {
    fn from(Generation9(mut value): Generation9) -> Generation10 {
        for section in ["engines", "agents"] {
            if let Some(Value::Map(blocks)) = entry_mut(&mut value, section) {
                for (_, block) in blocks.iter_mut() {
                    pass_through_env(block);
                }
            }
        }
        name_distiller(&mut value);
        Generation10(stamped(value, 10))
    }
}

/// The agent the infrastructure functions were hard-wired to.
const DISTILLER: &str = "distiller";

/// Name a declared `distiller` agent for each infrastructure function that
/// does not name one; with none declared, nothing is written.
fn name_distiller(value: &mut Value) {
    let declared =
        matches!(value.entry("agents"), Some(agents) if agents.entry(DISTILLER).is_some());
    if !declared {
        return;
    }
    if !matches!(value.entry("infrastructure"), Some(Value::Map(_))) {
        set(value, "infrastructure", Value::Map(Vec::new()));
    }
    let Some(infrastructure) = entry_mut(value, "infrastructure") else {
        return;
    };
    for function in super::schema::INFRASTRUCTURE {
        if infrastructure.entry(function).is_none() {
            set(infrastructure, function, text(DISTILLER));
        }
    }
}

/// Rewrite one block's `env` list of names as pass-through templates.
fn pass_through_env(block: &mut Value) {
    let Some(env) = entry_mut(block, "env") else {
        return;
    };
    let Value::Seq(names) = env else { return };
    if !names.iter().all(|n| matches!(n, Value::Str(_))) {
        return;
    }
    let entries: Vec<(String, Value)> = names
        .iter()
        .filter_map(Value::text)
        .map(|n| (n.clone(), Value::Str(format!("${{env:{n}}}"))))
        .collect();
    *env = Value::Map(entries);
}

/// The credential type an old `auth: token` meant, by engine: the FROZEN
/// table of the engines that existed when generation 10 was current (owner
/// ruling 2026-12-06). It names what those adapters offered then and is never
/// edited: an engine added later never wrote `token`.
const LEGACY_TOKEN: [(&str, &str); 2] = [
    ("claude-code", "subscription"),
    ("opencode", "provider-keys"),
];

/// 10 to 11: a setting with variants is `{ use: KEY, KEY: {..} }`.
/// - an agent's `engine: X` is `engine: { use: X }`, and its `engines:
///   { X: {..} }` blocks move under `engine`, beside `use`;
/// - an engine's `auth` word (`none`, `login`, `token`) is `auth: { use: .. }`
///   and `auth: { file: P }` is `auth: { use: login, login: { file: P } }`
///   (`auth: { env: [..] }` never gets here: [`refuse_ambiguous_auth`]);
/// - `runtime: X` (project, engine block, agent) is `runtime: { use: X }`;
/// - `isolation.base` moves into each container variant of the project's
///   `runtime`, as `base: { use: ctxloom | devcontainer | image, image: { ref } }`.
///
/// LOAD-BEARING: nothing is dropped. A key no rule names is carried as
/// written, and each rule rewrites the shape it names and no other.
impl From<Generation10> for Generation11 {
    fn from(Generation10(mut value): Generation10) -> Generation11 {
        lift_engines(&mut value);
        lift_agents(&mut value);
        lift_runtime(&mut value, "runtime");
        lift_image_base(&mut value);
        Generation11(stamped(value, 11))
    }
}

fn lift_engines(value: &mut Value) {
    let Some(Value::Map(engines)) = entry_mut(value, "engines") else {
        return;
    };
    for (engine, block) in engines.iter_mut() {
        lift_auth(engine, block);
        lift_runtime(block, "runtime");
    }
}

fn lift_auth(engine: &str, block: &mut Value) {
    let Some(auth) = entry_mut(block, "auth") else {
        return;
    };
    if let Some(lifted) = lifted_auth(engine, auth) {
        *auth = lifted;
    }
}

/// What an old `auth` of `engine` is as a `use:` mapping; none for a shape
/// this generation never wrote (left as written).
fn lifted_auth(engine: &str, auth: &Value) -> Option<Value> {
    match auth {
        Value::Str(word) => match word.as_str() {
            "none" | "login" => Some(map([("use", text(word))])),
            "token" => LEGACY_TOKEN
                .iter()
                .find(|(name, _)| *name == engine)
                .map(|(_, kind)| map([("use", text(kind))])),
            _ => None,
        },
        Value::Map(entries) if entries.len() == 1 && entries[0].0 == "file" => Some(map([
            ("use", text("login")),
            ("login", map([("file", entries[0].1.clone())])),
        ])),
        _ => None,
    }
}

fn is_use_form(auth: &Value) -> bool {
    auth.entry("use").is_some()
}

/// The `env` an old `auth` named, when it is the one form that cannot be
/// lifted without a guess: a mapping with an `env` list (with or without a
/// `file`). The block's path is `engines.<engine>.auth`.
pub(super) fn refuse_ambiguous_auth(value: &Value) -> Result<(), ConfigError> {
    let Some(Value::Map(engines)) = value.entry("engines") else {
        return Ok(());
    };
    for (engine, block) in engines {
        let Some(auth @ Value::Map(_)) = block.entry("auth") else {
            continue;
        };
        if is_use_form(auth) {
            continue;
        }
        if let Some(env) = auth.entry("env") {
            // an entry that is no variable name may be a secret written where a
            // name belongs: it is refused with the rest and never echoed
            let listed: Vec<String> = match env {
                Value::Seq(items) => items.iter().filter_map(Value::text).collect(),
                other => other.text().into_iter().collect(),
            };
            let names: Vec<String> = listed
                .into_iter()
                .filter(|name| super::engines::is_env_name(name))
                .collect();
            return Err(ConfigError::AuthAmbiguous {
                path: format!("engines.{engine}.auth"),
                names: names.join(", "),
            });
        }
    }
    Ok(())
}

fn lift_agents(value: &mut Value) {
    let Some(Value::Map(agents)) = entry_mut(value, "agents") else {
        return;
    };
    for (_, binding) in agents.iter_mut() {
        if !matches!(binding, Value::Map(_)) {
            continue;
        }
        lift_runtime(binding, "runtime");
        let named = match remove(binding, "engine") {
            Some(Value::Str(name)) if !name.is_empty() => Some(name),
            Some(Value::Str(_)) | None => None,
            Some(other) => {
                // A shape this generation never wrote: put back as it was.
                set(binding, "engine", other);
                continue;
            }
        };
        let blocks = remove(binding, "engines");
        let mut engine = Value::Map(Vec::new());
        if let Some(name) = named {
            set(&mut engine, "use", text(&name));
        }
        match blocks {
            Some(Value::Map(blocks)) => {
                for (name, block) in blocks {
                    set(&mut engine, &name, block);
                }
            }
            Some(other) => set(binding, "engines", other),
            None => {}
        }
        if !is_empty_map(&engine) {
            set(binding, "engine", engine);
        }
    }
}

/// `runtime: X` of `block` as `runtime: { use: X }`.
fn lift_runtime(block: &mut Value, key: &str) {
    if let Some(runtime) = entry_mut(block, key) {
        if let Value::Str(word) = runtime {
            *runtime = map([("use", text(word))]);
        }
    }
}

/// The word `isolation.base` said, as the image variant it names.
fn image_base(word: &str) -> Value {
    match word {
        "ctxloom" | "devcontainer" => map([("use", text(word))]),
        reference => map([
            ("use", text("image")),
            ("image", map([("ref", text(reference))])),
        ]),
    }
}

fn lift_image_base(value: &mut Value) {
    let Some(isolation) = entry_mut(value, "isolation") else {
        return;
    };
    let Some(Value::Str(word)) = remove(isolation, "base") else {
        return;
    };
    if is_empty_map(isolation) {
        remove(value, "isolation");
    }
    if !matches!(value.entry("runtime"), Some(Value::Map(_))) {
        set(value, "runtime", Value::Map(Vec::new()));
    }
    let Some(runtime) = entry_mut(value, "runtime") else {
        return;
    };
    for container in Runtime::CONTAINER_WORDS {
        if !matches!(runtime.entry(container), Some(Value::Map(_))) {
            set(runtime, container, Value::Map(Vec::new()));
        }
        if let Some(variant) = entry_mut(runtime, container) {
            if variant.entry("base").is_none() {
                set(variant, "base", image_base(&word));
            }
        }
    }
}

/// The registry of [`OLDEST`] to [`CURRENT`]: one forward step per
/// generation, checked when it is built.
pub(super) fn registry() -> &'static Registry<Generation11> {
    static REGISTRY: OnceLock<Registry<Generation11>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Registry::<Generation11>::builder(OLDEST, CURRENT)
            .forward::<Generation7, Generation8>(7)
            .forward::<Generation8, Generation9>(8)
            .forward::<Generation9, Generation10>(9)
            .forward::<Generation10, Generation11>(10)
            .build()
            .unwrap_or_else(|e| panic!("the config generations do not chain: {e:?}"))
    })
}

/// Why a stamp is not a generation this build reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Unreadable {
    Newer,
    Older,
}

/// Whether this build reads `found`, as tidemark's registry judges it; a stamp
/// too large for a version is newer than any.
pub(super) fn readable(found: u64) -> Result<u32, Unreadable> {
    let Ok(version) = u32::try_from(found) else {
        return Err(Unreadable::Newer);
    };
    match registry().readable(version) {
        Ok(()) => Ok(version),
        Err(MigrateError::TooNew { .. }) => Err(Unreadable::Newer),
        Err(_) => Err(Unreadable::Older),
    }
}

/// The document as the generation `found` (one [`readable`] answered), typed
/// as that generation's object.
fn loaded(value: Value, found: u32) -> Box<dyn Any> {
    match found {
        7 => Box::new(Generation7(value)),
        8 => Box::new(Generation8(value)),
        9 => Box::new(Generation9(value)),
        10 => Box::new(Generation10(value)),
        _ => Box::new(Generation11(value)),
    }
}

/// `value`, written at generation `found`, carried up to [`CURRENT`].
pub(super) fn migrate(value: Value, found: u32) -> Value {
    match registry().migrate(loaded(value, found), found) {
        Ok(migrated) => migrated.object.0,
        Err(e) => unreachable!("the steps cannot fail and `found` was readable: {e:?}"),
    }
}

#[cfg(test)]
#[path = "generations.test.rs"]
mod tests;
