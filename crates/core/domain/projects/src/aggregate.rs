//! A project's harp (owner S54): the `projects` aggregate, one stream per
//! project holding the harp it was named with, minted once and never
//! changed, rooted on the project's resource name
//! ([`sessions::project_id_root`], ruling K4); and the `project-names` claim,
//! rooted on the same name in its own domain ([`sessions::ProjectName::root`]),
//! so a project harp is unique for the user because a stream is.

use angzarr_embedded::markup::{Context, DomainMessage, Failed, PageContext, Report};

use sessions::{validate, SessionRejection};

use crate::refusal::refuse;
use crate::{
    Bug, ClaimProjectName, ClaimProjectNameEmits, NameProject, NameProjectEmits, ProjectEvent,
    ProjectHarpInvalid, ProjectIdMoved, ProjectIdentityAdopted, ProjectNameClaimed,
    ProjectNameState, ProjectNameTaken, ProjectNamed, ProjectRegistered, ProjectRejection,
    ProjectState, RecordProjectIdMoved, RecordProjectIdMovedEmits, RecordSealKeySeen,
    RecordSealKeySeenEmits, RegisterProject, RegisterProjectEmits, RegisterProjectRefuses,
    SealKeySeen,
};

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

impl crate::domain::Project for ProjectAggregate {
    /// Name the project, once: nothing when it is named already, whatever
    /// harp is asked (its harp is permanent). A harp that is not one is
    /// refused as a session's is.
    fn name_project(
        &self,
        cmd: &NameProject,
        _ctx: &Context,
    ) -> Result<NameProjectEmits<Self>, Failed<ProjectHarpInvalid>> {
        if !self.project.harp.is_empty() {
            return Ok(NameProjectEmits::none());
        }
        if let Err(SessionRejection::HarpInvalid { harp, reason }) = validate(&cmd.harp) {
            return Err(refuse!(
                ProjectRejection,
                ProjectRejection::HarpInvalid { harp, reason },
                [HarpInvalid{harp, reason} => ProjectHarpInvalid]
            ));
        }
        Ok(ProjectNamed {
            project_id: cmd.project_id.clone(),
            harp: cmd.harp.clone(),
        }
        .into())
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
    fn register_project(
        &self,
        cmd: &RegisterProject,
        _ctx: &Context,
    ) -> Result<RegisterProjectEmits<Self>, Failed<RegisterProjectRefuses>> {
        let cmd = cmd.clone();
        let state = &self.project;
        let fail = |rejection| {
            refuse!(
                ProjectRejection,
                rejection,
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
            return Ok(ProjectRegistered {
                project_id: cmd.project_id,
                root: cmd.root,
                git_common_dir: cmd.git_common_dir,
                root_commit: cmd.root_commit,
            }
            .into());
        }
        if state.root_commit.is_empty()
            && !cmd.root_commit.is_empty()
            && !cmd.git_common_dir.is_empty()
        {
            return Ok(ProjectIdentityAdopted {
                project_id: cmd.project_id,
                git_common_dir: cmd.git_common_dir,
                root_commit: cmd.root_commit,
            }
            .into());
        }
        if cmd.root_commit != state.root_commit {
            return Err(fail(ProjectRejection::IdentityChanged {
                project,
                root: cmd.root,
                registered_commit: state.root_commit.clone(),
                found_commit: cmd.root_commit,
            }));
        }
        Ok(RegisterProjectEmits::none())
    }

    /// A seal key of the project seen: recorded when it is new or becomes the
    /// current one, nothing otherwise (a resend, a key already held).
    fn record_seal_key_seen(
        &self,
        fact: &RecordSealKeySeen,
        _ctx: &Context,
    ) -> Result<RecordSealKeySeenEmits, Bug> {
        let new = !self.project.seal_keys.contains_key(&fact.key_id);
        let moves = fact.current && self.project.current_seal_key != fact.key_id;
        Ok(if new || moves {
            SealKeySeen {
                key_id: fact.key_id.clone(),
                fingerprint: fact.fingerprint.clone(),
                current: fact.current,
            }
            .into()
        } else {
            RecordSealKeySeenEmits::none()
        })
    }

    /// The project's directories moved from its id to its harp: recorded
    /// once, for the harp it is named with; nothing otherwise (a resend, a
    /// project not yet named, another harp).
    fn record_project_id_moved(
        &self,
        fact: &RecordProjectIdMoved,
        _ctx: &Context,
    ) -> Result<RecordProjectIdMovedEmits, Bug> {
        let own = !self.project.harp.is_empty() && fact.harp == self.project.harp;
        Ok(if own && !self.project.id_moved {
            ProjectIdMoved {
                harp: fact.harp.clone(),
            }
            .into()
        } else {
            RecordProjectIdMovedEmits::none()
        })
    }

    fn apply_project_id_moved(state: &mut Self, event: &ProjectIdMoved, _page: &PageContext<'_>) {
        fold_project(
            &mut state.project,
            ProjectEvent::ProjectIdMoved(event.clone()),
        );
    }

    fn apply_seal_key_seen(state: &mut Self, event: &SealKeySeen, _page: &PageContext<'_>) {
        fold_project(&mut state.project, ProjectEvent::SealKeySeen(event.clone()));
    }

    fn apply_project_named(state: &mut Self, event: &ProjectNamed, _page: &PageContext<'_>) {
        fold_project(
            &mut state.project,
            ProjectEvent::ProjectNamed(event.clone()),
        );
    }

    fn apply_project_registered(
        state: &mut Self,
        event: &ProjectRegistered,
        _page: &PageContext<'_>,
    ) {
        fold_project(
            &mut state.project,
            ProjectEvent::ProjectRegistered(event.clone()),
        );
    }

    fn apply_project_identity_adopted(
        state: &mut Self,
        event: &ProjectIdentityAdopted,
        _page: &PageContext<'_>,
    ) {
        fold_project(
            &mut state.project,
            ProjectEvent::ProjectIdentityAdopted(event.clone()),
        );
    }

    /// Snapshots the folded state as its anchor, through the state's wire form:
    /// a state its anchor cannot hold (a required field not yet recorded) offers
    /// none, and the stream is replayed whole.
    fn snapshot(&self) -> Option<crate::state_layer::ProjectState> {
        <crate::state_layer::ProjectState as DomainMessage>::from_wire(self.project.clone().into())
            .ok()
    }

    fn restore(&mut self, anchor: crate::state_layer::ProjectState) -> Result<(), Report> {
        self.project =
            ProjectState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        Ok(())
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

impl crate::project_names::ProjectName for ProjectNameAggregate {
    /// Take the harp for a project; nothing when its holder asks again.
    fn claim_project_name(
        &self,
        cmd: &ClaimProjectName,
        _ctx: &Context,
    ) -> Result<ClaimProjectNameEmits<Self>, Failed<ProjectNameTaken>> {
        if self.claim.project_id == cmd.project_id {
            return Ok(ClaimProjectNameEmits::none());
        }
        if !self.claim.project_id.is_empty() {
            return Err(refuse!(
                ProjectRejection,
                ProjectRejection::NameTaken {
                    harp: cmd.harp.clone()
                },
                [NameTaken{harp} => ProjectNameTaken]
            ));
        }
        Ok(ProjectNameClaimed {
            harp: cmd.harp.clone(),
            project_id: cmd.project_id.clone(),
        }
        .into())
    }

    fn apply_project_name_claimed(
        state: &mut Self,
        event: &ProjectNameClaimed,
        _page: &PageContext<'_>,
    ) {
        state.claim = ProjectNameState {
            harp: event.harp.clone(),
            project_id: event.project_id.clone(),
        };
    }

    /// Snapshots the folded state as its anchor, through the state's wire form:
    /// a state its anchor cannot hold (a required field not yet recorded) offers
    /// none, and the stream is replayed whole.
    fn snapshot(&self) -> Option<crate::project_names_state_layer::ProjectNameState> {
        <crate::project_names_state_layer::ProjectNameState as DomainMessage>::from_wire(
            self.claim.clone().into(),
        )
        .ok()
    }

    fn restore(
        &mut self,
        anchor: crate::project_names_state_layer::ProjectNameState,
    ) -> Result<(), Report> {
        self.claim =
            ProjectNameState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
