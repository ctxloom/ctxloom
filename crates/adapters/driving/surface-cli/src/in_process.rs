//! The setup writes served by the use cases in this process, writing through
//! their own store: what the CLI is handed in a test (the daemon's, in
//! production).

use cli_support::{ExitClass, Failure};
use daemon_proto::v1;
use setup_application::Setup;
use surface_api::wire::{materialize_request, materialized, uninstalled, NoticeOf};

/// The setup writes served by the use cases in this process, writing
/// through their own store: what the CLI is handed in a test.
pub struct InProcess<'a> {
    pub setup: &'a Setup,
    pub notice_of: NoticeOf<'a>,
}

impl super::Foreign for InProcess<'_> {
    fn materialize(
        &self,
        request: v1::MaterializeRequest,
    ) -> Result<v1::MaterializeResponse, Failure> {
        let flags = client_args::Flags::default();
        let done =
            materialize_request(&request, &flags).and_then(|asked| self.setup.materialize(&asked));
        // A use case's error is the call's, of its own class.
        done.map(|done| materialized(&done.value, self.notice_of))
            .map_err(|error| {
                let exit = error.exit();
                Failure::new(error, exit)
            })
    }

    fn uninstall(
        &self,
        _: v1::UninstallManageRequest,
    ) -> Result<v1::UninstallManageResponse, Failure> {
        match self.setup.uninstall() {
            Ok(report) => Ok(uninstalled(&report)),
            Err(error) => {
                let exit = error.exit();
                Err(Failure::new(error, exit))
            }
        }
    }

    fn update_config(
        &self,
        request: v1::UpdateConfigRequest,
    ) -> Result<v1::UpdateConfigResponse, Failure> {
        // The only key a command here writes is the HUD statusline's.
        let enabled = request.value == "ctxloom";
        self.setup
            .set_statusline(enabled, &client_args::Flags::default())
            .map(|done| v1::UpdateConfigResponse {
                applied: Some(true),
                notices: done
                    .notices
                    .iter()
                    .map(|notice| library_api::reads::notice_of(notice))
                    .collect(),
                ..v1::UpdateConfigResponse::default()
            })
            .map_err(|error| {
                let exit = error.exit();
                Failure::new(error, exit)
            })
    }
}
