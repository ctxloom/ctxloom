//! What the acceptance tests read and plant of the daemon's ONE store
//! (T14), built with `test-support` only (slice 4 U6): `ctxloom test
//! record` prints every stream it holds, and `ctxloom test seed-rehosts`
//! plants a child's past re-hosts, each with its recorded instant.

use angzarr_embedded::v1::{event_page, CommandBook, Cover, FactOrigin, ReferenceBook};
use angzarr_embedded::{
    CommandBookExt, EventStore, Kernel, ListStreams, Payload, ReadStore, ReferenceBookExt, Sampled,
    StreamRef, Timestamp,
};
use ports::{Clock, CommandIds};
use serde_json::{json, Value};
use sessions::{SessionEvent, SESSION_DOMAIN};
use system::System;

use crate::store_tests::Harness;
use crate::TestError;

fn record_error(detail: impl ToString) -> TestError {
    TestError::Seed {
        detail: detail.to_string(),
    }
}

/// A stream's root as UUID text.
fn root_text(cover: &Cover) -> String {
    cover
        .root
        .as_ref()
        .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

/// An event of a frozen shape the carry wrote (`ctxloom.sessions.v0.*`) as the current type of the
/// same bytes, so the record shows what the store holds: the payload and its fields as held, with
/// no upcaster's defaults. The record shows payloads as held, so a v0 payload is decoded by its
/// same-bytes current type and not upcast.
fn as_current(any: &angzarr_embedded::Any) -> angzarr_embedded::Any {
    let name = any
        .type_url
        .rsplit_once('/')
        .map_or(any.type_url.as_str(), |(_, name)| name);
    match store_carry::retyped()
        .into_iter()
        .find(|(_, frozen)| *frozen == name)
    {
        Some((current, _)) => angzarr_embedded::Any {
            type_url: format!("type.googleapis.com/{current}"),
            value: any.value.clone(),
        },
        None => any.clone(),
    }
}

/// One event as the record prints it: its type, its payload's bytes (hex:
/// two events alike are one fact recorded twice), and what the record's
/// readers ask of it (a session removal's harp and steps among them).
fn row(any: &angzarr_embedded::Any) -> Value {
    let kind = any.type_url.rsplit('.').next().unwrap_or_default();
    let hex = hex::encode(&any.value);
    let mut row = json!({"type": kind, "payload": hex});
    let read = as_current(any);
    if let Ok(event) = SessionEvent::from_any(&read) {
        match event {
            SessionEvent::SessionMinted(minted) => {
                row["harp"] = minted.harp.into();
                row["workspace"] = minted.workspace.into();
            }
            SessionEvent::IncarnationOwed(owed) => {
                row["incarnation"] = owed.incarnation.into();
                row["reason"] = owed.reason.into();
            }
            SessionEvent::IncarnationEnded(ended) => {
                row["incarnation"] = ended.incarnation.into();
                row["cause"] = ended.cause.into();
            }
            SessionEvent::WatchOpened(opened) => {
                row["watcher"] = opened.watcher.into();
            }
            SessionEvent::WatchClosed(closed) => {
                row["watcher"] = closed.watcher.into();
                row["cause"] = closed.cause.into();
            }
            SessionEvent::MessageSent(sent) => {
                row["message_id"] = sent.message_id.into();
                row["text"] = sent.text.into();
            }
            // The session's removal (O2, step 10b U9), on its own stream.
            SessionEvent::SessionRemovalIntended(intended) => {
                row["request_id"] = intended.request_id.into();
                row["harp"] = intended.harp.into();
                row["steps"] = intended.steps.into();
            }
            SessionEvent::RemovalStepDone(done) => {
                row["request_id"] = done.request_id.into();
                row["step"] = done.step.into();
            }
            _ => {}
        }
    } else if let Ok(event) = runs::RunEvent::from_any(any) {
        match event {
            runs::RunEvent::RunEnqueued(enqueued) => {
                row["session"] = enqueued.session.into();
                row["incarnation"] = enqueued.incarnation.into();
                if let Some(grant) = enqueued.grant {
                    row["grant"] = json!({
                        "mcp_servers": grant.mcp_servers,
                        "permissions": grant.permissions,
                        "withheld_servers": grant
                            .withheld_servers
                            .iter()
                            .map(|w| json!({"server": w.server, "variable": w.variable}))
                            .collect::<Vec<_>>(),
                    });
                }
                if let Some(spec) = enqueued.spec {
                    row["spec"] = spec_row(&spec);
                }
            }
            runs::RunEvent::TurnCompletedRecorded(completed) => {
                row["answer"] = completed.answer.into();
            }
            runs::RunEvent::RunEnded(ended) => {
                row["cause"] = format!("{:?}", ended.cause).into();
                row["detail"] = ended.detail.into();
            }
            runs::RunEvent::LeaseTaken(taken) => {
                row["holder"] = taken.holder.into();
                row["ttl_seconds"] = taken.ttl_seconds.into();
            }
            runs::RunEvent::TurnFailedRecorded(failed) => {
                row["class"] = format!("{:?}", failed.class).into();
            }
            runs::RunEvent::RunnerStartedRecorded(started) => {
                row["workspace"] = started.workspace.into();
            }
            _ => {}
        }
    } else if let Ok(user_settings::UserSettingsEvent::SettingsObserved(observed)) =
        user_settings::UserSettingsEvent::from_any(any)
    {
        // The user's settings (P3): which file, where, and how many of its
        // values were sealed; never the text (its secrets are sealed in it).
        row["kind"] = match observed.kind {
            user_settings::SettingsKind::ClaudeSettings => "CLAUDE_SETTINGS",
            user_settings::SettingsKind::OpencodeConfig => "OPENCODE_CONFIG",
            user_settings::SettingsKind::OpencodeModel => "OPENCODE_MODEL",
        }
        .into();
        row["path"] = observed.path.into();
        row["present"] = observed.present.into();
        row["content_id"] = observed.content_id.into();
        row["sealed"] = observed.sealed.len().into();
    }
    row
}

/// A launch spec as the record prints it: its settings and context in full,
/// its environment by NAME (a value is sealed and never printed).
fn spec_row(spec: &runs::LaunchSpec) -> Value {
    let mut row = json!({
        "model": spec.model,
        "effort": spec.effort,
        "session_home": spec.session_home,
        "engine_command": spec.engine_command,
        "auth_variables": spec.auth_variables,
        "auth_file": spec.auth_file,
        "env": spec.env.iter().map(|e| json!({"name": e.name})).collect::<Vec<_>>(),
        "context": spec.context,
        "prompt": spec.prompt,
        "git_user": {"name": spec.git_user.name, "email": spec.git_user.email},
        "runtime": spec.runtime,
        "client_program": {
            "name": spec.client_program.name,
            "directory": spec.client_program.directory,
        },
    });
    if let Some(seconds) = spec.approval_timeout_seconds {
        row["approval_timeout_seconds"] = seconds.into();
    }
    if let Some(sequence) = spec.user_settings_sequence {
        row["user_settings_sequence"] = sequence.into();
    }
    row
}

impl Harness<'_> {
    /// Every stream of the one store, as `ctxloom test record` prints it:
    /// `[{domain, root, events: [row]}]`, by domain then root. None where
    /// no store was made.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support `test record` and `test seed-rehosts` read and write the store as the daemon's composition does"
    )]
    pub fn record(&self) -> Result<Value, TestError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(record_error)?;
        runtime.block_on(async {
            let stores = crate::carry::stores(self.fs(), self.home());
            let Some(store) = stores.open_existing().await.map_err(record_error)? else {
                return Ok(Value::Array(Vec::new()));
            };
            let read = async {
                let mut streams = Vec::new();
                for (cover, _head) in store.list_streams(None).await.map_err(record_error)? {
                    let stream = StreamRef::try_from(&cover).map_err(record_error)?;
                    let slice = store.read(stream, 0, None).await.map_err(record_error)?;
                    let events: Vec<Value> = slice
                        .pages
                        .into_iter()
                        .filter_map(|page| match page.body {
                            Some(event_page::Body::Event(any)) => Some(row(&any)),
                            _ => None,
                        })
                        .collect();
                    streams.push(json!({
                        "domain": cover.aggregate,
                        "root": root_text(&cover),
                        "events": events,
                    }));
                }
                Ok::<_, TestError>(Value::Array(streams))
            };
            let read = read.await;
            let closed = store.close().await.map_err(record_error);
            let read = read?;
            closed?;
            Ok(read)
        })
    }

    /// Plant `count` past re-hosts of the session `harp` (its session
    /// stream found by its mint), each its incarnation ended `orphaned` and
    /// its next owed `rehost`, recorded over the last few minutes, then the
    /// last one's lost too: a child re-hosted `count` times in the last
    /// hour, whose host was lost again.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support `test record` and `test seed-rehosts` read and write the store as the daemon's composition does"
    )]
    pub fn seed_rehosts(&self, harp: &str, count: u32) -> Result<(), TestError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(record_error)?;
        runtime.block_on(async {
            let stores = crate::carry::stores(self.fs(), self.home());
            let store = stores.open().await.map_err(record_error)?;
            let planted = plant_rehosts(&store, harp, count).await;
            let closed = store.close().await.map_err(record_error);
            planted?;
            closed?;
            Ok(())
        })
    }
}

impl Harness<'_> {
    /// End the first run a seed planted for the session `harp`, as its
    /// frontend's exit would, after binding `native_id` (when given) as its
    /// engine's session: the run records its exit (keyed, so a second
    /// end is a duplicate) and the daemon's own policies tell the session.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support `test end-run` writes the store as the daemon's composition does"
    )]
    pub fn end_run(&self, harp: &str, native_id: Option<&str>) -> Result<(), TestError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(record_error)?;
        runtime.block_on(async {
            let stores = crate::carry::stores(self.fs(), self.home());
            let store = stores.open().await.map_err(record_error)?;
            let ended = async {
                let (cover, _) = session_named(&store, harp).await?;
                let session = root_text(&cover);
                if let Some(native_id) = native_id {
                    let bind = sessions::BindEngineSession {
                        native_id: native_id.to_string(),
                        transcript_path: String::new(),
                        engine_version: None,
                    };
                    let sampled = Sampled {
                        now: System.now(),
                        command_id: System.command_id(),
                    };
                    crate::seed::write_book(
                        &store,
                        &sessions_application::registry(),
                        run_ports::Book::Fact(sessions::bind_book(cover.clone(), &bind)),
                        &sampled,
                    )
                    .await?;
                }
                let run_cover = Cover {
                    aggregate: runs::RUN_DOMAIN.to_string(),
                    root: Some(runs::run_root(&session, 1)),
                    edition: None,
                };
                let book = crate::seed::exit_book(&run_cover, &session)?;
                crate::seed::write_run_books(
                    &store,
                    vec![run_ports::Book::Fact(book)],
                    System.now(),
                )
                .await
            }
            .await;
            let closed = store.close().await.map_err(record_error);
            ended?;
            closed
        })
    }
}

/// The session stream whose mint named `harp`, and its incarnation now.
async fn session_named<S: EventStore + ListStreams>(
    store: &S,
    harp: &str,
) -> Result<(Cover, u32), TestError> {
    for (cover, _head) in store
        .list_streams(Some(SESSION_DOMAIN))
        .await
        .map_err(record_error)?
    {
        if cover.aggregate != SESSION_DOMAIN {
            continue;
        }
        let stream = StreamRef::try_from(&cover).map_err(record_error)?;
        let slice = store.read(stream, 0, None).await.map_err(record_error)?;
        let mut named = false;
        let mut incarnation = 0;
        for page in slice.pages {
            let Some(event_page::Body::Event(any)) = page.body else {
                continue;
            };
            match SessionEvent::from_any(&any) {
                Ok(SessionEvent::SessionMinted(minted)) => named = minted.harp == harp,
                Ok(SessionEvent::IncarnationOwed(owed)) => incarnation = owed.incarnation,
                _ => {}
            }
        }
        if named {
            return Ok((cover, incarnation));
        }
    }
    Err(record_error(format!("no session {harp}")))
}

#[expect(
    clippy::disallowed_methods,
    reason = "the daemon crate's test-support `test record` and `test seed-rehosts` read and write the store as the daemon's composition does"
)]
async fn plant_rehosts<S>(store: &S, harp: &str, count: u32) -> Result<(), TestError>
where
    S: angzarr_embedded::Store
        + ReadStore
        + ListStreams
        + angzarr_embedded::Processed
        + Send
        + Sync,
{
    let (cover, from) = session_named(store, harp).await?;
    let session = root_text(&cover);
    let registry = sessions_application::registry();
    let now = System.now();
    let sampled = |seconds_ago: i64| Sampled {
        now: Timestamp {
            seconds: now.seconds - seconds_ago,
            nanos: 0,
        },
        command_id: System.command_id(),
    };
    let fail = |failure: angzarr_embedded::Failure<std::convert::Infallible>| {
        record_error(format!("{failure:?}"))
    };
    let ended = |seconds_ago: i64, incarnation: u32| {
        let book = ReferenceBook::fact(
            cover.clone(),
            angzarr_embedded::Any::from_msg(&angzarr_embedded::markup::DomainMessage::to_wire(
                &sessions::RecordIncarnationEnded {
                    incarnation,
                    cause: "orphaned".to_string(),
                    unfinished: Vec::new(),
                    unfinished_messages: Vec::new(),
                },
            ))
            .expect("a fact encodes"),
            FactOrigin {
                external_id: format!("incarnation-ended:{session}:{incarnation}"),
                description: String::new(),
            },
        );
        let registry = &registry;
        let sampled = sampled(seconds_ago);
        async move {
            Kernel::new(registry)
                .record_any(store, book, &sampled)
                .await
                .map(drop)
                .map_err(fail)
        }
    };
    let rehost = |seconds_ago: i64| {
        let book = CommandBook::command(
            cover.clone(),
            sessions::SessionCommand::from(sessions::RehostSession {
                cause: String::new(),
                runtime: String::new(),
            })
            .to_any(),
        );
        let registry = &registry;
        let sampled = sampled(seconds_ago);
        async move {
            Kernel::new(registry)
                .handle_any(store, book, &sampled)
                .await
                .map(drop)
                .map_err(fail)
        }
    };
    for n in 0..count {
        // Spread over the minutes before now, oldest first.
        let ago = i64::from(count - n) * 2;
        ended(ago + 1, from + n).await?;
        rehost(ago).await?;
    }
    ended(0, from + count).await
}
