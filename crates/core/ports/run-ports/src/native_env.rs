//! A reference to the caller's variable (`${env:NAME}`) in an MCP server's
//! value, in the engine's OWN spelling of it. The engine reads the variable
//! when it starts the server, so the secret is never written into the
//! configuration ctxloom generates; ctxloom does not resolve it, and does not
//! police an unset variable (each engine does what it does).
//!
//! A value is rewritten only when it holds an `${env:..}` reference and
//! every reference in it is one the engine can spell: any other value (plain
//! text, a `$`, a reference of another source, one the engine cannot
//! express) is the same bytes back.

use env_template::{Part, Source, Template};

/// How an engine spells a read of the caller's variable `name` (with
/// `default`, what stands in when it is unset), or none where it has no way
/// to say so.
pub type Spelling<'a> = &'a dyn Fn(&str, Option<&str>) -> Option<String>;

/// `text` with each `${env:NAME}` in the engine's spelling.
pub fn native_references(text: &str, spell: Spelling<'_>) -> String {
    let Ok(template) = Template::parse(text) else {
        return text.to_string();
    };
    if !template.parts().iter().any(is_env) {
        return text.to_string();
    }
    let mut out = String::new();
    for part in template.parts() {
        match part {
            Part::Literal(literal) => out.push_str(literal),
            Part::Ref {
                source: Source::Env,
                name,
                default,
            } => match spell(name, default.as_deref()) {
                Some(spelled) => out.push_str(&spelled),
                None => return text.to_string(),
            },
            Part::Ref { .. } => return text.to_string(),
        }
    }
    out
}

/// The caller variables `text` reads through `${env:..}`, once each, in order.
pub fn native_names(text: &str) -> Vec<String> {
    let Ok(template) = Template::parse(text) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for part in template.parts() {
        if let Part::Ref {
            source: Source::Env,
            name,
            ..
        } = part
        {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    names
}

/// The pass-through entries a launch must add to the engine's environment for the MCP servers it
/// carries: the engine reads each `${env:NAME}` of a server's args, env, url and headers itself, and
/// reads it from its own environment, which ctxloom builds from a bounded set. A name an entry
/// already sets (`existing`) is not added again, and each is added once, in order.
pub fn handed_on(
    inputs: &surface_ports::Inputs,
    existing: &[env_template::Entry],
) -> Vec<env_template::Entry> {
    let mut entries: Vec<env_template::Entry> = Vec::new();
    for server in &inputs.mcp {
        let texts = server
            .args
            .iter()
            .chain(server.env.values())
            .chain(std::iter::once(&server.url))
            .chain(server.headers.values());
        for name in texts.flat_map(|text| native_names(text)) {
            let held = existing.iter().chain(&entries).any(|e| e.variable == name);
            if !held {
                entries.push(env_template::Entry::pass_through(&name));
            }
        }
    }
    entries
}

fn is_env(part: &Part) -> bool {
    matches!(
        part,
        Part::Ref {
            source: Source::Env,
            ..
        }
    )
}

#[cfg(test)]
#[path = "native_env.test.rs"]
mod tests;
