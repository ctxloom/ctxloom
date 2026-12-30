//! What of a project's dev container an image is made from (ISO-IMAGE-001). Only the image is taken: a Dockerfile with its
//! context, or the name of an image. What the dev container asks of the runtime or would run (mounts, rights, options, commands, an
//! environment, ports, features) is left out, and said. A dev container that says its tools in another way, such as several services,
//! is refused, naming what was found `[inferred]`.

use serde_json::Value;

use crate::error::RulesError;

/// What the image is made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// A Dockerfile and the folder it is built in, both relative to the project, and the literal build arguments it names.
    Dockerfile {
        file: String,
        context: String,
        target: Option<String>,
        args: Vec<(String, String)>,
    },
    /// The name of an image that the dev container says.
    Image(String),
}

/// One thing a dev container asked for that is not taken over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub key: &'static str,
    /// How many, for a key that holds a list.
    pub count: Option<usize>,
}

impl LeftOut {
    /// As the build says it: `2 mounts`, `"privileged"`, `postCreateCommand`.
    pub fn said(&self) -> String {
        match (self.key, self.count) {
            ("mounts", Some(n)) => format!("{n} mounts"),
            ("privileged", _) => "\"privileged\"".to_owned(),
            (key, Some(n)) => format!("{key} ({n})"),
            (key, None) => key.to_owned(),
        }
    }
}

/// A dev container as the build reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevContainer {
    pub base: Base,
    pub left_out: Vec<LeftOut>,
}

/// The keys at the top that ask for more than content, in the order that they are said.
const ASKS_MORE: [&str; 19] = [
    "mounts",
    "workspaceMount",
    "privileged",
    "capAdd",
    "securityOpt",
    "runArgs",
    "init",
    "containerUser",
    "containerEnv",
    "remoteEnv",
    "forwardPorts",
    "appPort",
    "features",
    "initializeCommand",
    "onCreateCommand",
    "updateContentCommand",
    "postCreateCommand",
    "postStartCommand",
    "postAttachCommand",
];

/// What `text` (the file's contents, JSON with comments) says, for the file that lies in `dir` (a folder of the project, relative to
/// it, with no `..`; empty for the project's own).
pub fn read(text: &str, dir: &str) -> Result<DevContainer, RulesError> {
    let json: Value = serde_json::from_str(&without_comments(text))
        .map_err(|e| RulesError::DevcontainerUnreadable { why: e.to_string() })?;
    let Some(top) = json.as_object() else {
        return Err(RulesError::DevcontainerUnreadable {
            why: "it is not an object".to_owned(),
        });
    };
    if top.contains_key("dockerComposeFile") {
        return Err(RulesError::DevcontainerServices {
            found: services_found(&json),
        });
    }
    let text_of = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_owned);
    let build = json.get("build");
    let dockerfile = text_of(build.and_then(|b| b.get("dockerfile")))
        .or_else(|| text_of(json.get("dockerFile")));
    let base = match (dockerfile, text_of(json.get("image"))) {
        (Some(file), _) => dockerfile_base(&json, dir, &file)?,
        (None, Some(image)) => Base::Image(image),
        (None, None) => {
            return Err(RulesError::DevcontainerNoImage {
                found: top.keys().cloned().collect::<Vec<_>>().join(", "),
            })
        }
    };
    let mut left_out = left_out_of(&json);
    if let Some(dropped) = dropped_args(&json) {
        left_out.push(dropped);
    }
    Ok(DevContainer { base, left_out })
}

fn dockerfile_base(json: &Value, dir: &str, file: &str) -> Result<Base, RulesError> {
    let build = json.get("build");
    let context = build
        .and_then(|b| b.get("context"))
        .or_else(|| json.get("context"))
        .and_then(Value::as_str)
        .unwrap_or(".");
    let args = build
        .and_then(|b| b.get("args"))
        .and_then(Value::as_object)
        .map(|args| {
            args.iter()
                .filter_map(|(k, v)| {
                    v.as_str()
                        .filter(|v| !v.contains("${"))
                        .map(|v| (k.clone(), v.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Base::Dockerfile {
        file: within_project(dir, file)?,
        context: within_project(dir, context)?,
        target: build
            .and_then(|b| b.get("target"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        args,
    })
}

/// The build arguments that name a variable of the machine (`${localEnv:HOME}`) are not given: the build reads nothing of it.
fn dropped_args(json: &Value) -> Option<LeftOut> {
    let args = json.get("build")?.get("args")?.as_object()?;
    let dropped = args
        .values()
        .filter(|v| v.as_str().is_none_or(|v| v.contains("${")))
        .count();
    (dropped > 0).then_some(LeftOut {
        key: "build.args",
        count: Some(dropped),
    })
}

fn left_out_of(json: &Value) -> Vec<LeftOut> {
    let mut found = Vec::new();
    for key in ASKS_MORE {
        let Some(value) = json.get(key) else { continue };
        let asks = match value {
            Value::Bool(on) => *on,
            Value::Array(items) => !items.is_empty(),
            Value::Object(items) => !items.is_empty(),
            Value::Null => false,
            _ => true,
        };
        if asks {
            found.push(LeftOut {
                key,
                count: value.as_array().map(Vec::len),
            });
        }
    }
    for key in ["options", "cacheFrom"] {
        if json.get("build").and_then(|b| b.get(key)).is_some() {
            found.push(LeftOut {
                key: if key == "options" {
                    "build.options"
                } else {
                    "build.cacheFrom"
                },
                count: None,
            });
        }
    }
    found
}

/// The compose files and the services that a dev container made of services names.
fn services_found(json: &Value) -> String {
    let words = |key: &str| match json.get(key) {
        Some(Value::String(one)) => Some(one.clone()),
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        _ => None,
    };
    ["dockerComposeFile", "service", "runServices"]
        .iter()
        .filter_map(|key| words(key).map(|value| format!("{key}: {value}")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// `relative`, as the folder `dir` of the project holds it, as a path of the project; refused when it leaves the project.
fn within_project(dir: &str, relative: &str) -> Result<String, RulesError> {
    let outside = || RulesError::DevcontainerOutside {
        path: relative.to_owned(),
    };
    if relative.starts_with('/') || relative.contains('\\') {
        return Err(outside());
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in dir.split('/').chain(relative.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(outside)?;
            }
            other => parts.push(other),
        }
    }
    Ok(if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    })
}

/// `text` with its `//` and `/* */` comments and the commas that stand before a closing bracket removed (a dev container's file is
/// JSON with comments); the contents of strings stay as they are.
pub fn without_comments(text: &str) -> String {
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
            (']' | '}', _) => {
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.truncate(kept - 1);
                }
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[path = "devcontainer.test.rs"]
mod tests;
