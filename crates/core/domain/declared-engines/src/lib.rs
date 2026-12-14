//! The variant sets an engine adapter declares, as plain data: which engines
//! exist and which credential types each offers. Open over closed: the config
//! reader holds no list of engines; the composition collects what the
//! adapters declare (the engine port's `declared`) and hands it to the
//! reader, and a `use:` naming anything else is refused with a code.

/// One engine an adapter declares.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeclaredEngine {
    /// The key under `engines` and the value of an agent's `engine.use`.
    pub name: String,
    /// The credential types its `auth.use` may name, the default first.
    pub auth_types: Vec<String>,
    /// The environment variables the engine's auth setting governs: its credential
    /// names. A project's config may not hand one on (R-env-ref-policy).
    pub governed_env: Vec<String>,
}

impl DeclaredEngine {
    /// An engine called `name` offering `auth_types`, the default first.
    pub fn new(name: &str, auth_types: &[&str]) -> DeclaredEngine {
        DeclaredEngine {
            name: name.to_string(),
            auth_types: auth_types.iter().map(ToString::to_string).collect(),
            governed_env: Vec::new(),
        }
    }

    /// This engine, governing the environment variables `names`.
    pub fn governing(mut self, names: &[&str]) -> DeclaredEngine {
        self.governed_env = names.iter().map(ToString::to_string).collect();
        self
    }

    /// The credential type used when none is selected: the first declared.
    pub fn default_auth(&self) -> Option<&str> {
        self.auth_types.first().map(String::as_str)
    }
}

/// Every engine the adapters declare.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Declared {
    pub engines: Vec<DeclaredEngine>,
}

impl Declared {
    /// The engine called `name`, if an adapter declares it.
    pub fn engine(&self, name: &str) -> Option<&DeclaredEngine> {
        self.engines.iter().find(|engine| engine.name == name)
    }

    /// The declared engines' names, in the order declared.
    pub fn names(&self) -> Vec<&str> {
        self.engines
            .iter()
            .map(|engine| engine.name.as_str())
            .collect()
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
