//! Other tools' files, planned in the daemon where the caller stands
//! (step 10c U10): the setup use cases over a RECORDING surface store, so a
//! use case runs whole and writes nothing; what it would have left is the
//! daemon's sequence to write. Its answer is said as the API's message.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use daemon_api::{ApiError, ForeignAnswer, ForeignAsk, ForeignPlanned, ForeignPut};
use daemon_proto::v1;
use surface_api::wire;
use surface_files::SurfaceFiles;

/// The setup use cases' foreign writers, each run as a process at the
/// caller's directory in the caller's environment would run it, with
/// ctxloom's `home`.
pub(crate) struct ForeignWriters {
    pub(crate) home: PathBuf,
    pub(crate) temp: PathBuf,
}

/// `cause` said as the API says a notice.
pub(crate) fn notice_of(cause: &dyn coded_diagnostic::Diagnostic) -> v1::Notice {
    v1::Notice {
        code: cause.code().to_string(),
        args: run_application::client::flat_args(cause),
        text: cause.to_string(),
    }
}

/// What a recording surface store recorded, as the daemon writes it.
pub(crate) fn puts_of(store: &SurfaceFiles) -> Vec<ForeignPut> {
    store
        .take_recorded()
        .into_iter()
        .map(|recorded| ForeignPut {
            path: recorded.path,
            bytes: recorded.bytes,
            executable: recorded.executable,
            keep: recorded.keep,
        })
        .collect()
}

impl daemon_api::ForeignPlans for ForeignWriters {
    fn plan(
        &self,
        dir: &str,
        env: &[(String, String)],
        flags: &library_application::Flags,
        ask: ForeignAsk<'_>,
    ) -> Result<ForeignPlanned, ApiError> {
        let at = if dir.is_empty() {
            self.home.display().to_string()
        } else {
            dir.to_string()
        };
        let pairs = env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()));
        let wiring = super::caller_wiring(&self.home, &self.temp, (&at, None), pairs);
        let failed = |e: &dyn coded_diagnostic::Diagnostic| ApiError::diagnosed(e);
        let deps = Rc::new(ctxloom_compose::compose::build_deps(&wiring).map_err(|e| failed(&e))?);
        let store = Arc::new(SurfaceFiles::recording(
            wiring.fs(),
            wiring.home().join("records"),
        ));
        let setup = ctxloom_compose::compose::build_setup_over(&wiring, deps, Arc::clone(&store))
            .map_err(|e| failed(&e))?;
        let refused = |error: setup_application::SetupError| {
            use cli_support::ExitClass;
            let exit = error.exit();
            daemon_api::setup_error(&error, exit)
        };
        let answer = match ask {
            ForeignAsk::Materialize(asked) => {
                let done = wire::materialize_request(asked, flags)
                    .and_then(|request| setup.materialize(&request))
                    .map_err(refused)?;
                ForeignAnswer::Materialized(v1::MaterializeResponse {
                    notices: done
                        .notices
                        .iter()
                        .map(run_application::client::notice_of)
                        .collect(),
                    ..wire::materialized(&done.value, &notice_of)
                })
            }
            ForeignAsk::Uninstall => {
                ForeignAnswer::Uninstalled(wire::uninstalled(&setup.uninstall().map_err(refused)?))
            }
        };
        Ok(ForeignPlanned {
            answer,
            files: puts_of(&store),
        })
    }
}

#[cfg(test)]
#[path = "foreign.test.rs"]
mod tests;
