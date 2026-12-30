//! The keeper of the person's calls on the workers of the new core: each call is a command of the page's `worker`, from the person. Its
//! answer is the aggregate's, whole: what it recorded, or why it refused with a stable code and what to do. A call repeated under the same
//! id is the same command, and gets the same answer.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Answer, Timestamp};
use futures::future::BoxFuture;
use harp_core::{name_for, HashSize, NameOptions};
use session_app::{Making, Refused};
use words_v2::domain::{Kind, Message, Urgency};
use worker_ports::{CallId, WorkerCall, WorkerDone, WorkerFailure, WorkerKeeper, WorkerRefusal};
use worker_v2::domain::{
    Caller, ClearWorkerRefuses, CloseWorkerRefuses, OpenWorkerRefuses, ResumeWorkerRefuses,
    SendToWorkerRefuses, SetStoreAsideRefuses, StopWorkerRefuses, WorkerClient, WorkerEvent,
    WorkerRoot,
};

use crate::new_core::Shop;

/// How long a command of the person's door is waited for.
const LIMIT: Duration = Duration::from_secs(30);

/// How long a worker that is stopped has to take it. [inferred] The setting `stop.wait` has ten seconds; the door reads no setting.
const STOP_WITHIN: Duration = Duration::from_secs(10);

/// How many names are tried for one call, each after a name that was taken.
const NAMES: u32 = 50;

pub(crate) struct Keeper {
    pub(crate) app: Arc<Shop>,
    pub(crate) making: Arc<dyn Making>,
}

fn root(name: &str) -> WorkerRoot {
    WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(name)))
}

fn command(call: &CallId, what: &str) -> Uuid {
    Uuid::from_bytes(worker_rules::call_command(call.as_str(), what))
}

fn now() -> Timestamp {
    let since = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    Timestamp::UNIX_EPOCH
        .checked_add(since)
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

fn unavailable(why: impl std::fmt::Display) -> WorkerFailure {
    WorkerFailure::Unavailable {
        why: why.to_string(),
    }
}

fn refusal(code: &str, advice: &str, worker: &str, names: Vec<String>) -> WorkerFailure {
    WorkerFailure::Refused(WorkerRefusal {
        code: code.to_owned(),
        advice: advice.to_owned(),
        worker: worker.to_owned(),
        names,
    })
}

/// What a refusal of the aggregate is called, and what to do about it. [inferred] The words.
fn refused_open(r: &OpenWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        OpenWorkerRefuses::NameTaken(_) => refusal(
            "name-taken",
            "ask again: the name is made anew",
            worker,
            vec![],
        ),
        OpenWorkerRefuses::BadName(_) => refusal(
            "bad-name",
            "a name is letters, digits and dashes",
            worker,
            vec![],
        ),
        OpenWorkerRefuses::NoSuchRole(_) => refusal(
            "no-such-role",
            "choose a role that is: ctxloom role list",
            worker,
            vec![],
        ),
    }
}

fn refused_send(r: &SendToWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        SendToWorkerRefuses::IsClosed(_) => refusal(
            "is-closed",
            "it is closed for good: open a new worker",
            worker,
            vec![],
        ),
        SendToWorkerRefuses::IsClosing(_) => refusal(
            "is-closing",
            "it is being closed: write to it when it is open again, or not at all",
            worker,
            vec![],
        ),
        SendToWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
    }
}

fn refused_stop(r: &StopWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        StopWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        StopWorkerRefuses::NotYourChild(_) => refusal(
            "not-your-child",
            "only its orchestrator or the person stops it",
            worker,
            vec![],
        ),
        StopWorkerRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed for good", worker, vec![])
        }
    }
}

fn refused_resume(r: &ResumeWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        ResumeWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        ResumeWorkerRefuses::StoreIsDamaged(_) => refusal(
            "store-is-damaged",
            "its record cannot be read: move it aside with ctxloom worker set-aside-record",
            worker,
            vec![],
        ),
        ResumeWorkerRefuses::IsClosed(_) => refusal(
            "is-closed",
            "it is closed for good: open a new worker",
            worker,
            vec![],
        ),
        ResumeWorkerRefuses::IsClosing(_) => {
            refusal("is-closing", "it is being closed", worker, vec![])
        }
    }
}

fn refused_clear(r: &ClearWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        ClearWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        ClearWorkerRefuses::NotYourChild(_) => refusal(
            "not-your-child",
            "only its orchestrator or the person clears it",
            worker,
            vec![],
        ),
        ClearWorkerRefuses::NotClearable(_) => refusal(
            "not-clearable",
            "it has no session that can be cleared now: resume it first, or let its clear finish",
            worker,
            vec![],
        ),
        ClearWorkerRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed for good", worker, vec![])
        }
    }
}

fn refused_aside(r: &SetStoreAsideRefuses, worker: &str) -> WorkerFailure {
    match r {
        SetStoreAsideRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
        SetStoreAsideRefuses::StoreIsNotDamaged(_) => refusal(
            "store-is-not-damaged",
            "nothing is moved: its record can be read",
            worker,
            vec![],
        ),
        SetStoreAsideRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed for good", worker, vec![])
        }
    }
}

fn refused_close(r: &CloseWorkerRefuses, worker: &str) -> WorkerFailure {
    match r {
        CloseWorkerRefuses::NotYourChild(_) => refusal(
            "not-your-child",
            "only its orchestrator or the person closes it",
            worker,
            vec![],
        ),
        CloseWorkerRefuses::OpenChildren(c) => refusal(
            "open-children",
            "close them first, or close with them: --with-children",
            worker,
            c.names
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
        ),
        CloseWorkerRefuses::IsClosed(_) => {
            refusal("is-closed", "it is closed already", worker, vec![])
        }
        CloseWorkerRefuses::NoSuchWorker(_) => refusal(
            "no-such-worker",
            "there is no worker of that name: ctxloom worker list",
            worker,
            vec![],
        ),
    }
}

/// The names of what was recorded, each the name of its event.
fn recorded(events: &[WorkerEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            format!("{e:?}")
                .split(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn done(worker: &str, events: &[WorkerEvent]) -> Result<WorkerDone, WorkerFailure> {
    Ok(WorkerDone {
        worker: worker.to_owned(),
        recorded: recorded(events),
    })
}

fn urgency(way: &str) -> Urgency {
    match way {
        "steer" => Urgency::Steer,
        "urgent" => Urgency::Urgent,
        "interrupt" => Urgency::Interrupt,
        _ => Urgency::Wake,
    }
}

impl Keeper {
    fn client(&self) -> WorkerClient {
        WorkerClient::new(Arc::clone(&self.app))
    }

    /// Whether the role is one that a start would admit now, judged as the start-maker judges it, at the door.
    async fn role_exists(
        &self,
        role: &str,
        directory: &str,
        name: &str,
    ) -> Result<(), WorkerFailure> {
        let making = Arc::clone(&self.making);
        let wanted = crate::new_core::wanted_of(name, role, directory);
        let read = tokio::task::spawn_blocking(move || making.admit(&wanted))
            .await
            .map_err(unavailable)?;
        match read {
            Ok(_) => Ok(()),
            Err(Refused::Role { roles, .. }) if !roles.is_empty() => Err(refusal(
                "no-such-role",
                "choose a role that is: ctxloom role list",
                role,
                roles,
            )),
            // A role that is refused for another reason is judged by the start, and told with it: the worker is opened all the same.
            Err(_) => Ok(()),
        }
    }

    /// Whether a worker of this name has events.
    async fn has_stream(&self, name: &str) -> bool {
        let cover = angzarr_embedded::v1::Cover {
            aggregate: "worker".to_owned(),
            root: Some(Uuid::from_bytes(worker_rules::worker_root(name))),
            edition: None,
        };
        self.app
            .events(&cover)
            .await
            .map(|pages| !pages.is_empty())
            .unwrap_or(false)
    }

    async fn open(
        &self,
        call: &CallId,
        role: &str,
        title: &str,
        directory: &str,
        may_miss: bool,
    ) -> Result<WorkerDone, WorkerFailure> {
        let mut judged = false;
        for attempt in 0..NAMES {
            let input = if attempt == 0 {
                call.as_str().to_owned()
            } else {
                format!("{}#{attempt}", call.as_str())
            };
            let name = name_for(
                input.as_bytes(),
                &NameOptions::default(),
                HashSize::Bits64,
                |_| false,
            )
            .map_err(unavailable)?;
            // A name that has a stream may be this call's own, opened before: the command is sent, and the worker answers (a repeat is
            // the same answer). The role is judged only for a name that is new, once.
            if !judged && !self.has_stream(&name).await {
                self.role_exists(role, directory, &name).await?;
                judged = true;
            }
            let answer = self
                .client()
                .open_worker(root(&name))
                .name(name.clone())
                .kind(Kind::Own)
                .role(role.to_owned())
                .orchestrator(String::new())
                .orchestrator_in_container(false)
                .project(directory.to_owned())
                .title(title.to_owned())
                .message(Message {
                    id: String::new(),
                    text: String::new(),
                    urgency: Urgency::Wake,
                    from: String::new(),
                    accepted: Timestamp::UNIX_EPOCH,
                    may_wake: false,
                })
                .has_message(false)
                // A person's own worker works where she is: no worktree.
                .directory(directory.to_owned())
                .commit(String::new())
                .may_miss(may_miss)
                .role_exists(true)
                .send(command(call, &format!("open/{attempt}")), LIMIT)
                .await
                .map_err(unavailable)?;
            match answer {
                Answer::Accepted(a) => return done(&name, &a.events().map_err(unavailable)?),
                Answer::Refused(OpenWorkerRefuses::NameTaken(_)) => {}
                Answer::Refused(other) => return Err(refused_open(&other, &name)),
            }
        }
        Err(refusal(
            "name-taken",
            "ask again: no free name was found",
            "",
            vec![],
        ))
    }

    /// The person writes to a worker.
    async fn send(
        &self,
        call: &CallId,
        worker: String,
        text: String,
        way: &str,
    ) -> Result<WorkerDone, WorkerFailure> {
        let message = Message {
            id: call.as_str().to_owned(),
            text,
            urgency: urgency(way),
            from: worker_v2::default_worker::PERSON.to_owned(),
            accepted: now(),
            may_wake: true,
        };
        match self
            .client()
            .send_to_worker(root(&worker))
            .message(message)
            .name(worker.clone())
            .send(command(call, "send"), LIMIT)
            .await
            .map_err(unavailable)?
        {
            Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
            Answer::Refused(r) => Err(refused_send(&r, &worker)),
        }
    }

    async fn run(&self, call: CallId, what: WorkerCall) -> Result<WorkerDone, WorkerFailure> {
        let person = Caller {
            person: true,
            worker: String::new(),
        };
        match what {
            WorkerCall::Open {
                role,
                title,
                directory,
                may_miss,
            } => {
                self.open(
                    &call,
                    &role,
                    &title,
                    &directory.display().to_string(),
                    may_miss,
                )
                .await
            }
            WorkerCall::Resume { worker, may_miss } => {
                match self
                    .client()
                    .resume_worker(root(&worker))
                    .may_miss(may_miss)
                    .send(command(&call, "resume"), LIMIT)
                    .await
                    .map_err(unavailable)?
                {
                    Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
                    Answer::Refused(r) => Err(refused_resume(&r, &worker)),
                }
            }
            WorkerCall::Send { worker, text, way } => self.send(&call, worker, text, &way).await,
            WorkerCall::Stop { worker } => {
                let until = now().checked_add(STOP_WITHIN).unwrap_or(Timestamp::MAX);
                match self
                    .client()
                    .stop_worker(root(&worker))
                    .caller(person)
                    .until(until)
                    .send(command(&call, "stop"), LIMIT)
                    .await
                    .map_err(unavailable)?
                {
                    Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
                    Answer::Refused(r) => Err(refused_stop(&r, &worker)),
                }
            }
            WorkerCall::Clear { worker } => {
                match self
                    .client()
                    .clear_worker(root(&worker))
                    .caller(person)
                    .send(command(&call, "clear"), LIMIT)
                    .await
                    .map_err(unavailable)?
                {
                    Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
                    Answer::Refused(r) => Err(refused_clear(&r, &worker)),
                }
            }
            WorkerCall::Close {
                worker,
                with_children,
            } => {
                let until = now().checked_add(STOP_WITHIN).unwrap_or(Timestamp::MAX);
                match self
                    .client()
                    .close_worker(root(&worker))
                    .name(worker.clone())
                    .caller(person)
                    .with_children(with_children)
                    .until(until)
                    .send(command(&call, "close"), LIMIT)
                    .await
                    .map_err(unavailable)?
                {
                    Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
                    Answer::Refused(r) => Err(refused_close(&r, &worker)),
                }
            }
            WorkerCall::SetStoreAside { worker } => {
                match self
                    .client()
                    .set_store_aside(root(&worker))
                    .send(command(&call, "aside"), LIMIT)
                    .await
                    .map_err(unavailable)?
                {
                    Answer::Accepted(a) => done(&worker, &a.events().map_err(unavailable)?),
                    Answer::Refused(r) => Err(refused_aside(&r, &worker)),
                }
            }
        }
    }
}

impl WorkerKeeper for Keeper {
    fn call(
        &self,
        call: CallId,
        what: WorkerCall,
    ) -> BoxFuture<'_, Result<WorkerDone, WorkerFailure>> {
        Box::pin(self.run(call, what))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_children_that_stay_open_are_named_without_the_space_that_joined_them() {
        let failure = refused_close(
            &worker_v2::domain::OpenChildren {
                names: "brisk-copper-moth, calm-silver-newt".to_owned(),
            }
            .into(),
            "boss",
        );
        let WorkerFailure::Refused(r) = failure else {
            panic!("a refusal: {failure:?}");
        };
        assert_eq!(r.names, ["brisk-copper-moth", "calm-silver-newt"]);
    }
}
