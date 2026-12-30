//! DefaultWorkerFiles: the work of the worker with files, begun and its outcome reported as a fact of the same worker. The host's work
//! is complete when it returns and finds what a first try did, so a repeat (a kill in the middle, the event asked again) changes nothing.

use angzarr_embedded::markup::AggregateRoot as _;
use worker_v2::domain::{
    Asks, PersonAnswered, RecordChangeMade, RecordStoreSetAside, RecordWorktreeEnded,
    RecordWorktreeMade, RecordWorktreeRefused, StoreAsideWanted, WorkerClosed, WorkerRoot,
    WorktreeHow, WorktreeWanted,
};

use crate::domain::*;
use crate::files::{Ended, Files, HostFiles, Written};

#[derive(Clone, Debug, Default)]
pub struct DefaultWorkerFiles {
    pub files: HostFiles,
}

type Sent = Result<Outputs<WorkerFilesSends>, Bug>;
type Judged = Result<Verdict<Outputs<WorkerFilesSends>>, Bug>;

fn failed(what: &'static str) -> Bug {
    Bug::new(what).retryable(RetryableStatus::Unavailable)
}

/// The fact that says how a worktree ended.
pub fn ended(how: Ended) -> RecordWorktreeEnded {
    let (how, keeps, why) = match how {
        Ended::Removed => (WorktreeHow::Removed, String::new(), String::new()),
        Ended::AlreadyGone => (WorktreeHow::AlreadyGone, String::new(), String::new()),
        Ended::Kept { keeps } => (WorktreeHow::Kept, keeps, String::new()),
        Ended::Failed { why } => (WorktreeHow::Failed, String::new(), why),
    };
    RecordWorktreeEnded { how, keeps, why }
}

impl DefaultWorkerFiles {
    /// The host's work, on a thread meant for it: it blocks.
    async fn host<T: Send + 'static>(
        &self,
        work: impl FnOnce(std::sync::Arc<dyn Files>) -> T + Send + 'static,
    ) -> Result<T, Bug> {
        let files = self.files.files();
        tokio::task::spawn_blocking(move || work(files))
            .await
            .map_err(|_| failed("worker-app-files-did-not-end"))
    }
}

impl WorkerFiles for DefaultWorkerFiles {
    async fn worktree_wanted_verdict(&self, _: &WorktreeWanted, _: &ReactorContext) -> Judged {
        Ok(Verdict::Deliver)
    }

    async fn worktree_wanted(&self, e: &WorktreeWanted, ctx: &ReactorContext) -> Sent {
        let (name, project, commit) = (e.name.clone(), e.project.clone(), e.commit.clone());
        let made = self
            .host(move |files| files.make_tree(&name, &project, &commit))
            .await?;
        let root = WorkerRoot::of(ctx.source_root().clone());
        Ok(match made {
            Ok(tree) => Outputs::new().send_to(
                root,
                RecordWorktreeMade {
                    directory: tree.directory,
                    branch: tree.branch,
                    left_out: tree.left_out,
                },
            ),
            Err(none) => Outputs::new().send_to(
                root,
                RecordWorktreeRefused {
                    why: none.why,
                    todo: none.todo,
                },
            ),
        })
    }

    async fn worker_closed_verdict(&self, _: &WorkerClosed, _: &ReactorContext) -> Judged {
        Ok(Verdict::Deliver)
    }

    async fn worker_closed(&self, e: &WorkerClosed, ctx: &ReactorContext) -> Sent {
        // A worker with no directory of its own has nothing to take back: its orchestrator is told by the family.
        if !e.own_directory {
            return Ok(Outputs::new());
        }
        let (name, project) = (e.name.clone(), e.project.clone());
        let (directory, branch) = (e.directory.clone(), e.branch.clone());
        let how = self
            .host(move |files| files.end_tree(&name, &project, &directory, &branch))
            .await?;
        Ok(Outputs::new().send_to(WorkerRoot::of(ctx.source_root().clone()), ended(how)))
    }

    async fn store_aside_wanted_verdict(&self, _: &StoreAsideWanted, _: &ReactorContext) -> Judged {
        Ok(Verdict::Deliver)
    }

    async fn store_aside_wanted(&self, e: &StoreAsideWanted, ctx: &ReactorContext) -> Sent {
        let (name, session, file) = (e.name.clone(), e.session.clone(), e.file.clone());
        let named = file.clone();
        let aside = self
            .host(move |files| files.set_aside(&name, &session, &file))
            .await?;
        // What lasts is a fact with its reason, never an error that blocks the stream: a record that cannot be moved is told, and the person
        // can ask again.
        let (r#where, why) = match aside {
            Ok(r#where) => (r#where, String::new()),
            Err(why) => (String::new(), why),
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ctx.source_root().clone()),
            RecordStoreSetAside {
                file: named,
                r#where,
                why,
            },
        ))
    }

    async fn person_answered_verdict(&self, _: &PersonAnswered, _: &ReactorContext) -> Judged {
        Ok(Verdict::Deliver)
    }

    async fn person_answered(&self, e: &PersonAnswered, ctx: &ReactorContext) -> Sent {
        // Only the yes to a change is the reactor's; the others are the session's and the worker's own.
        if e.what != Asks::Change || e.answer != "yes" {
            return Ok(Outputs::new());
        }
        let (directory, change) = (e.directory.clone(), e.change.clone());
        let written = self
            .host(move |files| files.write_change(&directory, &change))
            .await?;
        // What lasts is a fact with its reason: the agent is told why, and the stream goes on.
        let (written, why) = match written {
            Written::Yes => (true, String::new()),
            Written::Changed => (false, String::new()),
            Written::Failed(why) => (false, why),
        };
        Ok(Outputs::new().send_to(
            WorkerRoot::of(ctx.source_root().clone()),
            RecordChangeMade {
                id: e.id.clone(),
                written,
                why,
            },
        ))
    }

    async fn stream_deleted_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }
}
