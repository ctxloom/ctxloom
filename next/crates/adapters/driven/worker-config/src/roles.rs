//! `roles/NAME.json`: a role as a person writes it. `[inferred]` shape (plan-b): `program`, `model`, `effort`, `settings`
//! (the program's own words, handed to its adapter), `guidance` (files), `place`, `same_folder`; a `name`, if the file has one,
//! is the file's own.

use std::path::{Path, PathBuf};

use coded_diagnostic::Diagnostic;
use file_system::{Fs, Kind};
use serde_json::{Map, Value};
use worker_ports::{Mode, ModeReader, Place, Refusal, Role};

use crate::error::ConfigError;
use crate::settings::Settings;

const KEYS: [&str; 8] = [
    "name",
    "program",
    "model",
    "effort",
    "settings",
    "guidance",
    "place",
    "same_folder",
];

/// A role read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleFile {
    pub role: Role,
    /// The files of its guidance, in the order the role gives them, as written.
    pub guidance: Vec<PathBuf>,
    /// What the role's settings say of the permission mode, as the program's adapter reads them.
    pub mode: Mode,
}

impl RoleFile {
    /// Whether the role leaves the program's permission prompts off.
    pub fn prompts_off(&self) -> bool {
        self.mode == Mode::NoPrompts
    }
}

fn file_of(data: &Path, role: &str) -> PathBuf {
    data.join("roles").join(format!("{role}.json"))
}

/// The names of the roles there are, from the files of `roles/`, in order.
pub fn role_names(fs: &dyn Fs, data: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs
        .read_dir(&data.join("roles"))
        .map(|entries| {
            entries
                .into_iter()
                .filter(|e| e.kind == Kind::File)
                .filter_map(|e| {
                    e.name
                        .to_str()
                        .and_then(|n| n.strip_suffix(".json"))
                        .map(str::to_owned)
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The role `name`: `None` when it has no file, an error when its file is not as it must be.
pub fn read_role(
    fs: &dyn Fs,
    data: &Path,
    name: &str,
    reading: ModeReader,
) -> Result<Option<RoleFile>, ConfigError> {
    let path = file_of(data, name);
    let file = path.display().to_string();
    let text = match fs.read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(ConfigError::Unreadable {
                file,
                ext_err_txt: e.to_string(),
            })
        }
    };
    let value: Value = serde_json::from_str(&text).map_err(|e| ConfigError::NotJson {
        file: file.clone(),
        ext_err_txt: e.to_string(),
    })?;
    let Value::Object(object) = value else {
        return Err(ConfigError::NotJson {
            file,
            ext_err_txt: "it holds no object".into(),
        });
    };
    parse(&file, name, &object, reading).map(Some)
}

fn parse(
    file: &str,
    name: &str,
    object: &Map<String, Value>,
    reading: ModeReader,
) -> Result<RoleFile, ConfigError> {
    let allowed = KEYS.join(", ");
    if let Some(key) = object.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(ConfigError::BadKey {
            file: file.to_owned(),
            key: key.clone(),
            allowed,
        });
    }
    let bad = |key: &str, allowed: &str| ConfigError::BadValue {
        file: file.to_owned(),
        key: key.to_owned(),
        allowed: allowed.to_owned(),
    };
    let text = |key: &str, required: bool| -> Result<String, ConfigError> {
        match object.get(key) {
            None if required => Err(ConfigError::MissingKey {
                file: file.to_owned(),
                key: key.to_owned(),
                allowed: "a program's name or path".into(),
            }),
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(s)) if !(required && s.is_empty()) => Ok(s.clone()),
            Some(_) => Err(bad(key, "a text")),
        }
    };
    if let Some(given) = object.get("name") {
        if given.as_str() != Some(name) {
            return Err(bad("name", &format!("the name of the file, {name}")));
        }
    }
    let program = text("program", true)?;
    let model = text("model", false)?;
    let effort = text("effort", false)?;
    let place = match object.get("place").map(Value::as_str) {
        Some(Some("host")) => Place::Host,
        Some(Some("container")) => Place::Container,
        // A role that names no place is refused like one that names a wrong one: neither is taken by accident.
        None | Some(_) => return Err(bad("place", "host, container")),
    };
    let same_folder = match object.get("same_folder") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad("same_folder", "true, false")),
    };
    let settings = match object.get("settings") {
        None | Some(Value::Null) => None,
        Some(settings @ Value::Object(_)) => {
            // The settings are the permissions document itself: a `permissions` inside it has no effect in claude's settings file,
            // so a role that wrote its mode there would pass as one that asks while claude asks nothing, or the reverse.
            if settings.get("permissions").is_some() {
                return Err(bad(
                    "settings.permissions",
                    "the permission words themselves (defaultMode, allow, deny, ask), not inside a permissions key",
                ));
            }
            let text = settings.to_string();
            Some(text)
        }
        Some(_) => return Err(bad("settings", "an object of the program's own settings")),
    };
    // A mode that is not known is refused, not let through.
    let mode = reading(settings.as_deref());
    if let Mode::Unknown { allowed } = &mode {
        return Err(bad("settings.defaultMode", &allowed.join(", ")));
    }
    let guidance = match object.get("guidance") {
        None => Vec::new(),
        Some(Value::Array(files)) => files
            .iter()
            .map(|f| f.as_str().map(PathBuf::from))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("guidance", "a list of file paths"))?,
        Some(_) => return Err(bad("guidance", "a list of file paths")),
    };
    Ok(RoleFile {
        role: Role {
            name: name.to_owned(),
            program,
            model,
            effort,
            settings,
            same_folder,
            place,
        },
        guidance,
        mode,
    })
}

/// A role that may be opened, and whether its prompts are off (the setting allowed it on the host).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub file: RoleFile,
    /// The opening says that the role has its prompts off.
    pub prompts_off: bool,
}

/// The role `name`, if it may be opened: one that is not there, one with a fault in its file, one that says container (not
/// available in this slice) and one with its prompts off (unless the setting allows it on the host) are refused, typed.
pub fn admit_role(
    fs: &dyn Fs,
    data: &Path,
    name: &str,
    settings: &Settings,
    reading: ModeReader,
) -> Result<Admitted, Refusal> {
    let read = read_role(fs, data, name, reading).map_err(|e| {
        let (file, key, allowed) = e.parts();
        Refusal::RoleInvalid {
            role: name.to_owned(),
            file: file.to_owned(),
            key: key.to_owned(),
            allowed,
            problem: e.code().to_owned(),
        }
    })?;
    let file = read.ok_or_else(|| Refusal::NoSuchRole {
        role: name.to_owned(),
        roles: role_names(fs, data),
    })?;
    if file.role.place == Place::Container {
        return Err(Refusal::NoContainer {
            role: name.to_owned(),
        });
    }
    if let Mode::Unsupported(mode) = &file.mode {
        return Err(Refusal::ModeNotSupported {
            role: name.to_owned(),
            mode: mode.clone(),
        });
    }
    let prompts_off = file.prompts_off();
    if prompts_off && !settings.allow_prompts_off_on_host {
        return Err(Refusal::PromptsOff {
            role: name.to_owned(),
        });
    }
    Ok(Admitted { file, prompts_off })
}
