//! The servers opencode will not carry because of a variable's value. opencode substitutes
//! `{env:NAME}` as raw text into its JSON config before parsing it ([`crate::carried`]), so a value
//! holding a `"`, a `\` or a line break breaks the config it lands in.

use std::collections::BTreeMap;

use run_ports::ServerWithheld;
use surface_ports::McpServer;

use crate::advice::OpencodeNotice;

/// The character of `value` that breaks the config, by name.
fn breaking(value: &str) -> Option<&'static str> {
    value.chars().find_map(|c| match c {
        '"' => Some("quote"),
        '\\' => Some("backslash"),
        '\n' | '\r' => Some("newline"),
        _ => None,
    })
}

/// Each variable a server reads through `${env:..}` in its args, env, url or headers, once.
fn read_by(server: &McpServer) -> Vec<String> {
    let texts = server
        .args
        .iter()
        .chain(server.env.values())
        .chain(std::iter::once(&server.url))
        .chain(server.headers.values());
    let mut names: Vec<String> = Vec::new();
    for name in texts.flat_map(|text| run_ports::native_names(text)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// A server for each of its variables whose current value in `env` breaks the config. An unset
/// variable is left to opencode, as before. The value is never kept.
pub(crate) fn withhold(
    servers: &[McpServer],
    env: &BTreeMap<String, String>,
) -> Vec<ServerWithheld> {
    servers
        .iter()
        .flat_map(|server| {
            read_by(server).into_iter().filter_map(|variable| {
                let why = breaking(env.get(&variable)?)?;
                Some(ServerWithheld {
                    server: server.name.clone(),
                    advice: Box::new(OpencodeNotice::ValueUnreadable {
                        server: server.name.clone(),
                        variable: variable.clone(),
                        why: why.to_string(),
                    }),
                    variable,
                })
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "withhold.test.rs"]
mod tests;
