//! The answers a method gives as one resource, and the message that carries
//! each on the wire. Every method of the service has a response message of
//! its own (buf's STANDARD lint, owner ruling 2026-12-05), and one that
//! answers a single resource holds it as its one field: the layers above the
//! wire (the daemon's use cases, the ports, the commands) speak the resource
//! itself, and the two adapters at the wire, the served service and the
//! client, convert here.

use std::fmt;

use crate::v1;

/// A response message that arrived without the message it carries: the
/// daemon's fault, never an empty answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unanswered(pub &'static str);

impl fmt::Display for Unanswered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} answered without its message", self.0)
    }
}

impl std::error::Error for Unanswered {}

/// For each row, `Wire . field => Resource`: the resource in a response
/// message, and back (absent: [`Unanswered`]).
macro_rules! carried {
    ($($wire:ident . $field:ident => $resource:ident),* $(,)?) => {
        $(
            impl From<v1::$resource> for v1::$wire {
                fn from(resource: v1::$resource) -> Self {
                    Self { $field: Some(resource) }
                }
            }

            impl TryFrom<v1::$wire> for v1::$resource {
                type Error = Unanswered;

                fn try_from(wire: v1::$wire) -> Result<Self, Unanswered> {
                    wire.$field.ok_or(Unanswered(stringify!($wire)))
                }
            }
        )*
    };
}

carried! {
    GetDaemonResponse . daemon => Daemon,
    StopDaemonResponse . daemon => Daemon,
    ResolveProjectResponse . project => Project,
    GetProjectResponse . project => Project,
    AssembleContextResponse . assembled_context => AssembledContext,
    GetSessionResponse . session => Session,
    GetTranscriptResponse . transcript => Transcript,
    WatchSessionResponse . session_signal => SessionSignal,
    WatchTopResponse . top_event => TopEvent,
    CreateHandOffResponse . hand_off => HandOff,
    CreateRunResponse . run => Run,
    GetRunResponse . run => Run,
    WatchRunResponse . run_event => RunEvent,
    CreateApprovalResponse . approval => Approval,
    GetApprovalResponse . approval => Approval,
    WaitApprovalResponse . approval => Approval,
    GetTrustResponse . trust => Trust,
    GetBundleResponse . bundle => Bundle,
    GetFragmentResponse . fragment => Fragment,
    GetPremiseIndexResponse . premise_index => PremiseIndex,
    GetCommandResponse . command => Command,
    GetSkillResponse . skill => Skill,
    GetMcpServerResponse . mcp_server => McpServer,
    GetProfileResponse . profile => Profile,
    GetAgentResponse . agent => Agent,
    GetEngineResponse . engine => Engine,
    GetLoadoutResponse . loadout => Loadout,
    GetRemoteResponse . remote => Remote,
    GetConfigResponse . config => Config,
    WatchLibraryResponse . library_change => LibraryChange,
    RedeliverContextResponse . redelivered_context => RedeliveredContext,
    DeliverHookContextResponse . hook_context => HookContext,
    AcknowledgeHookDeliveryResponse . hook_delivery_acknowledged => HookDeliveryAcknowledged,
    CheckContainerResponse . container_capability => ContainerCapability,
    BuildContainerImageResponse . image_build_event => ImageBuildEvent,
    PruneContainerImagesResponse . image_prune_event => ImagePruneEvent,
}

impl From<v1::ListSessionsResponse> for v1::SearchSessionsResponse {
    fn from(listed: v1::ListSessionsResponse) -> Self {
        Self {
            sessions: listed.sessions,
            next_page_token: listed.next_page_token,
        }
    }
}

impl From<v1::SearchSessionsResponse> for v1::ListSessionsResponse {
    fn from(found: v1::SearchSessionsResponse) -> Self {
        Self {
            sessions: found.sessions,
            next_page_token: found.next_page_token,
        }
    }
}

#[cfg(test)]
#[path = "answers.test.rs"]
mod tests;
