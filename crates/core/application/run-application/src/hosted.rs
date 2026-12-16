//! What the user daemon starts a hosted child with (D18, D-N45, D-N46): the
//! child's plan (its project's dry run, as a one-shot child's run plans it)
//! read for the engine's settings, the context, the model and the effort, and
//! the evidence the child's enqueue is judged on (rulings 53, 73e, 73f), made
//! exactly as a one-shot child's: the engine and the engines driven, the plan's
//! fatal findings, the untrusted project settings it reads (step 8 U2),
//! and the child's credential by the names of the
//! variables in the environment its launcher sent (S6). Names and yes-or-no
//! only leave here: no value of the environment is in the evidence.

use std::collections::BTreeMap;
use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

use library_application::Previewed;
use run_ports::{ChildError, Credentials, Edge, EngineSettings};
use runs::RunRejection;
use runs_application::{EnqueueError, EnqueueRequest, Enqueuer, Evidence};

use crate::credential::credential_evidence;
use crate::one_shot::{settings_of, withhold_unfit};

/// How a hosted child is started, and what its enqueue is judged on.
#[derive(Clone, Debug, PartialEq)]
pub struct HostedChild {
    /// How the plan says the engine is run.
    pub settings: EngineSettings,
    /// The project's `.env` as the plan found it, for the templates of
    /// `settings.env` that read it.
    pub dotenv: run_ports::ProjectDotenv,
    /// The context the plan assembled for the child's project.
    pub context: String,
    /// The agent's model and effort; empty names none.
    pub model: String,
    pub effort: String,
    /// The agent's permissions document for the engine, JSON text as it
    /// was written (rulings 133-137); none: the engine's default document.
    pub permissions: Option<String>,
    /// What the run agent's selection carries into the launch (its
    /// commands, skills, hooks and servers), as every launch's plan does.
    pub surfaces: run_ports::LaunchSurfaces,
    pub evidence: Evidence,
    /// The servers the plan carries none of, for reading a credential the engine's auth setting
    /// governs, each with the name it reads.
    pub withheld: Vec<run_ports::Withheld>,
}

/// The hosted child on `engine` that `previewed` plans, `drivable` the
/// engines the daemon hosts, `base` the engine's own credentials and `env`
/// the environment the child's launcher sent; `port` is the engine itself, which may name servers it
/// will not carry given that environment (none: it names none). A hosted child's prompts are
/// its messages (D-N25), so none is asked of the plan.
pub fn hosted_child(
    previewed: &Previewed,
    engine: &str,
    drivable: &[String],
    base: Credentials,
    port: Option<&dyn run_ports::Engine>,
    env: &BTreeMap<String, String>,
) -> HostedChild {
    // A server that reads a credential the engine's auth setting governs is not carried, as at
    // every launch.
    let mut carried = previewed.plan.clone();
    let withheld = withhold_unfit(
        &mut carried,
        engine,
        base,
        env,
        (None, None),
        &|servers, env| port.map(|p| p.withhold(servers, env)).unwrap_or_default(),
    )
    .withheld;
    let plan = &carried;
    let settings = settings_of(plan, engine);
    let policy = settings.credentials(base);
    let evidence = Evidence {
        prompt_given: true,
        engine: engine.to_string(),
        drivable_engines: drivable.to_vec(),
        credential: Some(credential_evidence(
            engine,
            &settings.auth,
            &base,
            &policy,
            env,
        )),
        fatal_findings: u32::try_from(previewed.fatal.len()).unwrap_or(u32::MAX),
        // A child's launch has nobody to say its findings but the refusal.
        fatal: previewed
            .fatal
            .iter()
            .map(|row| runs::LaunchFinding {
                text: row.text.clone(),
                remedy: row.remedy.clone(),
                finding: row
                    .cause
                    .as_ref()
                    .map(|cause| runs_application::run_diagnostic(cause)),
            })
            .collect(),
        untrusted_settings: previewed.plan.untrusted.clone(),
    };
    HostedChild {
        context: plan.context.clone(),
        model: plan.model.clone(),
        effort: plan.effort.clone(),
        permissions: plan.permissions.clone(),
        surfaces: run_ports::LaunchSurfaces(plan.surfaces.clone()),
        settings,
        dotenv: plan.dotenv.clone(),
        evidence,
        withheld,
    }
}

impl HostedChild {
    /// What the child is given, as its run's enqueue journals it (step 9,
    /// owner ruling 2026-11-17): its servers' names and its permissions
    /// document, never a server's command or environment.
    pub fn grant(&self) -> runs::Grant {
        grant_of(
            &self.surfaces.0,
            self.permissions.as_deref(),
            &self.withheld,
        )
    }
}

/// What a launch carrying `surfaces` and the permissions document is
/// given, as the enqueue journals it: shared by a hosted child's and a
/// one-shot's.
pub(crate) fn grant_of(
    surfaces: &surface_ports::Inputs,
    permissions: Option<&str>,
    withheld: &[run_ports::Withheld],
) -> runs::Grant {
    // As the engine carries them: none without context (OD-38), else
    // ctxloom's own, which shadows one of its name (OD-6), and the rest.
    let mut mcp_servers = std::collections::BTreeSet::new();
    if !surfaces.no_context {
        mcp_servers.insert(surface_ports::CTXLOOM_SERVER.to_string());
        mcp_servers.extend(surfaces.mcp.iter().map(|server| server.name.clone()));
    }
    runs::Grant {
        mcp_servers: mcp_servers.into_iter().collect(),
        permissions: permissions.unwrap_or_default().to_string(),
        // Stamped at the enqueue, from what its enqueuer evidenced.
        footprint: None,
        withheld_servers: withheld
            .iter()
            .map(|w| runs::WithheldServer {
                server: w.server.clone(),
                variable: w.variable.clone(),
            })
            .collect(),
    }
}

/// An incarnation a session owes (`IncarnationOwed`), as the launch runner
/// folds it: the session, the incarnation, and the engine the session runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Owed {
    /// The session's stable id, as UUID text.
    pub session: String,
    pub incarnation: u32,
    pub engine: String,
    /// The session's owner and its own name, as its fold holds them.
    pub owner: Option<runs::Requester>,
    pub harp: String,
    /// The incarnation the session has open, as the same fold holds it (0:
    /// none), stated on the enqueue so a run is never enqueued for an
    /// incarnation that ended since it was owed.
    pub open_incarnation: u32,
}

/// What the environment says an owed run is judged and started on. `handoff`
/// is what the spawner starts the runner from; the effect only carries it.
pub struct Gathered<H> {
    pub evidence: Evidence,
    pub grant: runs::Grant,
    pub spec: runs::LaunchSpec,
    pub handoff: H,
}

/// Reads the environment an owed run depends on: the credential, the engines
/// driven, the settings' trust, the plan's findings and the sealed launch
/// spec. This is why the launch is an effect and not a stateless policy: a
/// policy sees one event and may read none of these.
pub trait Gather: Send + Sync {
    type Handoff: Send;

    /// The environment of `owed`; an error is the code of why it cannot be
    /// read, and refuses the launch.
    fn gather(&self, owed: &Owed) -> Result<Gathered<Self::Handoff>, String>;
}

/// Spawns the runner process that is the client of a run.
pub trait Spawn<H>: Send + Sync {
    /// The pid of the runner of `run`, spawned from `handoff`. An `Err`
    /// started nothing.
    fn spawn(
        &self,
        run: &str,
        owed: &Owed,
        handoff: H,
    ) -> impl Future<Output = Result<u32, ChildError>> + Send;
}

/// Tells the owed incarnation's session its launch ended without a run to
/// host it, as a fact on the session.
pub trait RecordRefusal: Send + Sync {
    fn refused(&self, owed: &Owed, code: &str) -> impl Future<Output = ()> + Send;
}

/// What the launch runner did with one owed incarnation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launched {
    /// Enqueued, and its runner spawned.
    Spawned { run: String, pid: u32 },
    /// Its run was enqueued already (a redelivery, a restart), or its
    /// incarnation is no longer the open one: nothing done.
    Duplicate,
    /// An engine the daemon loop hosts: nothing done.
    Left,
    /// Refused for good; the session was told `code`.
    Refused { code: String },
    /// Enqueued, but the runner could not be spawned; the session was told.
    Unstarted,
    /// The kernel failed the enqueue; deliver the owed incarnation again.
    Again,
}

/// The enqueue-and-spawn half of a hosted child's launch: a runner-shaped
/// effect keyed by the run's root, which `EnqueueRun` is keyed by too, so a
/// redelivery is the run's own `already-enqueued` refusal and spawns nothing.
pub struct LaunchRunner<E: Edge, G: Gather, S, R> {
    enqueuer: Enqueuer<E>,
    environment: G,
    spawner: S,
    refusals: R,
    /// The engines whose children a runner hosts; any other is the daemon
    /// loop's.
    hosted: Vec<String>,
    handoff: PhantomData<fn() -> G::Handoff>,
}

impl<E, G, S, R> LaunchRunner<E, G, S, R>
where
    E: Edge,
    G: Gather,
    S: Spawn<G::Handoff>,
    R: RecordRefusal,
{
    pub fn new(edge: Arc<E>, environment: G, spawner: S, refusals: R, hosted: Vec<String>) -> Self {
        LaunchRunner {
            enqueuer: Enqueuer::new(edge),
            environment,
            spawner,
            refusals,
            hosted,
            handoff: PhantomData,
        }
    }

    pub fn spawner(&self) -> &S {
        &self.spawner
    }

    pub fn refusals(&self) -> &R {
        &self.refusals
    }

    pub fn environment(&self) -> &G {
        &self.environment
    }

    /// Launch the run `owed` names.
    pub async fn owed(&self, owed: &Owed) -> Launched {
        if !self.hosted.contains(&owed.engine) {
            return Launched::Left;
        }
        let gathered = match self.environment.gather(owed) {
            Ok(gathered) => gathered,
            Err(code) => return self.refused(owed, code).await,
        };
        let enqueued = self
            .enqueuer
            .enqueue(EnqueueRequest {
                session: owed.session.clone(),
                incarnation: owed.incarnation,
                mode: runs::RunMode::Structured,
                evidence: gathered.evidence,
                grant: Some(gathered.grant),
                spec: Some(gathered.spec),
                owner: owed.owner.clone(),
                harp: owed.harp.clone(),
                open_incarnation: Some(owed.open_incarnation),
                location: None,
                footprint: Box::default(),
            })
            .await;
        let run = match enqueued {
            Ok(enqueued) => run_text(&enqueued.run),
            // Opened by another already, or no longer the incarnation the session
            // has open: not this launch's to make, and no failed launch.
            Err(EnqueueError::Refused(
                RunRejection::AlreadyEnqueued | RunRejection::NotTheOpenIncarnation { .. },
            )) => return Launched::Duplicate,
            Err(EnqueueError::Refused(rejection)) => {
                let code = coded_diagnostic::Diagnostic::code(&rejection).to_string();
                return self.refused(owed, code).await;
            }
            Err(EnqueueError::Failed(_)) => return Launched::Again,
        };
        match self.spawner.spawn(&run, owed, gathered.handoff).await {
            Ok(pid) => Launched::Spawned { run, pid },
            Err(_) => {
                self.refusals.refused(owed, LAUNCH_FAILED).await;
                Launched::Unstarted
            }
        }
    }

    async fn refused(&self, owed: &Owed, code: String) -> Launched {
        self.refusals.refused(owed, &code).await;
        Launched::Refused { code }
    }
}

/// What the session is told when a runner could not be spawned for its run.
pub const LAUNCH_FAILED: &str = "launch-failed";

fn run_text(run: &angzarr_embedded::v1::Uuid) -> String {
    uuid::Uuid::from_slice(&run.value)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "hosted.test.rs"]
mod tests;
