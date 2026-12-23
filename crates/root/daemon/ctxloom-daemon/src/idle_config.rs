//! The idle periods and the give-up time of a failing child, read from the daemon's own layered configuration each
//! time the watch looks, so an edit takes effect without a restart. They are
//! the user's, so the configuration is read at the daemon's home, not at any
//! project.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use config_files::ConfigFilesFs;
use ctxloom_compose::SweepSettings;
use daemon_application::{IdleConfig, IdlePeriods, RetryConfig};
use file_system::Fs;

pub(crate) struct HomeIdleConfig {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    temp: PathBuf,
    env: Vec<(String, String)>,
}

impl HomeIdleConfig {
    pub(crate) fn new(
        fs: &Arc<dyn Fs>,
        (home, temp): (&std::path::Path, &std::path::Path),
        env: &process_env::EnvSnapshot,
    ) -> HomeIdleConfig {
        HomeIdleConfig {
            fs: Arc::clone(fs),
            home: home.to_path_buf(),
            temp: temp.to_path_buf(),
            env: env
                .vars()
                .filter_map(|(name, value)| {
                    Some((name.to_str()?.to_string(), value.to_str()?.to_string()))
                })
                .collect(),
        }
    }
}

impl HomeIdleConfig {
    /// The layered configuration at the daemon's home, read now.
    fn settings(&self) -> SweepSettings {
        let at = self.home.display().to_string();
        let wiring = super::caller_wiring(
            &self.home,
            &self.temp,
            (&at, None),
            self.env.iter().map(|(n, v)| (n.as_str(), v.as_str())),
        );
        SweepSettings::new(
            Arc::new(ConfigFilesFs::new(
                Arc::clone(&self.fs),
                wiring.locate().1,
                &self.home,
            )),
            self.env.clone(),
        )
    }
}

impl IdleConfig for HomeIdleConfig {
    fn periods(&mut self) -> Result<IdlePeriods, String> {
        self.settings().idle_periods()
    }
}

impl RetryConfig for HomeIdleConfig {
    fn give_up_after(&mut self) -> Result<Option<Duration>, String> {
        self.settings().give_up_after()
    }
}

/// Where the daemon reads the idle periods: its home's configuration.
pub(crate) fn home_periods(
    fs: &Arc<dyn Fs>,
    dirs: (&std::path::Path, &std::path::Path),
    env: &process_env::EnvSnapshot,
) -> Box<dyn IdleConfig> {
    Box::new(HomeIdleConfig::new(fs, dirs, env))
}

/// Where the daemon reads how long a failing child is retried: its home's configuration.
pub(crate) fn home_give_up(
    fs: &Arc<dyn Fs>,
    dirs: (&std::path::Path, &std::path::Path),
    env: &process_env::EnvSnapshot,
) -> Box<dyn RetryConfig> {
    Box::new(HomeIdleConfig::new(fs, dirs, env))
}
