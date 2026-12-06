//! The variant sets an engine adapter declares, as plain data: which engines
//! exist and which credential types each offers. Open over closed: the config
//! reader holds no list of engines; the composition hands it what the
//! adapters declare, and a `use:` naming anything else is refused with a code.

use tidemark_files::Value;

use crate::error::ConfigError;

/// One engine an adapter declares.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeclaredEngine {
    /// The key under `engines` and the value of an agent's `engine.use`.
    pub name: String,
    /// The credential types its `auth.use` may name, the default first.
    pub auth_types: Vec<String>,
}

/// Every engine the adapters declare.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Declared {
    pub engines: Vec<DeclaredEngine>,
}

impl Declared {
    /// The engine called `name`, if an adapter declares it.
    pub fn engine(&self, name: &str) -> Option<&DeclaredEngine> {
        let _ = name;
        todo!("declared engine lookup")
    }
}

/// Judge every `use:` of an upcast, merged tree against what is declared:
/// each key of `engines`, each agent's `engine.use`, each `auth.use`
/// (of an engine block and of an agent's). Unselected variant blocks are
/// named by their keys and judged the same way; nothing is resolved.
///
/// # Errors
/// [`ConfigError::UnknownVariant`] for the first name no adapter declares.
pub fn check_variants(tree: &Value, declared: &Declared) -> Result<(), ConfigError> {
    let _ = (tree, declared);
    todo!("check_variants")
}

#[cfg(test)]
#[path = "declared.test.rs"]
mod tests;
