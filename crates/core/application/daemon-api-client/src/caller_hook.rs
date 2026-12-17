//! A session's call for what its hooks carry: its own `DeliverHookContext`,
//! the one call a hook makes (the context a hook carries is recorded by the
//! daemon's own call).

use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;
use sessions::SessionName;

use crate::caller::{on_daemon, Caller};
use crate::client::CallError;
use daemon_api_contract::{ApiRejection, Rejection};

impl<D: Daemons> Caller<D> {
    /// This caller's own session; the user has none.
    fn own(&self) -> Result<&SessionName, CallError> {
        self.session().ok_or_else(|| {
            CallError::Refused(Rejection::Api(ApiRejection::NameInvalid {
                name: String::new(),
                reason: "no session".to_string(),
            }))
        })
    }

    /// `DeliverHookContext` of this caller's own session (10c, the lean
    /// hook RPC): all its hook `carried_by` carries, in ONE call: the outbox
    /// line a prompt's hook (`prompt`) says, then what it is owed, within
    /// `budget` characters (0: the whole), at `cwd`. A hook carries no
    /// message.
    pub async fn hook_context(
        &self,
        carried_by: &str,
        prompt: bool,
        budget: usize,
        cwd: &str,
    ) -> Result<v1::HookContext, CallError> {
        let request = v1::DeliverHookContextRequest {
            name: self.own()?.to_string(),
            carried_by: carried_by.to_string(),
            prompt,
            budget: u32::try_from(budget).unwrap_or(u32::MAX),
            caller: Some(v1::Caller {
                cwd: cwd.to_string(),
                ..self.context().clone()
            }),
        };
        on_daemon!(self, |api| api.deliver_hook_context(request.clone()).await)
    }
}
