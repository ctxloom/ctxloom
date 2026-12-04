//! The agent a function of ctxloom's own runs: the one the project's config
//! names for it under `infrastructure`, found by that key and never by an
//! agent's name. A function the config names no agent for is OFF, and that is
//! said (a typed refusal), never skipped.

use client_args::Flags;
use daemon_application::HostRequest;
use daemon_proto::v1;
use library_application::{AgentRow, Function};
use run_ports::Edge;

use crate::server::Api;
use daemon_api_contract::{ApiError, ApiRefusal};

impl<E: Edge + 'static> Api<E> {
    /// The agent `function` runs in the project at `cwd`, read in `env`:
    /// none where the config names none (the function is off). A config the
    /// library refuses (an unknown agent among them) is that refusal.
    pub(crate) fn infrastructure_agent(
        &self,
        cwd: &str,
        env: &[(String, String)],
        flags: &Flags,
        function: Function,
    ) -> Result<Option<AgentRow>, ApiError> {
        let libraries = self.libraries.as_deref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon reads no library".to_string(),
        })?;
        let mut named = None;
        libraries.read(cwd, env, &mut |library| {
            named = Some(library.infrastructure_agent(flags, function).result);
        })?;
        match named {
            Some(Ok(agent)) => Ok(agent),
            Some(Err(error)) => Err(ApiError::diagnosed(&error)),
            None => Err(ApiError::Failed {
                detail: "the library was not read".to_string(),
            }),
        }
    }

    /// `host`'s one-shot made to run the agent `function` is named for, in
    /// the environment it already carries; refused as `function` being off
    /// where the config names none.
    pub(crate) fn run_as_infrastructure(
        &self,
        host: &mut HostRequest,
        function: Function,
    ) -> Result<(), ApiError> {
        let env: Vec<(String, String)> = host
            .env
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        match self.infrastructure_agent(&host.cwd, &env, &host.flags, function)? {
            Some(agent) => {
                host.request.run.agent = agent.name;
                Ok(())
            }
            None => Err(ApiError::Refused(ApiRefusal::of(
                &v1::LibraryInfrastructureOff {
                    function: function.key().to_string(),
                },
            ))),
        }
    }
}

#[cfg(test)]
#[path = "infrastructure.test.rs"]
mod tests;
