//! DefaultFamily: what the worker records for its family. The children are opened, written to and closed through their own workers; the
//! orchestrator, the senders of messages and whoever asked for a close are told what concerns them, by a fact `RecordNews` of ctxloom's.
//! The policy sees the event alone, which names the workers it needs.

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use worker_v2::domain::{
    Asks, Caller, ChildWanted, CloseAsked, CloseDelayed, CloseFailed, CloseWorker, MessageSent,
    MessageTurnedDown, OpenWorker, PersonAsked, RecordChildClosed, RecordChildNotOpened,
    RecordNews, SendToWorker, StoreDamaged, StoreSetAside, WorkerClosed, WorkerHalted, WorkerRoot,
    WorktreeEnded, WorktreeHow, WorktreeRefused,
};

use crate::domain::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultFamily;

type Said = Result<Outputs<FamilySends>, Bug>;

fn root(worker: &str) -> WorkerRoot {
    WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(worker)))
}

/// The fact that tells `to` something: about whom, what happened, what to do. Its id is the thing's own, so a repeat is one.
pub fn news(about: &str, what: &str, todo: &str, id: &str) -> RecordNews {
    RecordNews {
        about: about.to_owned(),
        what: what.to_owned(),
        todo: todo.to_owned(),
        id: id.to_owned(),
    }
}

/// The sequence of the event that is being followed, in its own stream: what makes the id of a news its own, so that the same thing
/// befalling a child again is told again, and a repeat of the one event is the same news.
fn at(ctx: &PolicyContext) -> u64 {
    ctx.trigger().sequence.map_or(0, |s| s.sequence)
}

/// What the orchestrator is told of the directory of a child that is closed, and what to do: nothing for one that was removed or is gone
/// already (there is nothing left to look at), what it keeps for one that stays, and why for one that could not be settled.
pub fn ended_news(
    how: WorktreeHow,
    directory: &str,
    keeps: &str,
    why: &str,
) -> Option<(String, String)> {
    match how {
        WorktreeHow::Removed | WorktreeHow::AlreadyGone => None,
        WorktreeHow::Failed => Some((
            format!("is closed, but its directory {directory} could not be settled: {why}"),
            "look at the directory, and remove it when it is saved".to_owned(),
        )),
        _ => Some((
            format!("is closed and its directory {directory} stays: {keeps}"),
            "look at what it holds, and remove it when it is saved".to_owned(),
        )),
    }
}

/// What is told to an orchestrator, if there is one.
fn told(orchestrator: &str, news: RecordNews) -> Said {
    if orchestrator.is_empty() {
        return Ok(Outputs::new());
    }
    Ok(Outputs::new().send_to(root(orchestrator), news))
}

impl Family for DefaultFamily {
    fn child_wanted(&self, e: &ChildWanted, _: &PolicyContext) -> Said {
        Ok(Outputs::new().send_to(
            root(&e.name),
            OpenWorker {
                name: e.name.clone(),
                kind: e.kind,
                role: e.role.clone(),
                orchestrator: e.orchestrator.clone(),
                orchestrator_in_container: e.orchestrator_in_container,
                // A child with a worktree of its own starts from the directory its orchestrator works in; the project is that directory's.
                project: if e.same_directory || e.directory.is_empty() {
                    e.project.clone()
                } else {
                    e.directory.clone()
                },
                title: e.title.clone(),
                message: e.message.clone(),
                has_message: !e.message.id.is_empty(),
                // A child that shares its orchestrator's directory has it; else it has a worktree, from the commit.
                directory: if e.same_directory {
                    e.directory.clone()
                } else {
                    String::new()
                },
                commit: if e.same_directory {
                    String::new()
                } else {
                    e.commit.clone()
                },
                may_miss: e.may_miss,
                // The tool that asked judged the role before it asked; the door of the child looks no further.
                role_exists: true,
            },
        ))
    }

    fn message_sent(&self, e: &MessageSent, _: &PolicyContext) -> Said {
        // The other worker stamps the moment and says whether it wakes: what the sender says is who, what and how urgent.
        let message = words_v2::domain::Message {
            id: e.id.clone(),
            text: e.text.clone(),
            urgency: e.urgency,
            from: e.from.clone(),
            accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
            may_wake: false,
        };
        Ok(Outputs::new().send_to(
            root(&e.to),
            SendToWorker {
                message,
                name: e.to.clone(),
            },
        ))
    }

    fn close_asked(&self, e: &CloseAsked, _: &PolicyContext) -> Said {
        let mut out = Outputs::new();
        for child in &e.children {
            out = out.send_to(
                root(child),
                CloseWorker {
                    name: child.clone(),
                    caller: Caller {
                        person: false,
                        worker: e.name.clone(),
                    },
                    with_children: true,
                    // The parent waits longer than the child has: the child ends, and says so, before the parent gives up.
                    until: e.until - std::time::Duration::from_secs(3),
                },
            );
        }
        Ok(out)
    }

    fn person_asked(&self, e: &PersonAsked, ctx: &PolicyContext) -> Said {
        if e.what != Asks::Host {
            return Ok(Outputs::new());
        }
        told(
            &e.orchestrator,
            news(
                &e.name,
                "waits for your person's yes to run on the host",
                "ask the person to answer in the inbox",
                &format!("host:{}:{}", e.id, at(ctx)),
            ),
        )
    }

    fn worktree_refused(&self, e: &WorktreeRefused, ctx: &PolicyContext) -> Said {
        told(
            &e.orchestrator,
            news(
                &e.name,
                &format!("has no worktree: {}", e.why),
                &e.todo,
                &format!("worktree-refused:{}:{}", e.name, at(ctx)),
            ),
        )
    }

    fn worker_halted(&self, e: &WorkerHalted, ctx: &PolicyContext) -> Said {
        told(
            &e.orchestrator,
            news(
                &e.name,
                &format!("is not running: {:?}{}", e.why, detail(&e.detail)),
                "resume it, or write to it",
                &format!("halted:{}:{}:{}", e.name, e.tries, at(ctx)),
            ),
        )
    }

    fn store_damaged(&self, e: &StoreDamaged, ctx: &PolicyContext) -> Said {
        told(
            &e.orchestrator,
            news(
                &e.name,
                &if e.problem.is_empty() {
                    format!("has a record that cannot be read ({})", e.unreadable)
                } else {
                    format!(
                        "has a record that cannot be read ({}: {})",
                        e.unreadable, e.problem
                    )
                },
                "ask the person to set the store aside",
                &format!("store-damaged:{}:{}", e.run, at(ctx)),
            ),
        )
    }

    fn store_set_aside(&self, e: &StoreSetAside, ctx: &PolicyContext) -> Said {
        told(
            &e.orchestrator,
            news(
                &e.name,
                &format!("has its damaged record set aside at {}", e.r#where),
                "something may be missing from what it knew",
                &format!("store-aside:{}:{}", e.name, at(ctx)),
            ),
        )
    }

    fn worktree_ended(&self, e: &WorktreeEnded, ctx: &PolicyContext) -> Said {
        let mut out = Outputs::new();
        if e.orchestrator.is_empty() {
            return Ok(out);
        }
        out = out.send_to(
            root(&e.orchestrator),
            RecordChildClosed {
                child: e.name.clone(),
            },
        );
        if let Some((what, todo)) = ended_news(e.how, &e.directory, &e.keeps, &e.why) {
            out = out.send_to(
                root(&e.orchestrator),
                news(
                    &e.name,
                    &what,
                    &todo,
                    &format!("directory-stays:{}:{}", e.name, at(ctx)),
                ),
            );
        }
        Ok(out)
    }

    fn worker_closed(&self, e: &WorkerClosed, ctx: &PolicyContext) -> Said {
        let mut out = Outputs::new();
        // Without a directory of its own there is nothing to settle: the orchestrator hears that it is closed now.
        if !e.orchestrator.is_empty() && !e.own_directory {
            out = out.send_to(
                root(&e.orchestrator),
                RecordChildClosed {
                    child: e.name.clone(),
                },
            );
        }
        for sender in &e.senders {
            out = out.send_to(
                root(sender),
                news(
                    &e.name,
                    "was closed before it took your message",
                    "write it again to another worker",
                    &format!("left:{}:{sender}:{}", e.name, at(ctx)),
                ),
            );
        }
        Ok(out)
    }

    fn message_turned_down(&self, e: &MessageTurnedDown, ctx: &PolicyContext) -> Said {
        if e.sender.is_empty() {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(
            root(&e.sender),
            news(
                &e.name,
                &format!("did not take your message {} ({:?})", e.id, e.why),
                "write it again later",
                &format!("turned-down:{}:{}", e.id, at(ctx)),
            ),
        ))
    }

    fn close_failed(&self, e: &CloseFailed, ctx: &PolicyContext) -> Said {
        if e.caller.person || e.caller.worker.is_empty() {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(
            root(&e.caller.worker),
            news(
                &e.name,
                &format!("is not closed: {} are still open", e.children.join(", ")),
                "close them first, or close with them",
                &format!("close-failed:{}:{}", e.name, at(ctx)),
            ),
        ))
    }

    fn close_delayed(&self, e: &CloseDelayed, ctx: &PolicyContext) -> Said {
        // Told the first time only, and to a worker: the person reads the list.
        if !e.first || e.caller.person || e.caller.worker.is_empty() {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(
            root(&e.caller.worker),
            news(
                &e.name,
                "is not closed yet: its run does not end",
                "ask again in a while",
                &format!("close-delayed:{}:{}", e.name, at(ctx)),
            ),
        ))
    }

    /// What another worker refuses comes back to the one that asked: a child that was not opened, a message that was not taken, a close
    /// that was refused.
    fn refused(
        &self,
        command: FamilyCommand,
        refusal: FamilyRefusal,
        r: &Refused,
    ) -> Result<Option<FamilyCompensation>, Bug> {
        Ok(match command {
            FamilyCommand::OpenWorker(c) => Some(
                RecordChildNotOpened {
                    child: c.name,
                    why: format!("{refusal:?}"),
                }
                .into(),
            ),
            FamilyCommand::SendToWorker(c) => Some(
                news(
                    &c.name,
                    &format!("did not take your message {} ({refusal:?})", c.message.id),
                    "see whom you can write to",
                    &format!("not-taken:{}", c.message.id),
                )
                .into(),
            ),
            FamilyCommand::CloseWorker(c) => Some(
                news(
                    &c.name,
                    &format!("was not closed ({refusal:?})"),
                    "see its state",
                    &format!(
                        "not-closed:{}:{}",
                        c.name,
                        r.trigger().sequence.map_or(0, |s| s.sequence)
                    ),
                )
                .into(),
            ),
        })
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}

fn detail(detail: &str) -> String {
    if detail.is_empty() {
        String::new()
    } else {
        format!(" ({detail})")
    }
}
