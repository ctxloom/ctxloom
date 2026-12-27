//! `roles/NAME.json`: a role as a person writes it. `[inferred]` shape (plan-b): `program`, `model`, `effort`, `settings`
//! (the program's own words, handed to its adapter), `guidance` (files), `place`, `same_folder`; a `name`, if the file has one,
//! is the file's own.

use std::path::{Path, PathBuf};

use file_system::{Fs, Kind};
use seat_ports::{Place, Role};
use serde_json::{Map, Value};

use crate::error::ConfigError;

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
    /// Whether the role leaves the program's permission prompts off. `[inferred]` The words are Claude's: its settings'
    /// `permissions.defaultMode` is `bypassPermissions`; the program's own adapter should say this one day.
    pub fn prompts_off(&self) -> bool {
        self.role
            .settings
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .is_some_and(|settings| {
                settings["permissions"]["defaultMode"].as_str() == Some("bypassPermissions")
            })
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
        None | Some(Some("host")) => Place::Host,
        Some(Some("container")) => Place::Container,
        Some(_) => return Err(bad("place", "host, container")),
    };
    let same_folder = match object.get("same_folder") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad("same_folder", "true, false")),
    };
    let settings = match object.get("settings") {
        None | Some(Value::Null) => None,
        Some(settings @ Value::Object(_)) => Some(settings.to_string()),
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
