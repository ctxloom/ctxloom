//! A project (ruling K4: its id IS its harp): the `projects` aggregate, one stream per project,
//! rooted on its resource name ([`sessions::project_id_root`]). It registers the project on
//! first sight, rechecks it on every access and keeps the last root it was seen at.

use angzarr_embedded::markup::{Context, DomainMessage, Failed, PageContext, Report};

use sessions::{validate, SessionRejection};

use crate::refusal::refuse;
use crate::{
    Bug, ProjectEvent, ProjectIdentityAdopted, ProjectRegistered, ProjectRejection,
    ProjectRootChanged, ProjectState, RecordSealKeySeen, RecordSealKeySeenEmits, RegisterProject,
    RegisterProjectEmits, RegisterProjectRefuses, SealKeySeen,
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
    /// Register the project's root and VCS identity on first sight, or
    /// recheck them (owner, 2026-11-12, project registration): nothing when
    /// it is registered, they match and its root is the one it was seen at.
    /// A recheck from another root of the same repository records the move:
    /// the root is the last one seen. A project registered with an empty
    /// identity (outside git) adopts the first it is seen with, a common
    /// dir and a root commit, as `ProjectIdentityAdopted`, and is held to
    /// it strictly after (owner, 2026-11-12, after step 5). Refused for an
    /// id that is no harp (ruling K4: the id IS the harp) and for a root
    /// commit that is not the one registered (another repository at its
    /// place), naming the registered project. Only the root commit is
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
                    HarpInvalid{harp, reason} => ProjectHarpInvalid,
                    IdentityChanged{project, root, registered_commit, found_commit} => ProjectIdentityMismatch,
                ]
            )
        };
        if let Err(SessionRejection::HarpInvalid { harp, reason }) = validate(&cmd.project_id) {
            return Err(fail(ProjectRejection::HarpInvalid { harp, reason }));
        }
        if state.project_id.is_empty() {
            return Ok(ProjectRegistered {
                project_id: cmd.project_id,
                root: cmd.root,
                git_common_dir: cmd.git_common_dir,
                root_commit: cmd.root_commit,
                name: cmd.name,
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
                root: cmd.root,
            }
            .into());
        }
        if cmd.root_commit != state.root_commit {
            return Err(fail(ProjectRejection::IdentityChanged {
                project: format!("projects/{}", state.project_id),
                root: cmd.root,
                registered_commit: state.root_commit.clone(),
                found_commit: cmd.root_commit,
            }));
        }
        if !cmd.root.is_empty() && cmd.root != state.root {
            return Ok(ProjectRootChanged { root: cmd.root }.into());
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

    fn apply_seal_key_seen(state: &mut Self, event: &SealKeySeen, _page: &PageContext<'_>) {
        fold_project(&mut state.project, ProjectEvent::SealKeySeen(event.clone()));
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

    fn apply_project_root_changed(
        state: &mut Self,
        event: &ProjectRootChanged,
        _page: &PageContext<'_>,
    ) {
        fold_project(
            &mut state.project,
            ProjectEvent::ProjectRootChanged(event.clone()),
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
/// registration holds (the aggregate records it once); an adoption gives an
/// empty identity the one it adopted; the root is the last one seen.
pub fn fold_project(state: &mut ProjectState, event: ProjectEvent) {
    match event {
        ProjectEvent::ProjectRegistered(registered) if state.project_id.is_empty() => {
            state.project_id = registered.project_id;
            state.name = registered.name;
            state.root = registered.root;
            state.git_common_dir = registered.git_common_dir;
            state.root_commit = registered.root_commit;
        }
        ProjectEvent::ProjectIdentityAdopted(adopted) if state.root_commit.is_empty() => {
            state.git_common_dir = adopted.git_common_dir;
            state.root_commit = adopted.root_commit;
            if !adopted.root.is_empty() {
                state.root = adopted.root;
            }
        }
        ProjectEvent::ProjectRootChanged(changed) => state.root = changed.root,
        ProjectEvent::SealKeySeen(seen) => {
            if seen.current {
                state.current_seal_key = seen.key_id.clone();
            }
            state.seal_keys.insert(seen.key_id, seen.fingerprint);
        }
        ProjectEvent::ProjectRegistered(_) | ProjectEvent::ProjectIdentityAdopted(_) => {}
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
