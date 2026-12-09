//! A project's harp (owner S54): the `projects` aggregate, one stream per
//! project holding the harp it was named with, minted once and never
//! changed, rooted on the project id ([`crate::project_id_root`]: it mints
//! the name, so it cannot be rooted on it); and the `project-names` claim,
//! rooted on the project's resource name ([`crate::ProjectName::root`],
//! owner 2026-11-12, slice 2 B3/re-root), so a project harp is unique for
//! the user because a stream is.

// The `#[aggregate]` macro generates the project's fact enum from its
// handlers, and every fact is `Record*` (the naming rule, OD-53), so its
// variants share the prefix by design (clippy::enum_variant_names).
#![allow(clippy::enum_variant_names)]

use angzarr_embedded::markup::{
    pack_message, Bug, Context, DomainMessage, Emit, FactEmit, Failed, PageContext, Refuses,
    Report, Snapshots,
};
use angzarr_embedded_macros::{aggregate, applies, handles_cmd, handles_fact};

use crate::refusal::refuse;
use crate::{
    validate, ClaimProjectName, HarpInvalid, NameProject, ProjectCommand, ProjectEvent,
    ProjectHarpMismatch, ProjectIdentityAdopted, ProjectIdentityMismatch, ProjectNameClaimed,
    ProjectNameCommand, ProjectNameEvent, ProjectNameState, ProjectNameTaken, ProjectNamed,
    ProjectRegistered, ProjectState, RegisterProject, SessionRejection, UnnamedProject,
};
use crate::{
    KeepsSession, ProjectIdMoved, RecordProjectIdMoved, RecordRemovalStepDone, RecordSealKeySeen,
    RemovalEvidence, RemovalStepDone, RemoveSession, SealKeySeen, SessionKept, SessionLive,
    SessionLockHeld, SessionRemovalIntended, WithinRetention,
};

/// A session removal's steps, in order (O2, step 10b U9): its worktrees
/// reclaimed, its directory and its lock renamed into the ctxloom home's
/// trash, its streams purged, its trash slot removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalStep {
    /// Its worktrees reclaimed (files).
    Worktrees,
    /// Its directory and lock renamed into the trash (files).
    Trash,
    /// Its event streams purged: the one step that destroys event-store
    /// history.
    PurgeStreams,
    /// Its trash slot removed (files).
    PurgeTrash,
}

impl RemovalStep {
    /// Every step, in the order a removal runs them.
    pub const ALL: [RemovalStep; 4] = [
        RemovalStep::Worktrees,
        RemovalStep::Trash,
        RemovalStep::PurgeStreams,
        RemovalStep::PurgeTrash,
    ];

    /// The word the removal's intent records the step under.
    pub const fn word(self) -> &'static str {
        match self {
            RemovalStep::Worktrees => "worktrees",
            RemovalStep::Trash => "trash",
            RemovalStep::PurgeStreams => "purge",
            RemovalStep::PurgeTrash => "purge_trash",
        }
    }
}

/// Why a session's removal is refused on `evidence`, if it is: its lock
/// does not prove its owner ended (unless `even_if_live`), its held lock
/// keeps its directory from being moved (D18: the evidence names it only
/// on Windows, so `even_if_live` cannot pass it), it is kept, it
/// ended within the transcript retention, or a worktree keeps it. The one
/// judgement `RemoveSession`'s decide and a removal's preview share.
pub fn removal_refused(evidence: &RemovalEvidence, even_if_live: bool) -> Option<SessionRejection> {
    let harp = evidence.harp.clone();
    if !evidence.ended && !even_if_live {
        return Some(SessionRejection::SessionLive {
            harp,
            reason: evidence.not_ended.clone(),
        });
    }
    if evidence.kept {
        return Some(SessionRejection::SessionKept { harp });
    }
    if !evidence.retained.is_empty() {
        return Some(SessionRejection::WithinRetention {
            harp,
            detail: evidence.retained.clone(),
        });
    }
    if evidence.spared + evidence.skipped > 0 {
        return Some(SessionRejection::KeepsSession {
            harp,
            spared: evidence.spared,
            skipped: evidence.skipped,
        });
    }
    None
}

/// The removal `request_id` of `harp`, intended.
fn intended(request_id: String, harp: String) -> SessionRemovalIntended {
    SessionRemovalIntended {
        request_id,
        harp,
        steps: RemovalStep::ALL
            .map(|step| step.word().to_string())
            .to_vec(),
    }
}

/// The request id the command `ctx` carries: its command id.
fn request_of(ctx: &Context) -> String {
    ctx.command
        .command_id
        .as_ref()
        .and_then(|id| uuid::Uuid::from_slice(&id.value).ok())
        .map(|id| id.to_string())
        .unwrap_or_default()
}

/// The project aggregate: its harp, folded from its stream.
#[derive(Clone, Debug, Default)]
pub struct ProjectAggregate {
    project: ProjectState,
}

impl ProjectAggregate {
    /// The folded project.
    pub fn state(&self) -> &ProjectState {
        &self.project
    }
}

/// Snapshots the folded state as its anchor, through the state's wire form:
/// a state its anchor cannot hold (a required field not yet recorded) offers
/// none, and the stream is replayed whole.
impl Snapshots for ProjectAggregate {
    type Anchor = crate::generated::ProjectState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        <Self::Anchor as DomainMessage>::from_wire(self.project.clone().into()).ok()
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.project =
            ProjectState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        Ok(())
    }
}

#[aggregate(domain = "projects", command = ProjectCommand, event = ProjectEvent)]
impl ProjectAggregate {
    /// Name the project, once: `None` when it is named already, whatever
    /// harp is asked (its harp is permanent). A harp that is not one is
    /// refused as a session's is.
    #[handles_cmd(NameProject, refuses(HarpInvalid))]
    fn name(
        &self,
        cmd: NameProject,
        ctx: &Context,
    ) -> Result<Option<ProjectNamed>, Failed<Refuses<Self, NameProject>>> {
        let _ = ctx;
        if !self.project.harp.is_empty() {
            return Ok(None);
        }
        if let Err(rejection) = validate(&cmd.harp) {
            return Err(refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, NameProject>,
                [HarpInvalid{harp, reason} => HarpInvalid]
            ));
        }
        Ok(Some(ProjectNamed {
            project_id: cmd.project_id,
            harp: cmd.harp,
        }))
    }

    /// Register the project's root and VCS identity on first sight, or
    /// recheck them (owner, 2026-11-12, project registration): nothing when
    /// it is registered and they match. A project registered with an empty
    /// identity (outside git) adopts the first it is seen with, a common
    /// dir and a root commit, as `ProjectIdentityAdopted`, and is held to
    /// it strictly after (owner, 2026-11-12, after step 5). Refused for a project with no harp
    /// yet, for a client that expected another harp, and for a root commit
    /// that is not the one registered (another repository at its place),
    /// each naming the registered project. Only the root commit is
    /// rechecked: a worktree's root is another directory of the same
    /// repository, and its common directory is its primary checkout's.
    #[handles_cmd(
        RegisterProject,
        refuses(UnnamedProject, ProjectIdentityMismatch, ProjectHarpMismatch)
    )]
    fn register(
        &self,
        cmd: RegisterProject,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, RegisterProject>>> {
        let _ = ctx;
        let state = &self.project;
        let fail = |rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, RegisterProject>,
                [
                    ProjectNotNamed{project_id} => UnnamedProject,
                    ProjectIdentityChanged{project, root, registered_commit, found_commit} => ProjectIdentityMismatch,
                    ProjectHarpMismatch{project, expected} => ProjectHarpMismatch,
                ]
            )
        };
        if state.harp.is_empty() {
            return Err(fail(SessionRejection::ProjectNotNamed {
                project_id: cmd.project_id,
            }));
        }
        let project = format!("projects/{}", state.harp);
        if !cmd.expected_harp.is_empty() && cmd.expected_harp != state.harp {
            return Err(fail(SessionRejection::ProjectHarpMismatch {
                project,
                expected: cmd.expected_harp,
            }));
        }
        if state.root.is_empty() {
            return Ok(Emit::of(ProjectRegistered {
                project_id: cmd.project_id,
                root: cmd.root,
                git_common_dir: cmd.git_common_dir,
                root_commit: cmd.root_commit,
            }));
        }
        if state.root_commit.is_empty()
            && !cmd.root_commit.is_empty()
            && !cmd.git_common_dir.is_empty()
        {
            return Ok(Emit::of(ProjectIdentityAdopted {
                project_id: cmd.project_id,
                git_common_dir: cmd.git_common_dir,
                root_commit: cmd.root_commit,
            }));
        }
        if cmd.root_commit != state.root_commit {
            return Err(fail(SessionRejection::ProjectIdentityChanged {
                project,
                root: cmd.root,
                registered_commit: state.root_commit.clone(),
                found_commit: cmd.root_commit,
            }));
        }
        Ok(Emit::of(None::<ProjectRegistered>))
    }

    /// Remove one session (O2): judged on its evidence
    /// ([`removal_refused`]), then intended under the request id, its
    /// steps listed ([`RemovalStep`]).
    #[handles_cmd(
        RemoveSession,
        refuses(
            SessionLive,
            SessionKept,
            WithinRetention,
            KeepsSession,
            SessionLockHeld
        )
    )]
    fn remove(
        &self,
        cmd: RemoveSession,
        ctx: &Context,
    ) -> Result<Option<SessionRemovalIntended>, Failed<Refuses<Self, RemoveSession>>> {
        let evidence = cmd.evidence;
        if let Some(rejection) = removal_refused(&evidence, cmd.even_if_live) {
            return Err(refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, RemoveSession>,
                [
                    SessionLive{harp, reason} => SessionLive,
                    SessionKept{harp} => SessionKept,
                    WithinRetention{harp, detail} => WithinRetention,
                    KeepsSession{harp, spared, skipped} => KeepsSession,
                    SessionLockHeld{harp, lock} => SessionLockHeld,
                ]
            ));
        }
        Ok(Some(intended(request_of(ctx), cmd.harp)))
    }

    /// A seal key of the project seen: recorded when it is new or becomes the
    /// current one, nothing otherwise (a resend, a key already held).
    #[handles_fact(RecordSealKeySeen)]
    fn seal_key_seen(&self, fact: RecordSealKeySeen, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let new = !self.project.seal_keys.contains_key(&fact.key_id);
        let moves = fact.current && self.project.current_seal_key != fact.key_id;
        Ok(FactEmit::of((new || moves).then(|| {
            pack_message(&SealKeySeen {
                key_id: fact.key_id,
                fingerprint: fact.fingerprint,
                current: fact.current,
            })
        })))
    }

    /// The project's directories moved from its id to its harp: recorded
    /// once, for the harp it is named with; nothing otherwise (a resend, a
    /// project not yet named, another harp).
    #[handles_fact(RecordProjectIdMoved)]
    fn id_moved(&self, fact: RecordProjectIdMoved, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let own = !self.project.harp.is_empty() && fact.harp == self.project.harp;
        Ok(FactEmit::of((own && !self.project.id_moved).then(|| {
            pack_message(&ProjectIdMoved { harp: fact.harp })
        })))
    }

    #[applies(ProjectIdMoved)]
    fn id_moved_applied(&mut self, event: ProjectIdMoved, page: &PageContext) {
        let _ = page;
        fold_project(&mut self.project, ProjectEvent::ProjectIdMoved(event));
    }

    #[applies(SealKeySeen)]
    fn seal_key_seen_applied(&mut self, event: SealKeySeen, page: &PageContext) {
        let _ = page;
        fold_project(&mut self.project, ProjectEvent::SealKeySeen(event));
    }

    /// A removal's next step done: recorded for an open removal at that
    /// step, nothing otherwise (a redelivery, a step out of order).
    #[handles_fact(RecordRemovalStepDone)]
    fn removal_step(
        &self,
        fact: RecordRemovalStepDone,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let next = self
            .project
            .removals
            .get(&fact.request_id)
            .is_some_and(|open| open.done == fact.step);
        Ok(FactEmit::of(next.then(|| {
            pack_message(&RemovalStepDone {
                request_id: fact.request_id,
                step: fact.step,
            })
        })))
    }

    #[applies(SessionRemovalIntended)]
    fn removal_intended(&mut self, event: SessionRemovalIntended, page: &PageContext) {
        let _ = page;
        fold_project(
            &mut self.project,
            ProjectEvent::SessionRemovalIntended(event),
        );
    }

    #[applies(RemovalStepDone)]
    fn removal_step_done(&mut self, event: RemovalStepDone, page: &PageContext) {
        let _ = page;
        fold_project(&mut self.project, ProjectEvent::RemovalStepDone(event));
    }

    #[applies(ProjectNamed)]
    fn named(&mut self, event: ProjectNamed, page: &PageContext) {
        let _ = page;
        fold_project(&mut self.project, ProjectEvent::ProjectNamed(event));
    }

    #[applies(ProjectRegistered)]
    fn registered(&mut self, event: ProjectRegistered, page: &PageContext) {
        let _ = page;
        fold_project(&mut self.project, ProjectEvent::ProjectRegistered(event));
    }

    #[applies(ProjectIdentityAdopted)]
    fn adopted(&mut self, event: ProjectIdentityAdopted, page: &PageContext) {
        let _ = page;
        fold_project(
            &mut self.project,
            ProjectEvent::ProjectIdentityAdopted(event),
        );
    }
}

/// Fold one of a project stream's events into `state`: the aggregate's and
/// every reader's one fold (the session index, the daemon's API). The first
/// name and the first registration hold (the aggregate records neither
/// twice); an adoption gives an empty identity the one it adopted, its
/// root unchanged.
pub fn fold_project(state: &mut ProjectState, event: ProjectEvent) {
    match event {
        ProjectEvent::ProjectNamed(named) if state.harp.is_empty() => {
            state.project_id = named.project_id;
            state.harp = named.harp;
        }
        ProjectEvent::ProjectRegistered(registered) if state.root.is_empty() => {
            state.project_id = registered.project_id;
            state.root = registered.root;
            state.git_common_dir = registered.git_common_dir;
            state.root_commit = registered.root_commit;
        }
        ProjectEvent::ProjectIdentityAdopted(adopted) if state.root_commit.is_empty() => {
            state.git_common_dir = adopted.git_common_dir;
            state.root_commit = adopted.root_commit;
        }
        ProjectEvent::SessionRemovalIntended(intended) => {
            state.removals.insert(
                intended.request_id.clone(),
                crate::OpenRemoval {
                    request_id: intended.request_id,
                    harp: intended.harp,
                    steps: intended.steps,
                    done: 0,
                },
            );
        }
        ProjectEvent::RemovalStepDone(done) => {
            let finished = state
                .removals
                .get_mut(&done.request_id)
                .is_some_and(|open| {
                    open.done = open.done.max(done.step + 1);
                    open.done as usize >= open.steps.len()
                });
            if finished {
                state.removals.remove(&done.request_id);
            }
        }
        ProjectEvent::ProjectIdMoved(_) => state.id_moved = true,
        ProjectEvent::SealKeySeen(seen) => {
            if seen.current {
                state.current_seal_key = seen.key_id.clone();
            }
            state.seal_keys.insert(seen.key_id, seen.fingerprint);
        }
        ProjectEvent::ProjectNamed(_)
        | ProjectEvent::ProjectRegistered(_)
        | ProjectEvent::ProjectIdentityAdopted(_) => {}
    }
}

/// The project harp's claim: which project holds it.
#[derive(Clone, Debug, Default)]
pub struct ProjectNameAggregate {
    claim: ProjectNameState,
}

impl ProjectNameAggregate {
    /// The folded claim.
    pub fn state(&self) -> &ProjectNameState {
        &self.claim
    }
}

/// Snapshots the folded state as its anchor, through the state's wire form:
/// a state its anchor cannot hold (a required field not yet recorded) offers
/// none, and the stream is replayed whole.
impl Snapshots for ProjectNameAggregate {
    type Anchor = crate::generated::ProjectNameState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        <Self::Anchor as DomainMessage>::from_wire(self.claim.clone().into()).ok()
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.claim =
            ProjectNameState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        Ok(())
    }
}

#[aggregate(domain = "project-names", command = ProjectNameCommand, event = ProjectNameEvent)]
impl ProjectNameAggregate {
    /// Take the harp for a project; `None` when its holder asks again.
    #[handles_cmd(ClaimProjectName, refuses(ProjectNameTaken))]
    fn claim(
        &self,
        cmd: ClaimProjectName,
        ctx: &Context,
    ) -> Result<Option<ProjectNameClaimed>, Failed<Refuses<Self, ClaimProjectName>>> {
        let _ = ctx;
        if self.claim.project_id == cmd.project_id {
            return Ok(None);
        }
        if !self.claim.project_id.is_empty() {
            return Err(refuse!(
                SessionRejection,
                SessionRejection::ProjectNameTaken { harp: cmd.harp },
                Refuses<Self, ClaimProjectName>,
                [ProjectNameTaken{harp} => ProjectNameTaken]
            ));
        }
        Ok(Some(ProjectNameClaimed {
            harp: cmd.harp,
            project_id: cmd.project_id,
        }))
    }

    #[applies(ProjectNameClaimed)]
    fn claimed(&mut self, event: ProjectNameClaimed, page: &PageContext) {
        let _ = page;
        self.claim = ProjectNameState {
            harp: event.harp,
            project_id: event.project_id,
        };
    }
}

#[cfg(test)]
#[path = "projects.test.rs"]
mod tests;
