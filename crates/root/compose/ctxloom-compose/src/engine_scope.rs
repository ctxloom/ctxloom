//! An engine's launcher placed in a memory-capped scope of its own, as the
//! settings say (`daemon.engine_memory_max` and `daemon.engine_swap_max` of
//! the home config, the `CTXLOOM_ENGINE_*` variables over them): the one place
//! the launchers and the daemon's engines get it. scope-systemd knows
//! how; a launcher is only told where to ask.

use std::sync::Arc;

use file_system::Fs;
use host_launcher::HostLauncher;
use process_env::EnvSnapshot;
use scope_systemd::scope::{said, EngineScope, Say};
use scope_systemd::settings::{BadSetting, Settings};

/// `launcher`, placing each command in a capped scope when `settings` ask
/// for one: the cap is off with `none`, and where no systemd user manager
/// answers `say` is told why, once, and commands run as they are.
fn placed(
    launcher: HostLauncher,
    (fs, env): (Arc<dyn Fs>, &EnvSnapshot),
    (settings, bad): (Settings, Option<BadSetting>),
    say: Say,
) -> HostLauncher {
    if let Some(bad) = &bad {
        say(&said(bad));
    }
    match EngineScope::new((fs, env), &settings, say) {
        Some(scope) => launcher.placed(scope.placer()),
        None => launcher,
    }
}

/// `launcher` placed as the home config and the environment say: for a
/// command run in the foreground (a one-shot, the terminal), which says its
/// notices on its stderr.
pub(crate) fn placed_by_home(launcher: HostLauncher, wiring: &crate::Wiring) -> HostLauncher {
    placed(
        launcher,
        (wiring.fs(), wiring.env()),
        crate::daemon::scope_settings(&wiring.fs(), wiring.home(), wiring.env()),
        scope_systemd::scope::on_stderr(),
    )
}

/// `launcher` placed as the environment alone says: for the daemon and its
/// runners, which are told the settings in their environment when the daemon
/// is started.
pub fn placed_by_env(
    launcher: HostLauncher,
    (fs, env): (Arc<dyn Fs>, &EnvSnapshot),
    say: Say,
) -> HostLauncher {
    let settings = Settings::resolve_or_default(&Default::default(), env);
    placed(launcher, (fs, env), settings, say)
}
