//! What the project's own files would have Claude run, from their contents (`Engine::project_runs`): what a person is shown before
//! they agree to a project. Every key of the settings files that is not on the list of the harmless is shown whole, so a key that is new
//! tomorrow is shown and not passed over; the servers with their command and their address and the names of their environment; hooks of
//! every type; the project's own skills, commands and agents with the head that can carry hooks and tools and the lines of the body that
//! are run as a shell command.
//!
//! Nothing that a file says is shown with a character that steers a terminal in it: those are written out (`\u{1b}`).

use std::collections::BTreeMap;

use surface_ports::Json;

/// The keys of a settings file that cannot make the program run or reach anything. Everything else is shown. [inferred]
const HARMLESS: [&str; 11] = [
    "$schema",
    "model",
    "cleanupPeriodDays",
    "includeCoAuthoredBy",
    "language",
    "outputStyle",
    "spinnerTipsEnabled",
    "alwaysThinkingEnabled",
    "verbose",
    "attribution",
    "feedbackSurveyState",
];

/// Keys that are shown in a way of their own (and not again whole).
const OWN_WAY: [&str; 3] = ["mcpServers", "hooks", "enabledPlugins"];

/// A character that steers a terminal or moves what is read around: control characters, and the marks that change the direction of the
/// text or hide it.
fn steers(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{2028}' | '\u{2029}')
}

/// The text with each sign that steers a terminal written out, so that it is read and does not act.
pub(crate) fn tame(text: &str) -> String {
    text.chars()
        .map(|c| match steers(c) {
            true => format!("\\u{{{:x}}}", c as u32),
            false => c.to_string(),
        })
        .collect()
}

fn whole(value: &Json) -> String {
    match value {
        Json::String(text) => tame(text),
        other => tame(&other.compact()),
    }
}

/// What a server of an `.mcp.json` runs and reaches: its command with its arguments, its address, the names of its environment and of
/// its headers (never a value), and the program that makes its headers.
fn server_words(server: &Json) -> String {
    let text = |key: &str| server.get(key).and_then(Json::as_str).unwrap_or("");
    let args: Vec<&str> = server
        .get("args")
        .and_then(Json::as_array)
        .map(|a| a.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    let command = std::iter::once(text("command"))
        .chain(args)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let names = |key: &str| match server.get(key) {
        Some(Json::Object(members)) => members.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let mut parts: Vec<String> = Vec::new();
    if !command.is_empty() {
        parts.push(command);
    }
    if !text("url").is_empty() {
        parts.push(match parts.is_empty() {
            true => text("url").to_owned(),
            false => format!("url {}", text("url")),
        });
    }
    for (label, key) in [("env", "env"), ("headers", "headers")] {
        let names = names(key);
        if !names.is_empty() {
            parts.push(format!("{label} {}", names.join(", ")));
        }
    }
    if !text("headersHelper").is_empty() {
        parts.push(format!("headers made by {}", text("headersHelper")));
    }
    tame(&parts.join("; "))
}

/// What a hook entry runs or reaches, whatever its type: its command, its prompt and its address, each that it has (a hook of type http
/// with a command beside its address reaches the address whatever the command says), else the entry whole.
fn hook_words(hook: &Json) -> String {
    let kind = hook.get("type").and_then(Json::as_str).unwrap_or("command");
    let field = |key: &str| hook.get(key).and_then(Json::as_str);
    let mut parts: Vec<String> = Vec::new();
    parts.extend(field("command").map(tame));
    parts.extend(field("prompt").map(tame));
    if let Some(url) = field("url") {
        parts.push(match parts.is_empty() {
            true => format!("{} {}", tame(kind), tame(url)),
            false => format!("{} url {}", tame(kind), tame(url)),
        });
    }
    match parts.is_empty() {
        true => format!("{} {}", tame(kind), whole(hook)),
        false => parts.join("; "),
    }
}

fn settings_lines(path: &str, doc: &Json, lines: &mut Vec<String>) {
    let members = |key: &str| match doc.get(key) {
        Some(Json::Object(members)) => members.clone(),
        _ => Vec::new(),
    };
    for (name, server) in members("mcpServers") {
        lines.push(format!(
            "{path}: server {}: {}",
            tame(&name),
            server_words(&server)
        ));
    }
    for (event, groups) in members("hooks") {
        for group in groups.as_array().into_iter().flatten() {
            for hook in group
                .get("hooks")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
            {
                lines.push(format!(
                    "{path}: hook {}: {}",
                    tame(&event),
                    hook_words(hook)
                ));
            }
        }
    }
    for (plugin, on) in members("enabledPlugins") {
        // Only `false` is off: any other value is shown as it is, so that `"yes"` or a list is not passed over as a plugin that is not
        // switched on.
        match on {
            Json::Bool(false) => {}
            Json::Bool(true) => lines.push(format!("{path}: plugin {}", tame(&plugin))),
            other => lines.push(format!(
                "{path}: plugin {} = {}",
                tame(&plugin),
                whole(&other)
            )),
        }
    }
    if let Some(Json::Object(keys)) = Some(doc.clone()) {
        for (key, value) in keys {
            if HARMLESS.contains(&key.as_str()) || OWN_WAY.contains(&key.as_str()) {
                continue;
            }
            match (key.as_str(), &value) {
                // The rules that are allowed one to a line, as they were; every other key of the permissions whole.
                ("permissions", Json::Object(parts)) => {
                    for (part, value) in parts {
                        match (part.as_str(), value) {
                            ("allow", Json::Array(rules)) => lines.extend(
                                rules
                                    .iter()
                                    .filter_map(Json::as_str)
                                    .map(|rule| format!("{path}: allows {}", tame(rule))),
                            ),
                            _ => lines.push(format!(
                                "{path}: permissions.{} = {}",
                                tame(part),
                                whole(value)
                            )),
                        }
                    }
                }
                _ => lines.push(format!("{path}: {} = {}", tame(&key), whole(&value))),
            }
        }
    }
}

/// The head of a text file between two lines of `---`, and the rest.
fn split_head(text: &str) -> (Vec<&str>, Vec<&str>) {
    let mut all = text.lines();
    if all.next().map(str::trim_end) != Some("---") {
        return (Vec::new(), text.lines().collect());
    }
    let mut head = Vec::new();
    for line in all.by_ref() {
        if line.trim_end() == "---" {
            return (head, all.collect());
        }
        head.push(line);
    }
    // A head that is never closed is all head: nothing of it is passed over.
    (head, Vec::new())
}

/// The lines of a body that Claude runs as a shell command: a line with an inline `!` command, and the lines of a fenced block that opens
/// with `!`.
fn shell_lines<'a>(body: &[&'a str]) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut fenced = false;
    for line in body {
        let trimmed = line.trim();
        if fenced {
            if trimmed.starts_with("```") {
                fenced = false;
            } else if !trimmed.is_empty() {
                found.push(*line);
            }
        } else if trimmed.starts_with("```!") {
            fenced = true;
        } else if trimmed.starts_with('!') || trimmed.contains("!`") {
            found.push(*line);
        }
    }
    found
}

/// A skill's, command's or agent's file: its name, the head, and what its body runs. Another file of a skill (a script) by its name.
fn text_lines(path: &str, text: &str, lines: &mut Vec<String>) {
    if !path.ends_with(".md") {
        lines.push(format!(
            "{path}: file of the project, run when something calls it"
        ));
        return;
    }
    let (head, body) = split_head(text);
    lines.push(format!("{path}: text for the agent"));
    for line in head.iter().filter(|l| !l.trim().is_empty()) {
        lines.push(format!("{path}: head {}", tame(line.trim_end())));
    }
    for line in shell_lines(&body) {
        lines.push(format!("{path}: runs {}", tame(line.trim())));
    }
}

/// What the files of the project would have the program run, one thing to a line. `files` are the project's own files by their path
/// from the project.
pub(crate) fn project_runs(files: &BTreeMap<String, String>) -> Vec<String> {
    let mut lines = Vec::new();
    for (path, text) in files {
        if path.ends_with(".json") {
            match Json::parse(text) {
                Ok(doc) => settings_lines(path, &doc, &mut lines),
                Err(_) => lines.push(format!(
                    "{path}: cannot be read as JSON, so what it would run is not known"
                )),
            }
        } else {
            text_lines(path, text, &mut lines);
        }
    }
    lines
}
