//! The person's own plugins of the agent's program (AGENT-PLUGIN-001): where they are on this machine, and her settings file, read when a
//! worker is started so that a plugin she installs later is in the next worker.

use std::path::PathBuf;

use engine_claude::PersonPlugins;
use file_system::{Fs, Kind};
use process_env::EnvSnapshot;

/// Her plugins: the folder `plugins` of the program's own configuration folder (`CLAUDE_CONFIG_DIR` where she set it, else `.claude` of
/// her home), and her settings file there. None where she has no plugins folder, so a worker is not told of one that is not there.
pub(super) fn of_person(env: &EnvSnapshot, fs: &dyn Fs) -> Option<PersonPlugins> {
    let dir = match env.var("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(env.var("HOME")?).join(".claude"),
    };
    let plugins = dir.join("plugins");
    match fs.metadata(&plugins) {
        Ok(meta) if meta.kind == Kind::Dir => {}
        _ => return None,
    }
    Some(PersonPlugins {
        plugins_dir: plugins.display().to_string(),
        settings: fs.read(&dir.join("settings.json")).ok(),
    })
}

#[cfg(test)]
#[path = "plugins.test.rs"]
mod tests;
