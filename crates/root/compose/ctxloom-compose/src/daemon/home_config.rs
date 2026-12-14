//! The home config as the daemon reads it: the one place that names how.

use std::path::Path;
use std::sync::Arc;

use file_system::Fs;

/// The home config, read afresh as a command reads the home layer (the
/// files, no project, no flags). An error is a config that does not read.
pub fn home_config(
    fs: &Arc<dyn Fs>,
    home: &Path,
) -> Result<library_application::Config, library_application::AppError> {
    let app = config_files::AppDir {
        path: config_files::home_library(home),
        source: ctxloom_ports::Source::Home,
        ignored_root: None,
    };
    let files = config_files::ConfigFilesFs::new(Arc::clone(fs), app, home);
    library_application::load_config(
        &files,
        &[],
        &client_args::Flags::default(),
        &crate::library_build::declared_engines(),
        &mut Vec::new(),
    )
}

/// The scope settings of the home at `home`: its config's words
/// (`daemon.scope`, `daemon.engine_memory_max`, `daemon.engine_swap_max`)
/// under the environment's (`CTXLOOM_DAEMON_SCOPE`, `CTXLOOM_ENGINE_MEMORY_MAX`,
/// `CTXLOOM_ENGINE_SWAP_MAX`). A config that does not read says nothing (its
/// own failure is told where the config is used); a word that is no setting
/// is answered beside the defaults it falls back to.
pub fn scope_settings(
    fs: &Arc<dyn Fs>,
    home: &Path,
    env: &process_env::EnvSnapshot,
) -> (
    scope_systemd::settings::Settings,
    Option<scope_systemd::settings::BadSetting>,
) {
    let words = home_config(fs, home)
        .map(|config| config.scope_words())
        .unwrap_or_default();
    let says = scope_systemd::settings::ConfigSays {
        scope: &words[0],
        memory_max: &words[1],
        swap_max: &words[2],
    };
    scope_systemd::settings::Settings::resolve_or_default(&says, env)
}

/// The refusal of a daemon whose home config at `home` does not read, for
/// `cause`: the failure the supervisor and `daemon serve` end with.
pub fn config_unreadable(home: &Path, cause: coded_diagnostic::Report) -> crate::LibError {
    crate::LibError::DaemonConfigUnreadable {
        path: config_files::home_library(home)
            .join(config_files::CONFIG_FILE_NAME)
            .display()
            .to_string(),
        cause,
    }
}

#[cfg(test)]
#[path = "home_config.test.rs"]
mod tests;
