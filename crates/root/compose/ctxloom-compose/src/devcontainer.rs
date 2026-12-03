//! The project's devcontainer, found where the devcontainer spec puts it and
//! read as far as an agent image's base needs: a Dockerfile and its build
//! context, or that it is a compose devcontainer.
//!
//! The locations, in order: `.devcontainer/devcontainer.json`,
//! `.devcontainer.json`, then `.devcontainer/<folder>/devcontainer.json`.
//! More than one folder, with neither of the first two present, is ambiguous
//! and refused, never guessed.

use std::path::{Component, Path, PathBuf};

use file_system::Fs;
use isolation_ports::Devcontainer;
use serde_json::Value;

use crate::LibError;

const DIR: &str = ".devcontainer";
const FILE: &str = "devcontainer.json";

/// The project's devcontainer under `project`, if it has one.
pub fn detect(fs: &dyn Fs, project: &Path) -> Result<Option<Devcontainer>, LibError> {
    let Some(found) = locate(fs, project)? else {
        return Ok(None);
    };
    read(fs, &found).map(Some)
}

fn locate(fs: &dyn Fs, project: &Path) -> Result<Option<PathBuf>, LibError> {
    let dir = project.join(DIR);
    for direct in [dir.join(FILE), project.join(format!(".{FILE}"))] {
        if is_file(fs, &direct) {
            return Ok(Some(direct));
        }
    }
    let mut folders: Vec<PathBuf> = fs
        .read_dir(&dir)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| dir.join(entry.name).join(FILE))
        .filter(|path| is_file(fs, path))
        .collect();
    folders.sort();
    match folders.len() {
        0 => Ok(None),
        1 => Ok(folders.pop()),
        _ => Err(LibError::DevcontainerAmbiguous {
            paths: folders
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
        }),
    }
}

fn is_file(fs: &dyn Fs, path: &Path) -> bool {
    fs.metadata(path)
        .is_ok_and(|meta| meta.kind == file_system::Kind::File)
}

fn read(fs: &dyn Fs, path: &Path) -> Result<Devcontainer, LibError> {
    let unreadable = |detail: String| LibError::DevcontainerUnreadable {
        path: path.display().to_string(),
        detail,
    };
    let text = fs
        .read_to_string(path)
        .map_err(|e| unreadable(e.to_string()))?;
    let json: Value =
        serde_json::from_str(&without_comments(&text)).map_err(|e| unreadable(e.to_string()))?;
    let here = path.parent().unwrap_or(Path::new("."));
    let text_at = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_string);
    let build = json.get("build");
    let build_file = text_at(build.and_then(|b| b.get("dockerfile")))
        .or_else(|| text_at(json.get("dockerFile")));
    let context = text_at(build.and_then(|b| b.get("context")))
        .or_else(|| text_at(json.get("context")))
        .unwrap_or_else(|| ".".to_string());
    let display = |p: PathBuf| p.display().to_string();
    Ok(Devcontainer {
        path: display(path.to_path_buf()),
        compose: json.get("dockerComposeFile").is_some(),
        containerfile: build_file
            .map(|file| display(resolved(here, &file)))
            .unwrap_or_default(),
        context: display(resolved(here, &context)),
    })
}

/// `relative` under `base`, `.` and `..` folded away without touching the disk.
fn resolved(base: &Path, relative: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for part in base.join(relative).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `text` with its `//` and `/* */` comments removed (devcontainer.json is
/// JSON with comments); string contents are kept as they are. Trailing commas
/// are not handled: such a file is unreadable.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next()),
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                out.push(c);
            }
            ('/', Some('/')) => {
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for skipped in chars.by_ref() {
                    if last == '*' && skipped == '/' {
                        break;
                    }
                    last = skipped;
                }
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[path = "devcontainer.test.rs"]
mod tests;
