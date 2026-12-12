//! A project's harp (owner S54): the `projects` aggregate, one stream per
//! project holding the harp it was named with, minted once and never
//! changed, rooted on the project's resource name
//! ([`sessions::project_id_root`], ruling K4); and the `project-names` claim,
//! rooted on the same name in its own domain ([`sessions::ProjectName::root`]),
//! so a project harp is unique for the user because a stream is.

// The `#[aggregate]` macro generates the project's fact enum from its
// handlers, and every fact is `Record*` (the naming rule, OD-53), so its
// variants share the prefix by design (clippy::enum_variant_names).
#![allow(clippy::enum_variant_names)]

use angzarr_embedded::markup::{
    pack_message, Bug, Context, DomainMessage, Emit, FactEmit, Failed, PageContext, Refuses,
    Report, Snapshots,
};
use angzarr_embedded_macros::{aggregate, applies, handles_cmd, handles_fact};

use sessions::{validate, SessionRejection};

use crate::refusal::refuse;
use crate::{
    ClaimProjectName, NameProject, ProjectCommand, ProjectEvent, ProjectHarpInvalid,
    ProjectHarpMismatch, ProjectIdentityAdopted, ProjectIdentityMismatch, ProjectNameClaimed,
    ProjectNameCommand, ProjectNameEvent, ProjectNameState, ProjectNameTaken, ProjectNamed,
    ProjectRegistered, ProjectRejection, ProjectState, RegisterProject, UnnamedProject,
};
use crate::{ProjectIdMoved, RecordProjectIdMoved, RecordSealKeySeen, SealKeySeen};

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
    #[handles_cmd(NameProject, refuses(ProjectHarpInvalid))]
    fn name(
        &self,
        cmd: NameProject,
        ctx: &Context,
    ) -> Result<Option<ProjectNamed>, Failed<Refuses<Self, NameProject>>> {
        let _ = ctx;
        if !self.project.harp.is_empty() {
            return Ok(None);
        }
        if let Err(SessionRejection::HarpInvalid { harp, reason }) = validate(&cmd.harp) {
            return Err(refuse!(
                ProjectRejection,
                ProjectRejection::HarpInvalid { harp, reason },
                Refuses<Self, NameProject>,
                [HarpInvalid{harp, reason} => ProjectHarpInvalid]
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
                ProjectRejection,
                rejection,
                Refuses<Self, RegisterProject>,
                [
                    NotNamed{project_id} => UnnamedProject,
                    IdentityChanged{project, root, registered_commit, found_commit} => ProjectIdentityMismatch,
                    HarpMismatch{project, expected} => ProjectHarpMismatch,
                ]
            )
        };
        if state.harp.is_empty() {
            return Err(fail(ProjectRejection::NotNamed {
                project_id: cmd.project_id,
            }));
        }
        let project = format!("projects/{}", state.harp);
        if !cmd.expected_harp.is_empty() && cmd.expected_harp != state.harp {
            return Err(fail(ProjectRejection::HarpMismatch {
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
            return Err(fail(ProjectRejection::IdentityChanged {
                project,
                root: cmd.root,
                registered_commit: state.root_commit.clone(),
                found_commit: cmd.root_commit,
            }));
        }
        Ok(Emit::of(None::<ProjectRegistered>))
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
                ProjectRejection,
                ProjectRejection::NameTaken { harp: cmd.harp },
                Refuses<Self, ClaimProjectName>,
                [NameTaken{harp} => ProjectNameTaken]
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
#[path = "aggregate.test.rs"]
mod tests;
