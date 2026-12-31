//! What a start carries of the commands, skills and hooks that a role brings: each item is its kind, its name, its content id and exactly
//! the content that the id was made of (a skill with its files), made by the start-maker from the library. The runner turns the same
//! content back into what the program is given, by the functions that the library's own launch uses, and checks the id first: content that
//! is not what its id says is never given to an agent.
//!
//! A hook's command can hold a secret, and it stands here as the author wrote it (the page's "whole"): what is said of an item names it
//! and shows none of its content.

use engine_ports::AuthoredHook;
use loadout::Kind;
use serde_json::{json, Value};
use surface_ports::{Command, Hook, Skill, SkillFile};
use words_v2::domain::{File, Piece};
use worker_ports::outside::{Whole, WholeFile};

use crate::gives;

/// A command, whole: its body and its description are what its id is of; its name is the owner's and the command's.
pub(crate) fn command_whole(name: &str, command: &Command) -> Whole {
    Whole {
        kind: Kind::Command,
        name: name.to_owned(),
        id: gives::command_id(&command.body, &command.description),
        text: json!({
            "name": command.name,
            "description": command.description,
            "body": command.body,
        })
        .to_string(),
        files: Vec::new(),
    }
}

/// A skill, whole: its files, each by its path.
pub(crate) fn skill_whole(name: &str, skill: &Skill) -> Whole {
    let files: Vec<(&str, &[u8])> = skill
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.bytes.as_slice()))
        .collect();
    Whole {
        kind: Kind::Skill,
        name: name.to_owned(),
        id: gives::skill_id(&files),
        text: String::new(),
        files: skill
            .files
            .iter()
            .map(|f| WholeFile {
                path: f.path.clone(),
                bytes: f.bytes.clone(),
                executable: f.executable,
            })
            .collect(),
    }
}

/// A hook, whole: what the id covers (its moment and name, what it runs, its tool) and what the program needs besides (its kind, its
/// timeout and whether it is asynchronous). `of_profile`: a profile brings it by itself, `<moment>/<place>`, and it has no name of its own.
pub(crate) fn hook_whole(name: &str, of_profile: bool, authored: &AuthoredHook) -> Whole {
    let hook = &authored.hook;
    let own = name.split_once('/').map_or("", |(_, rest)| rest);
    let id = if of_profile {
        gives::profile_hook_id(
            &authored.moment,
            &hook.command,
            &hook.args,
            &hook.prompt,
            &hook.tool,
        )
    } else {
        gives::hook_id(
            &authored.moment,
            own,
            &hook.command,
            &hook.args,
            &hook.prompt,
            &hook.tool,
        )
    };
    Whole {
        kind: Kind::Hook,
        name: name.to_owned(),
        id,
        text: json!({
            "of": if of_profile { "profile" } else { "bundle" },
            "moment": authored.moment,
            "name": own,
            "kind": hook.kind,
            "command": hook.command,
            "args": hook.args,
            "prompt": hook.prompt,
            "timeout": hook.timeout,
            "async": hook.is_async,
            "tool": hook.tool,
        })
        .to_string(),
        files: Vec::new(),
    }
}

/// The piece of the start that stands for it.
pub(crate) fn piece_of(whole: &Whole) -> Piece {
    Piece {
        name: whole.name.clone(),
        id: whole.id.clone(),
        text: whole.text.clone(),
        files: whole
            .files
            .iter()
            .map(|f| File {
                path: f.path.clone(),
                content: f.bytes.clone(),
                executable: f.executable,
            })
            .collect(),
    }
}

fn mismatch(kind: &str, piece: &Piece) -> String {
    format!(
        "the {kind} {} of the start is not what its content id says: it is not given",
        piece.name
    )
}

fn unreadable(kind: &str, piece: &Piece) -> String {
    format!(
        "the {kind} {} of the start cannot be read: it is not given",
        piece.name
    )
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

/// The command as the program is given it, from its piece; its id is checked.
pub(crate) fn to_command(piece: &Piece) -> Result<Command, String> {
    let value: Value =
        serde_json::from_str(&piece.text).map_err(|_| unreadable("command", piece))?;
    let read = || {
        Some(Command {
            name: text(&value, "name")?,
            description: text(&value, "description")?,
            body: text(&value, "body")?,
        })
    };
    let command = read().ok_or_else(|| unreadable("command", piece))?;
    if gives::command_id(&command.body, &command.description) != piece.id {
        return Err(mismatch("command", piece));
    }
    Ok(command)
}

/// The skill as the program is given it, from its piece (the name and the description are those of its `SKILL.md`, as the library has
/// them, the name its own where that says none); its id is checked.
pub(crate) fn to_skill(name: &str, piece: &Piece) -> Result<Skill, String> {
    let files: Vec<SkillFile> = piece
        .files
        .iter()
        .map(|f| SkillFile {
            path: f.path.clone(),
            bytes: f.content.clone(),
            executable: f.executable,
        })
        .collect();
    let of: Vec<(&str, &[u8])> = files
        .iter()
        .map(|f| (f.path.as_str(), f.bytes.as_slice()))
        .collect();
    if gives::skill_id(&of) != piece.id {
        return Err(mismatch("skill", piece));
    }
    Ok(crate::brings::skill_from_files(name, files))
}

/// The hook as the program is given it, from its piece; its id is checked.
pub(crate) fn to_hook(piece: &Piece) -> Result<AuthoredHook, String> {
    let value: Value = serde_json::from_str(&piece.text).map_err(|_| unreadable("hook", piece))?;
    let read = || {
        let args = value
            .get("args")?
            .as_array()?
            .iter()
            .map(|a| a.as_str().map(str::to_owned))
            .collect::<Option<Vec<String>>>()?;
        Some((
            AuthoredHook {
                moment: text(&value, "moment")?,
                hook: Hook {
                    kind: text(&value, "kind")?,
                    command: text(&value, "command")?,
                    args,
                    prompt: text(&value, "prompt")?,
                    timeout: value.get("timeout")?.as_i64()?,
                    is_async: value.get("async")?.as_bool()?,
                    tool: text(&value, "tool")?,
                    matcher: String::new(),
                    on_failure: None,
                },
            },
            text(&value, "name")?,
            text(&value, "of")? == "profile",
        ))
    };
    let (authored, own, of_profile) = read().ok_or_else(|| unreadable("hook", piece))?;
    let hook = &authored.hook;
    let id = if of_profile {
        gives::profile_hook_id(
            &authored.moment,
            &hook.command,
            &hook.args,
            &hook.prompt,
            &hook.tool,
        )
    } else {
        gives::hook_id(
            &authored.moment,
            &own,
            &hook.command,
            &hook.args,
            &hook.prompt,
            &hook.tool,
        )
    };
    if id != piece.id {
        return Err(mismatch("hook", piece));
    }
    Ok(authored)
}

#[cfg(test)]
#[path = "start_pieces.test.rs"]
mod tests;
