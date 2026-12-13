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

/// `text` with each `${env:NAME}` in the engine's spelling. `opener` is where the engine's own
/// expansion begins (`${`, `{env:`): a literal part of the value that holds it, an unescaped `$$`
/// included, would be expanded by the engine as the user never meant, so the whole value is left
/// as written.
pub fn native_references(text: &str, opener: &str, spell: Spelling<'_>) -> String {
    let Ok(template) = Template::parse(text) else {
        return text.to_string();
    };
    if !template.parts().iter().any(is_env) {
        return text.to_string();
    }
    let mut out = String::new();
    for part in template.parts() {
        match part {
            Part::Literal(literal) if literal.contains(opener) => return text.to_string(),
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

/// The names the run itself sets for the engine: a pass-through of one would only be said as ignored,
/// for an entry nobody wrote.
fn run_sets(name: &str) -> bool {
    matches!(name, "HOME" | "PATH") || name.starts_with("CTXLOOM_")
}

/// The pass-through entries a launch must add to the engine's environment for the MCP servers it
/// carries: the engine reads each `${env:NAME}` of a server's args, env, url and headers itself, and
/// reads it from its own environment, which ctxloom builds from a bounded set. A name an entry
/// already sets (`existing`) is not added again, and each is added once, in order.
///
/// A server's reference is consent to give the SERVER a variable, not to change the engine's own
/// credential: a name in `governed` (the engine's credential variables, which its auth setting
/// decides) is withheld, said by the first server that reads it. A name the run sets itself is
/// skipped.
pub fn handed_on(
    inputs: &surface_ports::Inputs,
    existing: &[env_template::Entry],
    governed: &[&str],
) -> Handed {
    let mut handed = Handed::default();
    for server in &inputs.mcp {
        let texts = server
            .args
            .iter()
            .chain(server.env.values())
            .chain(std::iter::once(&server.url))
            .chain(server.headers.values());
        for name in texts.flat_map(|text| native_names(text)) {
            if run_sets(&name) {
                continue;
            }
            if governed.contains(&name.as_str()) {
                if !handed.withheld.iter().any(|w| w.variable == name) {
                    handed.withheld.push(Withheld {
                        server: server.name.clone(),
                        variable: name,
                    });
                }
                continue;
            }
            let held = existing
                .iter()
                .chain(&handed.entries)
                .any(|e| e.variable == name);
            if !held {
                handed
                    .entries
                    .push(env_template::Entry::pass_through(&name));
            }
        }
    }
    handed
}

/// What a launch hands on for the servers it carries.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Handed {
    /// The pass-through entries to add.
    pub entries: Vec<env_template::Entry>,
    /// The names withheld, said by the caller.
    pub withheld: Vec<Withheld>,
}

/// A name a server reads that the launch does not hand on.
#[derive(Debug, PartialEq, Eq)]
pub struct Withheld {
    pub server: String,
    pub variable: String,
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
