//! The run's enqueue. It mints no credential: the runner's and the model's
//! tokens went with the separation model (slice 2: one principal, the
//! user), and the hook bearer's with the per-run listener (slice 4 U7, owner
//! ruling s4-Q3: a hook delivers to the user's daemon with the user
//! bearer).

use std::sync::Arc;

use angzarr_embedded::markup::TypedRefusal;
use angzarr_embedded::v1::{event_page, CommandBook, Cover, Uuid};
use angzarr_embedded::{CommandBookExt, Failure, Payload as _, Rejected};
use run_ports::Edge;

use runs::RunRejection;

use crate::error::AppError;

#[derive(Clone, Debug, PartialEq)]
pub struct EnqueueRequest {
    /// The session's stable id, as UUID text.
    pub session: String,
    pub incarnation: u32,
    pub mode: runs::RunMode,
    /// What the run's pre-launch checks are judged on (rulings 73e, 73f).
    pub evidence: Evidence,
    /// What the run is given (step 9: the grant record, journaled): its MCP
    /// servers by name and its permissions document; none, no record.
    pub grant: Option<runs::Grant>,
    /// What the plan decided, recorded on the event: the launcher acts on
    /// it. None for a run whose launcher is handed its inputs another way.
    pub spec: Option<runs::LaunchSpec>,
    /// The session's owner, as its fold holds it (none for a top-level
    /// session), and the session's own name: evidence the run's turn-end
    /// events carry, so the policy that tells the owner reads no session.
    pub owner: Option<runs::Requester>,
    pub harp: String,
    /// What the enqueuing station evidences of the run's footprint: its own
    /// tree, its checkout, its project and a distill's target. The daemon
    /// resolves it into the footprint it stamps (the user's narrowing read
    /// from its own store), and keeps no footprint a caller put in `grant`.
    pub footprint: Box<crate::FootprintEvidence>,
    /// The incarnation the session has open, as its caller's fold of the
    /// session holds it: the run aggregate refuses an enqueue for another
    /// (the one-open-run rule). None: not stated.
    pub open_incarnation: Option<u32>,
    /// Where the run is (ruling D-locations-session): its project directory and
    /// outputs folder, journaled on the run's enqueue; none where the
    /// enqueuer's files do not say.
    pub location: Option<runs::RunLocation>,
}

/// The evidence of a run's pre-launch checks, as the run application asked its
/// ports: the run's aggregate judges it in `EnqueueRun`'s decide (owner
/// rulings 73e, 73f). Names and yes-or-no only, never a credential's value;
/// the run's event journals none of it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Evidence {
    /// Whether the plan gave a prompt that is not blank.
    pub prompt_given: bool,
    /// The engine the run is on.
    pub engine: String,
    /// Every engine this build drives.
    pub drivable_engines: Vec<String>,
    /// A child's credential; none for a session, and for an engine that
    /// cannot be driven (ruling 73d).
    pub credential: Option<CredentialEvidence>,
    /// How many fatal startup findings the plan refused the run for (ruling
    /// 73h: a count; the findings themselves stay the library's).
    pub fatal_findings: u32,
    /// The findings themselves, for a launch with nobody to say them (a
    /// child's: owner ruling 2026-11-21); empty where the library says them.
    pub fatal: Vec<runs::LaunchFinding>,
    /// The project-only settings this launch reads that its project's own
    /// config says and the user has not trusted (step 8 U2, ruling 142):
    /// their dotted paths. Empty when the project is trusted.
    pub untrusted_settings: Vec<String>,
}

/// What a child's run authenticates with (ruling 53).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CredentialEvidence {
    /// The engine's source names a credentials file and no variable.
    pub file_only: bool,
    /// The variables the engine's built-in source accepts.
    pub builtin_variables: Vec<String>,
    /// The variables the child would be given a credential by.
    pub accepted_variables: Vec<String>,
    /// Whether one of them is set, and not empty.
    pub accepted_set: bool,
}

impl Evidence {
    /// Evidence that passes every check: a prompt, on `engine`, which is
    /// driven, with nothing to authenticate.
    pub fn passing(engine: &str) -> Evidence {
        Evidence {
            prompt_given: true,
            engine: engine.to_string(),
            drivable_engines: vec![engine.to_string()],
            credential: None,
            fatal_findings: 0,
            fatal: Vec::new(),
            untrusted_settings: Vec::new(),
        }
    }
}

/// Why an enqueue did not happen: the run refused it (its own rejection,
/// whole, so an aggregate keeps its refusals), or the kernel failed.
#[derive(Clone, Debug, PartialEq)]
pub enum EnqueueError {
    Refused(RunRejection),
    Failed(AppError),
}

/// What the enqueue gives back: the run's root.
#[derive(Debug)]
pub struct Enqueued {
    pub run: Uuid,
}

pub struct Enqueuer<E: Edge> {
    edge: Arc<E>,
}

impl<E: Edge> Enqueuer<E> {
    pub fn new(edge: Arc<E>) -> Enqueuer<E> {
        Enqueuer { edge }
    }

    pub async fn enqueue(&self, request: EnqueueRequest) -> Result<Enqueued, EnqueueError> {
        let run = runs::run_root(&request.session, request.incarnation);
        let cover = Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(run.clone()),
            edition: None,
        };
        // The footprint is the daemon's to stamp: the evidence resolved, the
        // user's narrowing read from its own store, whatever a caller put in
        // its own grant. Boxed: the enqueue sits under callers whose futures
        // are nested deep.
        let disabled = Box::pin(self.disabled_home_writes()).await;
        let mut evidence = *request.footprint;
        // A distill run's one target is the evidence its own purpose
        // records on the run.
        if evidence.distill.is_none() {
            evidence.distill = request
                .spec
                .as_ref()
                .and_then(|spec| spec.distill.as_ref())
                .map(|purpose| crate::DistillTarget {
                    tree: purpose.tree.clone(),
                    path: purpose.path.clone(),
                    base_oid: purpose.base_oid.clone(),
                });
        }
        let grant = runs::Grant {
            footprint: Some(crate::footprint_for(&evidence, &disabled)),
            ..request.grant.unwrap_or_default()
        };
        let enqueue = runs::EnqueueRun {
            // An interactive run is the human's own TUI: its turns are
            // observed, and its client is fed what the run owes it.
            face: (request.mode == runs::RunMode::Interactive).then_some(runs::Face::Terminal),
            session: request.session,
            incarnation: request.incarnation,
            mode: request.mode,
            prompt_given: request.evidence.prompt_given,
            engine: request.evidence.engine,
            drivable_engines: request.evidence.drivable_engines,
            credential: credential(request.evidence.credential.unwrap_or_default()),
            fatal_findings: request.evidence.fatal_findings,
            fatal: request
                .evidence
                .fatal
                .into_iter()
                .map(
                    |runs::LaunchFinding {
                         text,
                         remedy,
                         finding,
                     }| runs::FatalFinding {
                        text,
                        remedy,
                        finding,
                    },
                )
                .collect(),
            untrusted_settings: request.evidence.untrusted_settings,
            grant: Some(grant),
            spec: request.spec,
            // Evidence no caller gathers yet: empty is "not stated".
            session_runtime: String::new(),
            owner: request.owner,
            harp: request.harp,
            open_incarnation: request.open_incarnation,
            location: request.location,
        };
        let book = CommandBook::command_of(cover, &runs::RunCommand::from(enqueue));
        // Boxed: this future is held by value in every caller up the daemon's
        // call chain, and the kernel's is a large one.
        Box::pin(self.edge.handle(book)).await.map_err(refused)?;
        Ok(Enqueued { run })
    }
}

impl<E: Edge> Enqueuer<E> {
    /// The predefined home write entries the user disabled, by name, read from
    /// the settings stream; every entry when it cannot be read, so a store that
    /// fails closes the set rather than opening it.
    async fn disabled_home_writes(&self) -> Vec<String> {
        let cover = Cover {
            domain: user_settings::SETTINGS_DOMAIN.to_string(),
            root: Some(user_settings::settings_root()),
            edition: None,
        };
        let Ok(pages) = self.edge.events(&cover, 0).await else {
            return crate::HOME_WRITE_SET
                .iter()
                .map(|entry| entry.name.to_string())
                .collect();
        };
        let mut settings = user_settings::UserSettings::default();
        for page in &pages {
            if let Some(event_page::Body::Event(any)) = &page.body {
                if let Ok(user_settings::SettingsEvent::HomeWriteNarrowed(narrowed)) =
                    user_settings::SettingsEvent::from_any(any)
                {
                    settings.narrow(&narrowed.entry, narrowed.disabled);
                }
            }
        }
        settings.home_writes_disabled.into_iter().collect()
    }
}

/// A child's credential evidence as the command carries it; a session's (none)
/// is the default, which the run judges as nothing to authenticate.
fn credential(evidence: CredentialEvidence) -> runs::CredentialEvidence {
    runs::CredentialEvidence {
        file_only: evidence.file_only,
        builtin_variables: evidence.builtin_variables,
        accepted_variables: evidence.accepted_variables,
        accepted_set: evidence.accepted_set,
    }
}

/// The run's own rejection, whole, where the kernel refused with one of the
/// runs domain's refusals; any other failure as the use case's error.
fn refused(failure: Failure<Rejected>) -> EnqueueError {
    let ours = match &failure {
        Failure::Rejected(rejected) => rejected
            .rejection::<TypedRefusal>()
            .and_then(|typed| RunRejection::try_from(typed).ok()),
        _ => None,
    };
    match ours {
        Some(rejection) => EnqueueError::Refused(rejection),
        None => EnqueueError::Failed(AppError::from_failure(failure)),
    }
}

#[cfg(test)]
#[path = "enqueue.test.rs"]
mod tests;
