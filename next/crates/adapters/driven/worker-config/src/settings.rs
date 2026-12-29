//! `config.json`: the settings of the home. `[inferred]` shape: a flat object, each key the name `config show` gives the
//! setting (`ask.wait`), a time written as today's ctxloom writes one (`5m`, `1h 30m`, `24h`), and the flag
//! `allow_prompts_off_on_host`. A key that is not here is not set, and its value is ctxloom's own choice.

use std::path::{Path, PathBuf};
use std::time::Duration;

use file_system::Fs;
use serde_json::Value;
use tree_ports::IgnoredRule;
use worker_ports::{Setting, SettingValue};

use crate::error::ConfigError;

/// The setting that lets a role with its prompts off run on the host. Off unless set.
pub const ALLOW_PROMPTS_OFF_ON_HOST: &str = "allow_prompts_off_on_host";

/// The folders that hold build output: a close throws away what version control ignores in them. `[inferred]` name.
pub const BUILD_FOLDERS: &str = "tree.build-folders";
/// How much of what version control ignores outside them a close keeps, in bytes, for one file. `[inferred]` name.
pub const IGNORED_SIZE: &str = "tree.ignored-size";
/// The model that makes the title of a conversation; empty: none is made, and no call is paid for. `config show` lists it.
pub const TITLE_MODEL: &str = "title.model";
/// The directory of today's ctxloom (its home layer of the library): an absolute path, or empty for `~/.ctxloom` of the account the
/// daemon runs as. The daemon reads it and hands the place on to every runner. `[inferred]` name.
pub const LIBRARY_DIR: &str = "library.dir";

pub const ASK_WAIT: &str = "ask.wait";
pub const GIVE_UP_AFTER: &str = "child.give-up-after";
pub const LONGEST_WAIT: &str = "child.longest-wait";
pub const STOP_WAIT: &str = "stop.wait";
pub const TURN_WAIT: &str = "upgrade.turn-wait";

/// The keys of the five times, in the order `config show` lists them.
pub const TIMES: [&str; 5] = [ASK_WAIT, GIVE_UP_AFTER, LONGEST_WAIT, STOP_WAIT, TURN_WAIT];

/// The settings in force, and which of them the file set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How long an ask waits for an answer.
    pub ask_wait: Duration,
    /// How long a child that keeps crashing goes on before it is given up.
    pub child_give_up_after: Duration,
    /// The longest wait before a new start.
    pub child_longest_wait: Duration,
    /// What an agent and its runner have to react to a stop.
    pub stop_wait: Duration,
    /// What a turn has to finish at an incompatible upgrade.
    pub upgrade_turn_wait: Duration,
    pub allow_prompts_off_on_host: bool,
    /// What a close does with the files that version control ignores.
    ignored: IgnoredRule,
    /// The model that makes titles, as the program names it; empty: no title is made.
    pub title_model: String,
    /// Today's data directory, where the home layer of the library is; empty: `~/.ctxloom`.
    pub library_dir: String,
    file: PathBuf,
    set: Vec<&'static str>,
}

impl Settings {
    fn defaults(file: PathBuf) -> Self {
        Self {
            ask_wait: Duration::from_secs(5 * 60),
            child_give_up_after: Duration::from_secs(24 * 3600),
            child_longest_wait: Duration::from_secs(5 * 60),
            stop_wait: Duration::from_secs(10),
            upgrade_turn_wait: Duration::from_secs(10 * 60),
            allow_prompts_off_on_host: false,
            ignored: IgnoredRule::default(),
            title_model: "haiku".to_owned(),
            library_dir: String::new(),
            file,
            set: Vec::new(),
        }
    }

    /// What a close does with the files that version control ignores.
    pub fn ignored_rule(&self) -> IgnoredRule {
        self.ignored.clone()
    }

    /// Each setting with its value and where it comes from: the five times in the order of their names, the two of what a close does
    /// with ignored files, then the flag.
    pub fn listing(&self) -> Vec<Setting> {
        let from = |name: &str| self.set.contains(&name).then(|| self.file.clone());
        let time = |name: &'static str, value: Duration| Setting {
            name: name.to_owned(),
            value: SettingValue::Time(value),
            file: from(name),
        };
        vec![
            time(ASK_WAIT, self.ask_wait),
            time(GIVE_UP_AFTER, self.child_give_up_after),
            time(LONGEST_WAIT, self.child_longest_wait),
            time(STOP_WAIT, self.stop_wait),
            time(TURN_WAIT, self.upgrade_turn_wait),
            Setting {
                name: BUILD_FOLDERS.to_owned(),
                value: SettingValue::List(self.ignored.build_folders.clone()),
                file: from(BUILD_FOLDERS),
            },
            Setting {
                name: IGNORED_SIZE.to_owned(),
                value: SettingValue::Bytes(self.ignored.max_bytes),
                file: from(IGNORED_SIZE),
            },
            Setting {
                name: ALLOW_PROMPTS_OFF_ON_HOST.to_owned(),
                value: SettingValue::Flag(self.allow_prompts_off_on_host),
                file: from(ALLOW_PROMPTS_OFF_ON_HOST),
            },
            Setting {
                name: LIBRARY_DIR.to_owned(),
                value: SettingValue::Text(self.library_dir.clone()),
                file: from(LIBRARY_DIR),
            },
            Setting {
                name: TITLE_MODEL.to_owned(),
                value: SettingValue::Text(self.title_model.clone()),
                file: from(TITLE_MODEL),
            },
        ]
    }
}

/// A list of folder names: strings that name one folder each, so none is empty or holds a slash.
fn folder_names(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|v| {
            v.as_str()
                .filter(|n| !n.is_empty() && !n.contains('/'))
                .map(str::to_owned)
        })
        .collect()
}

/// The settings of `data`'s `config.json`; a home without the file has ctxloom's own choices.
pub fn read_settings(fs: &dyn Fs, data: &Path) -> Result<Settings, ConfigError> {
    let path = data.join("config.json");
    let file = path.display().to_string();
    let mut settings = Settings::defaults(path.clone());
    let text = match fs.read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(settings),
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
    let mut known: Vec<&'static str> = TIMES.to_vec();
    known.extend([
        BUILD_FOLDERS,
        IGNORED_SIZE,
        ALLOW_PROMPTS_OFF_ON_HOST,
        TITLE_MODEL,
        LIBRARY_DIR,
    ]);
    for (key, value) in &object {
        let Some(name) = known.iter().copied().find(|k| k == key) else {
            return Err(ConfigError::BadKey {
                file,
                key: key.clone(),
                allowed: known.join(", "),
            });
        };
        let bad = |allowed: &str| ConfigError::BadValue {
            file: file.clone(),
            key: key.clone(),
            allowed: allowed.into(),
        };
        if name == BUILD_FOLDERS {
            settings.ignored.build_folders = folder_names(value).ok_or_else(|| {
                bad("a list of folder names, none with a slash, such as [\"target\"]")
            })?;
        } else if name == IGNORED_SIZE {
            settings.ignored.max_bytes = value
                .as_u64()
                .ok_or_else(|| bad("a size in bytes, a whole number such as 1048576"))?;
        } else if name == TITLE_MODEL {
            settings.title_model = value
                .as_str()
                .ok_or_else(|| ConfigError::BadValue {
                    file: file.clone(),
                    key: key.clone(),
                    allowed: "a model's name, or \"\" for none".into(),
                })?
                .trim()
                .to_owned();
        } else if name == LIBRARY_DIR {
            let text = value.as_str().map(str::trim).filter(|t| {
                t.is_empty() || (std::path::Path::new(t).is_absolute() && !t.contains('\0'))
            });
            settings.library_dir = text
                .ok_or_else(|| bad("an absolute path, or \"\" for ~/.ctxloom"))?
                .to_owned();
        } else if name == ALLOW_PROMPTS_OFF_ON_HOST {
            settings.allow_prompts_off_on_host =
                value.as_bool().ok_or_else(|| ConfigError::BadValue {
                    file: file.clone(),
                    key: key.clone(),
                    allowed: "true, false".into(),
                })?;
        } else {
            let time = value
                .as_str()
                .and_then(|t| duration_text::parse(t).ok())
                .ok_or_else(|| ConfigError::BadValue {
                    file: file.clone(),
                    key: key.clone(),
                    allowed: "a time such as 10s, 5m, 1h 30m or 24h".into(),
                })?;
            match name {
                ASK_WAIT => settings.ask_wait = time,
                GIVE_UP_AFTER => settings.child_give_up_after = time,
                LONGEST_WAIT => settings.child_longest_wait = time,
                STOP_WAIT => settings.stop_wait = time,
                _ => settings.upgrade_turn_wait = time,
            }
        }
        settings.set.push(name);
    }
    Ok(settings)
}
