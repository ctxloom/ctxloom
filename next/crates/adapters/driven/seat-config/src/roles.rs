//! `roles/NAME.json`: a role as a person writes it. `[inferred]` shape (plan-b): `program`, `model`, `effort`, `settings`
//! (the program's own words, handed to its adapter), `guidance` (files), `place`, `same_folder`; a `name`, if the file has one,
//! is the file's own.

use std::path::{Path, PathBuf};

use coded_diagnostic::Diagnostic;
use file_system::{Fs, Kind};
use seat_ports::{Place, Refusal, Role};
use serde_json::{Map, Value};

use crate::error::ConfigError;
use crate::settings::Settings;

/// The modes of Claude's `permissions.defaultMode` that ask for what is not allowed.
const ASKING_MODES: [&str; 4] = ["default", "manual", "acceptEdits", "plan"];

/// The modes that never ask and act: `bypassPermissions` runs all, `auto` lets a classifier approve. `manual` is `default`.
pub const NO_PROMPT_MODES: [&str; 2] = ["bypassPermissions", "auto"];

/// The mode that never asks and denies instead: refused on the host, as not supported yet (it is no prompts-off mode).
pub const UNSUPPORTED_MODES: [&str; 1] = ["dontAsk"];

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
}

impl RoleFile {
    /// The `permissions.defaultMode` of the role's settings, if it has one.
    pub fn mode(&self) -> Option<String> {
        self.role
            .settings
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .and_then(|s| s["permissions"]["defaultMode"].as_str().map(str::to_owned))
    }

    /// Whether the role leaves the program's permission prompts off: its `permissions.defaultMode` is one that never asks
    /// ([`NO_PROMPT_MODES`]). `[inferred]` The words are Claude's; the program's own adapter should say this one day. A role
    /// carries no launch flag: the adapter passes none, so the mode in the settings is the one way.
    pub fn prompts_off(&self) -> bool {
        self.role
            .settings
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .and_then(|settings| {
                settings["permissions"]["defaultMode"]
                    .as_str()
                    .map(str::to_owned)
            })
            .is_some_and(|mode| NO_PROMPT_MODES.contains(&mode.as_str()))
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
pub fn read_role(fs: &dyn Fs, data: &Path, name: &str) -> Result<Option<RoleFile>, ConfigError> {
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
    parse(&file, name, &object).map(Some)
}

fn parse(file: &str, name: &str, object: &Map<String, Value>) -> Result<RoleFile, ConfigError> {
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
            // A mode that is not known is refused, not let through.
            let mode = &settings["permissions"]["defaultMode"];
            if !mode.is_null()
                && !mode.as_str().is_some_and(|m| {
                    ASKING_MODES.contains(&m)
                        || NO_PROMPT_MODES.contains(&m)
                        || UNSUPPORTED_MODES.contains(&m)
                })
            {
                let allowed: Vec<&str> = ASKING_MODES
                    .iter()
                    .chain(&NO_PROMPT_MODES)
                    .chain(&UNSUPPORTED_MODES)
                    .copied()
                    .collect();
                return Err(bad("settings.permissions.defaultMode", &allowed.join(", ")));
            }
            Some(settings.to_string())
        }
        Some(_) => return Err(bad("settings", "an object of the program's own settings")),
    };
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
) -> Result<Admitted, Refusal> {
    let read = read_role(fs, data, name).map_err(|e| {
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
    if let Some(mode) = file
        .mode()
        .filter(|m| UNSUPPORTED_MODES.contains(&m.as_str()))
    {
        return Err(Refusal::ModeNotSupported {
            role: name.to_owned(),
            mode,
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
