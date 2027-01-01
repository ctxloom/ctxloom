//! `config.json`: the settings of the home. `[inferred]` shape: a flat object, each key the name `config show` gives the
//! setting (`ask.wait`), a time written as today's ctxloom writes one (`5m`, `1h 30m`, `24h`), and the flag
//! `allow_prompts_off_on_host`. A key that is not here is not set, and its value is ctxloom's own choice.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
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

/// The projects that the person trusts: a list of objects, each the path of the project's `.ctxloom` (as the system resolves it) and the
/// digest of what the person was shown when they agreed. Written by `ctxloom-next project trust` and by nothing else. `[inferred]` name.
pub const TRUST_PROJECTS: &str = "trust.projects";

/// The roles that the person lets start without a guard that their program cannot carry (a hook that can forbid something). Her own
/// file only: a project's settings never allow it. Empty: none. `[inferred]` name.
pub const GUARDS_ALLOW_LOST_FOR: &str = "guards.allow-lost-for";

/// How long a companion's program has to answer, once for each run: past it the run goes on without that companion's bundle. `[inferred]` name.
pub const COMPANIONS_WITHIN: &str = "companions.within";

/// The companions that a role is not given, by role: `{"reviewer": ["acme"]}`. Her own file only: whom a companion is for is a matter of
/// this machine, and a project's files cannot say it. By default no role leaves one out. `[inferred]` name.
pub const COMPANIONS_LEFT_OUT: &str = "companions.left-out";

/// What the person leaves out of a role, by role, as references: `{"developer": ["bin-companion-acme#fragments/tasks"]}`; a fragment
/// (`BUNDLE#fragments/NAME`) or a server (`BUNDLE#mcp/NAME`), of any bundle, a companion's too. An entry that names nothing is no error.
/// `[inferred]` name.
pub const LEAVE_OUT_BY_ROLE: &str = "leave-out.by-role";

/// The proxy that the agents in containers go through, by the name of its adapter; empty: ctxloom's own choice (smokescreen). Her own
/// file only. `[inferred]` name.
pub const CONTAINER_PROXY: &str = "container.proxy";
/// Public addresses of this machine that its network cards do not show (the router's), which the proxy refuses as it refuses the cards'.
/// `[inferred]` name.
pub const CONTAINER_OWN_PUBLIC: &str = "container.own-public-addresses";
/// What only one proxy's adapter understands, by the proxy's name: `{"smokescreen": {}}`. Today none understands anything. `[inferred]` name.
pub const CONTAINER_PROXIES: &str = "container.proxies";

/// How much memory the container of an agent may use, in bytes, swap counted in. Her own file only: a project that named it could take the
/// whole machine. Not set: half of the machine's. `[inferred]` name.
pub const CONTAINER_MEMORY: &str = "container.memory";

/// The keys of the way out and of the box, in the order that `config show` lists them.
const CONTAINER_KEYS: [&str; 4] = [
    CONTAINER_PROXY,
    CONTAINER_OWN_PUBLIC,
    CONTAINER_PROXIES,
    CONTAINER_MEMORY,
];

pub const ASK_WAIT: &str = "ask.wait";
pub const GIVE_UP_AFTER: &str = "child.give-up-after";
pub const LONGEST_WAIT: &str = "child.longest-wait";
pub const STOP_WAIT: &str = "stop.wait";
/// How long the runners of the runs that live get, after a start of the daemon, to connect before the time of a start counts. `[inferred]` name.
pub const RUNNER_CONNECT_WAIT: &str = "runner.connect-wait";

/// The keys of the five times, in the order `config show` lists them.
pub const TIMES: [&str; 5] = [
    ASK_WAIT,
    GIVE_UP_AFTER,
    LONGEST_WAIT,
    STOP_WAIT,
    RUNNER_CONNECT_WAIT,
];

/// A project that the person agreed to, and what they were shown then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedProject {
    /// The project's `.ctxloom` directory, absolute, with links resolved.
    pub path: String,
    /// The digest of what was shown (hex); a project whose digest is another now is not trusted until the next yes.
    pub digest: String,
    /// The folder of the project (from the project's own, `/`-separated) in which the person said yes, when what was shown held the files of
    /// that folder as well; empty for the project's own folder. One yes for each folder: a yes in one does not replace another's.
    pub folder: String,
}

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
    /// What the runners of the runs that live have, after a start of the daemon, to connect before the time of a start counts.
    pub runner_connect_wait: Duration,
    pub allow_prompts_off_on_host: bool,
    /// What a close does with the files that version control ignores.
    ignored: IgnoredRule,
    /// The model that makes titles, as the program names it; empty: no title is made.
    pub title_model: String,
    /// Today's data directory, where the home layer of the library is; empty: `~/.ctxloom`.
    pub library_dir: String,
    /// The projects that the person trusts.
    pub trusted: Vec<TrustedProject>,
    /// The roles that may start without a guard that their program cannot carry.
    pub allow_lost_guards_for: Vec<String>,
    /// How long a companion's program has to answer.
    pub companions_within: Duration,
    /// The proxy of the way out of an agent in a container, by the name of its adapter; empty: the default one.
    pub container_proxy: String,
    /// Public addresses of the machine that its cards do not show.
    pub container_own_public: Vec<Ipv4Addr>,
    /// What only a proxy's own adapter understands, by the proxy's name.
    pub container_proxies: BTreeMap<String, BTreeMap<String, Value>>,
    /// The memory that the person gave the container of an agent, in bytes; none: half of the machine's.
    pub container_memory: Option<u64>,
    companions_left_out: BTreeMap<String, Vec<String>>,
    leave_out: BTreeMap<String, Vec<String>>,
    file: PathBuf,
    set: Vec<&'static str>,
}

impl Settings {
    /// The time that the setting `name` (one of [`TIMES`]) is set to.
    fn set_time(&mut self, name: &str, time: Duration) {
        match name {
            ASK_WAIT => self.ask_wait = time,
            GIVE_UP_AFTER => self.child_give_up_after = time,
            LONGEST_WAIT => self.child_longest_wait = time,
            STOP_WAIT => self.stop_wait = time,
            _ => self.runner_connect_wait = time,
        }
    }

    fn defaults(file: PathBuf) -> Self {
        Self {
            ask_wait: Duration::from_secs(5 * 60),
            child_give_up_after: Duration::from_secs(24 * 3600),
            child_longest_wait: Duration::from_secs(5 * 60),
            stop_wait: Duration::from_secs(10),
            runner_connect_wait: Duration::from_secs(30),
            allow_prompts_off_on_host: false,
            ignored: IgnoredRule::default(),
            title_model: "haiku".to_owned(),
            library_dir: String::new(),
            trusted: Vec::new(),
            allow_lost_guards_for: Vec::new(),
            companions_within: Duration::from_secs(3),
            container_proxy: String::new(),
            container_own_public: Vec::new(),
            container_proxies: BTreeMap::new(),
            container_memory: None,
            companions_left_out: BTreeMap::new(),
            leave_out: BTreeMap::new(),
            file,
            set: Vec::new(),
        }
    }

    /// The companions that the person's own settings do not give to `role`, by the name they are registered under.
    pub fn companions_left_out_for(&self, role: &str) -> &[String] {
        self.companions_left_out
            .get(role)
            .map_or(&[], Vec::as_slice)
    }

    /// What the person's own settings leave out of `role`: references of fragments and servers.
    pub fn leave_out_for(&self, role: &str) -> &[String] {
        self.leave_out.get(role).map_or(&[], Vec::as_slice)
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
        let list = |name: &'static str, items: Vec<String>| Setting {
            name: name.to_owned(),
            value: SettingValue::List(items),
            file: from(name),
        };
        let trusted = self.trusted.iter().map(|t| t.path.clone()).collect();
        vec![
            time(ASK_WAIT, self.ask_wait),
            time(GIVE_UP_AFTER, self.child_give_up_after),
            time(LONGEST_WAIT, self.child_longest_wait),
            time(STOP_WAIT, self.stop_wait),
            time(RUNNER_CONNECT_WAIT, self.runner_connect_wait),
            list(BUILD_FOLDERS, self.ignored.build_folders.clone()),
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
            list(TRUST_PROJECTS, trusted),
            Setting {
                name: LIBRARY_DIR.to_owned(),
                value: SettingValue::Text(self.library_dir.clone()),
                file: from(LIBRARY_DIR),
            },
            list(GUARDS_ALLOW_LOST_FOR, self.allow_lost_guards_for.clone()),
            time(COMPANIONS_WITHIN, self.companions_within),
            list(COMPANIONS_LEFT_OUT, by_role(&self.companions_left_out)),
            list(LEAVE_OUT_BY_ROLE, by_role(&self.leave_out)),
            Setting {
                name: CONTAINER_PROXY.to_owned(),
                value: SettingValue::Text(self.container_proxy.clone()),
                file: from(CONTAINER_PROXY),
            },
            list(
                CONTAINER_OWN_PUBLIC,
                self.container_own_public
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            ),
            list(
                CONTAINER_PROXIES,
                self.container_proxies
                    .iter()
                    .map(|(proxy, own)| {
                        format!(
                            "{proxy}: {}",
                            Value::Object(own.clone().into_iter().collect())
                        )
                    })
                    .collect(),
            ),
            Setting {
                name: CONTAINER_MEMORY.to_owned(),
                value: SettingValue::Bytes(self.container_memory.unwrap_or(0)),
                file: from(CONTAINER_MEMORY),
            },
            Setting {
                name: TITLE_MODEL.to_owned(),
                value: SettingValue::Text(self.title_model.clone()),
                file: from(TITLE_MODEL),
            },
        ]
    }
}

/// A table by role as the lines `config show` lists: `role: a, b`.
fn by_role(table: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    table
        .iter()
        .map(|(role, items)| format!("{role}: {}", items.join(", ")))
        .collect()
}

/// An object whose keys are role names and whose values are lists of strings that `accept` takes.
fn per_role(value: &Value, accept: impl Fn(&str) -> bool) -> Option<BTreeMap<String, Vec<String>>> {
    value
        .as_object()?
        .iter()
        .map(|(role, items)| {
            if role.is_empty() || role.contains('/') {
                return None;
            }
            let items = items
                .as_array()?
                .iter()
                .map(|item| item.as_str().filter(|s| accept(s)).map(str::to_owned))
                .collect::<Option<Vec<String>>>()?;
            Some((role.clone(), items))
        })
        .collect()
}

/// Whether `text` is a plain companion name: one name, nothing of a path.
fn companion_name(text: &str) -> bool {
    !text.is_empty() && !text.contains(['/', '\\', '#', ' ']) && !text.starts_with('.')
}

/// Whether `text` names a fragment or a server of a bundle: `BUNDLE#fragments/NAME` or `BUNDLE#mcp/NAME`.
fn item_reference(text: &str) -> bool {
    text.split_once('#').is_some_and(|(bundle, item)| {
        !bundle.is_empty()
            && ["fragments/", "mcp/"]
                .iter()
                .any(|kind| item.strip_prefix(kind).is_some_and(|n| !n.is_empty()))
    })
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
    let mut known: Vec<&'static str> = TIMES.iter().chain(&CONTAINER_KEYS).copied().collect();
    known.extend([
        BUILD_FOLDERS,
        IGNORED_SIZE,
        ALLOW_PROMPTS_OFF_ON_HOST,
        TITLE_MODEL,
        LIBRARY_DIR,
        TRUST_PROJECTS,
        GUARDS_ALLOW_LOST_FOR,
        COMPANIONS_WITHIN,
        COMPANIONS_LEFT_OUT,
        LEAVE_OUT_BY_ROLE,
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
                .ok_or_else(|| bad("a model's name, or \"\" for none"))?
                .trim()
                .to_owned();
        } else if name == TRUST_PROJECTS {
            settings.trusted = trusted_projects(value).ok_or_else(|| {
                bad("a list of {\"path\": an absolute path, \"digest\": text}, as `project trust` writes it")
            })?;
        } else if let Some(taken) = companion_setting(&mut settings, name, value)
            .or_else(|| container_setting(&mut settings, name, value))
        {
            taken.map_err(bad)?;
        } else if name == GUARDS_ALLOW_LOST_FOR {
            settings.allow_lost_guards_for = folder_names(value)
                .ok_or_else(|| bad("a list of role names, such as [\"developer\"]"))?;
        } else if name == LIBRARY_DIR {
            settings.library_dir = library_dir(value)
                .ok_or_else(|| bad("an absolute path, or \"\" for ~/.ctxloom"))?;
        } else if name == ALLOW_PROMPTS_OFF_ON_HOST {
            settings.allow_prompts_off_on_host =
                value.as_bool().ok_or_else(|| bad("true, false"))?;
        } else {
            let time = value
                .as_str()
                .and_then(|t| duration_text::parse(t).ok())
                .ok_or_else(|| ConfigError::BadValue {
                    file: file.clone(),
                    key: key.clone(),
                    allowed: "a time such as 10s, 5m, 1h 30m or 24h".into(),
                })?;
            settings.set_time(name, time);
        }
        settings.set.push(name);
    }
    Ok(settings)
}

/// The settings of companions and of what the person leaves out of a role: `None` for a setting that is another's; else whether `value` is
/// one that it may be, and if not what it may be.
fn container_setting(
    settings: &mut Settings,
    name: &str,
    value: &Value,
) -> Option<Result<(), &'static str>> {
    Some(match name {
        CONTAINER_PROXY => match value.as_str() {
            Some(proxy) => {
                settings.container_proxy = proxy.trim().to_owned();
                Ok(())
            }
            None => Err(
                "the name of a proxy, such as \"smokescreen\", or \"\" for ctxloom's own choice",
            ),
        },
        CONTAINER_OWN_PUBLIC => {
            let addresses: Option<Vec<Ipv4Addr>> = value.as_array().and_then(|list| {
                list.iter()
                    .map(|a| a.as_str().and_then(|a| a.trim().parse().ok()))
                    .collect()
            });
            match addresses {
                Some(addresses) => {
                    settings.container_own_public = addresses;
                    Ok(())
                }
                None => Err("a list of IPv4 addresses, such as [\"203.0.113.9\"]"),
            }
        }
        CONTAINER_MEMORY => match value.as_u64().filter(|bytes| *bytes > 0) {
            Some(bytes) => {
                settings.container_memory = Some(bytes);
                Ok(())
            }
            None => Err("a size in bytes, a whole number above 0, such as 6442450944"),
        },
        CONTAINER_PROXIES => {
            let proxies: Option<BTreeMap<String, BTreeMap<String, Value>>> =
                value.as_object().and_then(|object| {
                    object
                        .iter()
                        .map(|(proxy, own)| {
                            own.as_object().map(|own| {
                                (
                                    proxy.clone(),
                                    own.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                                )
                            })
                        })
                        .collect()
                });
            match proxies {
                Some(proxies) => {
                    settings.container_proxies = proxies;
                    Ok(())
                }
                None => Err("an object of proxy names, each with an object of its own entries, such as {\"smokescreen\": {}}"),
            }
        }
        _ => return None,
    })
}

fn companion_setting(
    settings: &mut Settings,
    name: &str,
    value: &Value,
) -> Option<Result<(), &'static str>> {
    Some(match name {
        COMPANIONS_WITHIN => {
            match value
                .as_str()
                .and_then(|t| duration_text::parse(t).ok())
                .filter(|t| !t.is_zero())
            {
                Some(within) => {
                    settings.companions_within = within;
                    Ok(())
                }
                None => Err("a time such as 3s or 500ms, not zero"),
            }
        }
        COMPANIONS_LEFT_OUT => match per_role(value, companion_name) {
            Some(table) => {
                settings.companions_left_out = table;
                Ok(())
            }
            None => Err(
                "an object of role names, each with a list of companion names, such as {\"reviewer\": [\"acme\"]}",
            ),
        },
        LEAVE_OUT_BY_ROLE => match per_role(value, item_reference) {
            Some(table) => {
                settings.leave_out = table;
                Ok(())
            }
            None => Err(
                "an object of role names, each with a list of BUNDLE#fragments/NAME or BUNDLE#mcp/NAME",
            ),
        },
        _ => return None,
    })
}

/// The list of trusted projects: each an object with exactly a path (absolute) and a digest (not empty).
fn trusted_projects(value: &Value) -> Option<Vec<TrustedProject>> {
    value
        .as_array()?
        .iter()
        .map(|entry| {
            let object = entry.as_object()?;
            let folder = match object.get("folder") {
                Some(folder) => folder.as_str()?,
                None => "",
            };
            if object.len() != 2 + usize::from(object.contains_key("folder")) {
                return None;
            }
            let path = object.get("path")?.as_str()?;
            let digest = object.get("digest")?.as_str()?;
            (Path::new(path).is_absolute() && !digest.is_empty()).then(|| TrustedProject {
                path: path.to_owned(),
                digest: digest.to_owned(),
                folder: folder.to_owned(),
            })
        })
        .collect()
}

/// Keeps the person's yes: the project at `path` is trusted as it was shown, by `digest`. The other keys of `config.json` stay, an
/// entry of the same path is replaced, and a file that cannot be read as settings is left as it is and named.
pub fn trust_project(
    fs: &dyn Fs,
    data: &Path,
    path: &str,
    digest: &str,
) -> Result<(), ConfigError> {
    trust_project_in(fs, data, path, "", digest)
}

/// As [`trust_project`], for the yes that was said in `folder` of the project (empty: the project's own), where what was shown held that
/// folder's files too. An entry of the same path and folder is replaced; those of other folders stay.
pub fn trust_project_in(
    fs: &dyn Fs,
    data: &Path,
    path: &str,
    folder: &str,
    digest: &str,
) -> Result<(), ConfigError> {
    trust_project_waiting(fs, data, path, folder, digest, file_lock::LOCK_WAIT)
}

/// As [`trust_project_in`], waiting for the lock on the home at most `wait`. The file is read, changed and written inside the lock, so
/// that two commands at the same moment lose no yes, and what her editor saved while this one waited is read again and stays; the write
/// is the whole file or nothing.
pub fn trust_project_waiting(
    fs: &dyn Fs,
    data: &Path,
    path: &str,
    folder: &str,
    digest: &str,
    wait: Duration,
) -> Result<(), ConfigError> {
    let _locked = file_lock::lock_within(fs, &data.join("config.lock"), wait).map_err(|e| {
        ConfigError::Unwritable {
            file: data.join("config.json").display().to_string(),
            ext_err_txt: e.to_string(),
        }
    })?;
    // The file as it is must be one that this program reads: nothing is written over what it would refuse.
    read_settings(fs, data)?;
    let file = data.join("config.json");
    let shown = file.display().to_string();
    let mut object = match fs.read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(object)) => object,
            _ => {
                return Err(ConfigError::NotJson {
                    file: shown,
                    ext_err_txt: "it holds no object".into(),
                })
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(e) => {
            return Err(ConfigError::Unreadable {
                file: shown,
                ext_err_txt: e.to_string(),
            })
        }
    };
    let entry = match folder.is_empty() {
        true => serde_json::json!({"path": path, "digest": digest}),
        false => serde_json::json!({"path": path, "digest": digest, "folder": folder}),
    };
    let list = object
        .entry(TRUST_PROJECTS)
        .or_insert_with(|| Value::Array(Vec::new()));
    let Value::Array(list) = list else {
        unreachable!("read_settings accepted the file, so the key holds a list");
    };
    list.retain(|e| {
        e.get("path").and_then(Value::as_str) != Some(path)
            || e.get("folder").and_then(Value::as_str).unwrap_or("") != folder
    });
    list.push(entry);
    list.sort_by_key(|e| {
        (
            e.get("path").and_then(Value::as_str).map(str::to_owned),
            e.get("folder").and_then(Value::as_str).map(str::to_owned),
        )
    });
    let mut text = serde_json::to_string_pretty(&Value::Object(object)).map_err(|e| {
        ConfigError::Unwritable {
            file: shown.clone(),
            ext_err_txt: e.to_string(),
        }
    })?;
    text.push('\n');
    let unwritable = |e: std::io::Error| ConfigError::Unwritable {
        file: shown.clone(),
        ext_err_txt: e.to_string(),
    };
    fs.create_dir_all(data, os::Mode::DIR).map_err(unwritable)?;
    fs.write_atomic(
        &file,
        text.as_bytes(),
        file_system::Perms::KeepOr(os::Mode::FILE),
    )
    .map_err(unwritable)
}

/// The setting `library.dir`: an absolute path, or empty for the default.
fn library_dir(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (text.is_empty() || (Path::new(text).is_absolute() && !text.contains('\0')))
        .then(|| text.to_owned())
}
