//! The remote and dependency commands as a driving adapter (S3): arguments
//! in, answers out, no logic. `remote list|show|create|edit|remove|default|
//! discover`, `deps list|pull|check|upgrade|hold` and the `bundle`
//! verbs `push` and `move`.
//!
//! The whole command line is parsed by the program's own command line (one
//! behaviour for help, usage errors and the exit ladder); this crate gives it
//! its [`nouns`] and [`bundle_verbs`] and, given the matches of one, [`run`]s
//! it: the arguments become a request of the application, and its answer is
//! written as text, rendered from the message the daemon served, or as json,
//! that message's `ctxloom.v2` proto3 JSON, whole, its `type` naming it, with
//! what it noticed said on the error stream too.

mod commands;
mod pins;
mod refresh;
mod text;

use cli_support::{Exit, ExitClass};
use daemon_proto::v1;
use std::io::{self, Write};

use clap::ArgMatches;
use cli_support::{flag, one};
use ctxloom_presentation::Speaker;
use daemon_proto::{v2, Lifts, SchemaName};
use deps_application::AppError;
use serde::Serialize;

pub use commands::{bundle_verbs, is_bundle_verb, nouns};

pub use cli_support::{Call, Failure};

/// The deps reads the daemon answers (step 10a U2; D10: the CLI is the
/// request and the render): one method per read this CLI asks (the rows of
/// `daemon_proto::library_reads!` it serves, D12), each answering the
/// read's message and the notices it said, or why it was not answered. A
/// read's target is the parent the daemon names this command's project by
/// (`users/me` outside one) followed by `under`.
pub trait Served {
    served_reads!(served_read);

    /// `MoveBundle`: a local `bundle move` into another project, the
    /// daemon's one Move (step 10b U9), its answer with the notices inside
    /// it.
    fn move_bundle(
        &self,
        under: &str,
        request: v1::MoveBundleRequest,
    ) -> Result<v1::MoveBundleResponse, Failure>;

    served_writes!(served_write);
}

/// The writes this CLI asks the daemon (step 10c U4), in the shape of
/// `daemon_proto::library_writes!`'s rows, handed to `$each`.
#[macro_export]
macro_rules! served_writes {
    ($each:ident) => {
        $each! {
            create_remote (CreateRemote) CreateRemoteRequest => CreateRemoteResponse,
            update_remote (UpdateRemote) UpdateRemoteRequest => UpdateRemoteResponse,
            delete_remote (DeleteRemote) DeleteRemoteRequest => DeleteRemoteResponse,
            set_default_remote (SetDefaultRemote) SetDefaultRemoteRequest => SetDefaultRemoteResponse,
            hold_dependency (HoldDependency) HoldDependencyRequest => HoldDependencyResponse,
            release_dependency (ReleaseDependency) ReleaseDependencyRequest => ReleaseDependencyResponse,
            pull_dependencies (PullDependencies) PullDependenciesRequest => PullDependenciesResponse,
            upgrade_dependencies (UpgradeDependencies) UpgradeDependenciesRequest => UpgradeDependenciesResponse,
            check_dependencies (CheckDependencies) CheckDependenciesRequest => CheckDependenciesResponse,
            discover_remotes (DiscoverRemotes) DiscoverRemotesRequest => DiscoverRemotesResponse,
            push_bundle (PushBundle) PushBundleRequest => PushBundleResponse,
        }
    };
}

/// [`Served`]'s writes, from [`served_writes!`]: each the request, under
/// the parent the daemon names this command's project by followed by
/// `under`.
macro_rules! served_write {
    ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
        $(
            #[doc = concat!("`", stringify!($rpc), "` (step 10c U4).")]
            fn $method(
                &self,
                under: &str,
                request: v1::$request,
            ) -> Result<v1::$response, Failure>;
        )*
    };
}
use served_write;

/// The reads this CLI asks the daemon, in the shape of
/// `daemon_proto::library_reads!`'s rows, handed to `$each` (the trait's,
/// the wiring's and the tests' implementations of [`Served`]).
#[macro_export]
macro_rules! served_reads {
    ($each:ident) => {
        $each! {
            list_remotes (ListRemotes) ListRemotesRequest.parent => ListRemotesResponse,
            browse_remote (BrowseRemote) BrowseRemoteRequest.name => BrowseRemoteResponse,
            list_dependencies (ListDependencies) ListDependenciesRequest.parent => ListDependenciesResponse,
        }
    };
}

/// [`Served`]'s methods, from [`served_reads!`].
macro_rules! served_read {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            #[doc = concat!("`", stringify!($rpc), "`.")]
            fn $method(
                &self,
                under: &str,
                request: v1::$request,
            ) -> Result<(v1::$response, Vec<v1::Notice>), Failure>;
        )*
    };
}
use served_read;

/// An application error as the failure it ends the command in.
/// A full resource name that is not taken, as the refusal it ends the
/// command in (`library_api::NameRefused`).
fn refused(error: library_api::NameRefused) -> Failure {
    Failure::new(error, Exit::REFUSED)
}

trait IntoFailure {
    fn into_failure(self) -> Failure;
}

impl IntoFailure for AppError {
    fn into_failure(self) -> Failure {
        let exit = self.exit();
        Failure::new(self, exit)
    }
}

struct Context<'a> {
    served: &'a dyn Served,
    /// The global flags a served write is planned under (E1).
    globals: Option<v1::Globals>,
    speaker: &'a Speaker<'a>,
}

/// Run `noun` (given the matches of the whole line); `served` is the daemon's
/// reads and writes
/// (a pull and its project refresh the daemon's: step 10c U4), each write
/// planned under `globals`.
#[allow(clippy::too_many_arguments)]
pub fn run<G>(
    (served, globals): (&dyn Served, Option<v1::Globals>),
    noun: &str,
    call: &Call<'_, G>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let cx = Context {
        served,
        globals,
        speaker,
    };
    let (_, sub) = call
        .matches
        .subcommand()
        .filter(|(name, _)| *name == noun)
        .ok_or_else(|| AppError::DefaultNeedsName.into_failure())?;
    let (verb, args) = match sub.subcommand() {
        Some((name, matches)) => (name, matches),
        None => ("", sub),
    };
    match noun {
        "remote" => remote(&cx, verb, args, out, err),
        "deps" => dependencies(&cx, verb, args, out, err),
        _ => bundle(&cx, verb, args, out, err),
    }
}

/// The message the daemon served, as the `ctxloom.v2` message `V` a document
/// carries: the same fields, whole, its enum values by `ctxloom.v2`'s names.
fn as_v2<V: Lifts>(served: &V::V1) -> Result<V, Failure>
where
    V::V1: Clone,
{
    V::from_v1(served.clone()).map_err(|e| {
        AppError::Output {
            detail: e.to_string(),
        }
        .into_failure()
    })
}

/// A served read's answer (step 10a U2, D10): the notices the read said,
/// said; then why it was not answered, or its message as json, or its
/// text, rendered from the message alone.
fn served<V>(
    cx: &Context<'_>,
    read: Result<(V::V1, Vec<v1::Notice>), Failure>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    text: impl FnOnce(&mut dyn Write, &V::V1) -> io::Result<()>,
) -> Result<(), Failure>
where
    V: Lifts + SchemaName + Serialize,
    V::V1: Clone,
{
    let (message, notices) = read?;
    let said: Vec<_> = library_api::reads::said_all(&notices);
    cx.speaker.notices(&said, err);
    cx.speaker
        .answer(out, &as_v2::<V>(&message)?, |out| text(out, &message))
        .map_err(output)
}

/// A served write's answer (step 10c U4, D10): the notices it said, said;
/// then its message as json, whole, or its text, rendered from the message
/// alone.
fn written<V>(
    cx: &Context<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
    (notices, message): (&[v1::Notice], &V::V1),
    text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<(), Failure>
where
    V: Lifts + SchemaName + Serialize,
    V::V1: Clone,
{
    let said: Vec<_> = library_api::reads::said_all(notices);
    cx.speaker.notices(&said, err);
    cx.speaker
        .answer(out, &as_v2::<V>(message)?, text)
        .map_err(output)
}

/// [`written`] for a command that failed with its answer in hand: one
/// document holding the message and the failure.
fn written_failed<V>(
    cx: &Context<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
    (notices, message): (&[v1::Notice], &V::V1),
    failure: &Failure,
    text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<(), Failure>
where
    V: Lifts + SchemaName + Serialize,
    V::V1: Clone,
{
    let said: Vec<_> = library_api::reads::said_all(notices);
    cx.speaker.notices(&said, err);
    cx.speaker
        .answer_failed((out, err), &as_v2::<V>(message)?, failure, text)
        .map_err(output)
}

/// An answer that could not be written.
fn output(e: io::Error) -> Failure {
    AppError::Output {
        detail: e.to_string(),
    }
    .into_failure()
}

fn text_arg(matches: &ArgMatches, name: &str) -> String {
    one(matches, name).unwrap_or_default()
}

fn remote(
    cx: &Context<'_>,
    verb: &str,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    match verb {
        "" | "list" => {
            // The daemon's read (step 10a U2), its text from the message.
            let read = cx
                .served
                .list_remotes("", v1::ListRemotesRequest::default());
            served::<v2::ListRemotesResponse>(cx, read, out, err, text::remote_list)?;
        }
        "show" => {
            // The daemon's BrowseRemote (step 10a U2, owner ruling
            // 2026-11-17), its text from the message.
            let under = library_api::names::named_target("remotes", &text_arg(args, "remote"))
                .map_err(refused)?;
            let read = cx
                .served
                .browse_remote(&under, v1::BrowseRemoteRequest::default());
            served::<v2::BrowseRemoteResponse>(cx, read, out, err, text::remote_show)?;
        }
        "create" => remote_create(cx, args, (out, err))?,
        "edit" => remote_edit(cx, args, (out, err))?,
        "remove" => return remote_remove(cx, args, (out, err)),
        "default" => remote_default(cx, args, (out, err))?,
        _ => discover(cx, args, out, err)?,
    }
    Ok(Exit::OK)
}

/// `remote create`: the daemon's write (step 10c U4), `remotes.yaml`.
fn remote_create(
    cx: &Context<'_>,
    args: &ArgMatches,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    // The daemon's write (step 10c U4): `remotes.yaml`, one file.
    let forge = text_arg(args, "forge");
    let request = v1::CreateRemoteRequest {
        remote_id: text_arg(args, "name"),
        remote: Some(v1::Remote {
            url: text_arg(args, "url"),
            forge,
            ..Default::default()
        }),
        caller: v1::Caller::of(cx.globals.clone(), None),
        ..v1::CreateRemoteRequest::default()
    };
    let answered = cx.served.create_remote("", request)?;
    let remote = answered.remote.clone().unwrap_or_default();
    written::<v2::CreateRemoteResponse>(cx, (out, err), (&answered.notices, &answered), |out| {
        writeln!(
            out,
            "Added remote '{}' \u{2192} {}",
            text::id_in(&remote.name, "remotes"),
            remote.url
        )
    })?;
    Ok(())
}

/// `remote edit`: the daemon's write, its text drawn from the listing
/// before it and the answer after.
fn remote_edit(
    cx: &Context<'_>,
    args: &ArgMatches,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    let asked = text_arg(args, "remote");
    // What it was, for the text: the daemon's listing.
    let (listed, _) = cx
        .served
        .list_remotes("", v1::ListRemotesRequest::default())?;
    let before = listed
        .remotes
        .iter()
        .find(|remote| text::id_in(&remote.name, "remotes") == asked);
    // The mask names each flag given, an empty one too (`--forge
    // ""` clears the forge).
    let given: Vec<String> = ["name", "url", "forge"]
        .into_iter()
        .filter(|field| one(args, field).is_some())
        .map(str::to_string)
        .collect();
    let request = v1::UpdateRemoteRequest {
        remote: Some(v1::Remote {
            url: one(args, "url").unwrap_or_default(),
            forge: one(args, "forge").unwrap_or_default(),
            ..Default::default()
        }),
        new_remote_id: one(args, "name").unwrap_or_default(),
        update_mask: Some(daemon_proto::google::protobuf::FieldMask { paths: given }),
        caller: v1::Caller::of(cx.globals.clone(), None),
        ..v1::UpdateRemoteRequest::default()
    };
    let under = library_api::names::named_target("remotes", &asked).map_err(refused)?;
    let answered = cx.served.update_remote(&under, request)?;
    written::<v2::UpdateRemoteResponse>(cx, (out, err), (&answered.notices, &answered), |out| {
        text::remote_edit(out, &asked, before, &answered)
    })?;
    Ok(())
}

/// `remote remove`: the daemon's write, previewed without `--yes`.
fn remote_remove(
    cx: &Context<'_>,
    args: &ArgMatches,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<Exit, Failure> {
    let asked = text_arg(args, "remote");
    let request = v1::DeleteRemoteRequest {
        validate_only: !flag(args, "yes"),
        caller: v1::Caller::of(cx.globals.clone(), None),
        ..v1::DeleteRemoteRequest::default()
    };
    let under = library_api::names::named_target("remotes", &asked).map_err(refused)?;
    let answered = cx.served.delete_remote(&under, request)?;
    // Ruling 153: the preview names a remote `--yes` would remove.
    let preview = answered.applied != Some(true);
    if preview {
        cx.speaker.previewed(&answered.apply_command, err);
    }
    written::<v2::DeleteRemoteResponse>(cx, (out, err), (&answered.notices, &answered), |out| {
        text::remote_remove(out, &asked, &answered)
    })?;
    if preview {
        return Ok(Exit::WOULD_CHANGE);
    }
    Ok(Exit::OK)
}

/// `remote default`: the daemon's write; `--unset` names none.
fn remote_default(
    cx: &Context<'_>,
    args: &ArgMatches,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    let name = text_arg(args, "remote");
    let chosen = if flag(args, "unset") {
        None
    } else if name.is_empty() {
        return Err(AppError::DefaultNeedsName.into_failure());
    } else {
        Some(name.as_str())
    };
    let request = v1::SetDefaultRemoteRequest {
        remote: chosen.unwrap_or_default().to_string(),
        caller: v1::Caller::of(cx.globals.clone(), None),
        ..v1::SetDefaultRemoteRequest::default()
    };
    let answered = cx.served.set_default_remote("", request)?;
    written::<v2::SetDefaultRemoteResponse>(
        cx,
        (out, err),
        (&answered.notices, &answered),
        |out| match chosen {
            Some(name) => writeln!(out, "Set default remote to: {name}"),
            None => writeln!(out, "Cleared default remote."),
        },
    )?;
    Ok(())
}

/// `remote discover`: the progress line is the stream's, closed before a
/// warning or an error is said after it.
fn discover(
    cx: &Context<'_>,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let query = args
        .get_many::<String>("query")
        .map(|words| words.cloned().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    let request = v1::DiscoverRemotesRequest {
        query: query.clone(),
        source: text_arg(args, "source"),
        page_size: args
            .get_one::<usize>("limit")
            .map_or(30, |limit| i32::try_from(*limit).unwrap_or(i32::MAX)),
        min_star_count: args
            .get_one::<u64>("stars")
            .map_or(0, |stars| u32::try_from(*stars).unwrap_or(u32::MAX)),
        caller: v1::Caller::of(cx.globals.clone(), None),
        ..v1::DiscoverRemotesRequest::default()
    };
    let _ = write!(err, "Searching repositories...");
    let result = cx.served.discover_remotes("", request);
    let _ = match &result {
        Ok(found) => writeln!(err, " found {}", found.repositories.len()),
        Err(_) => writeln!(err),
    };
    let answered = result?;
    written::<v2::DiscoverRemotesResponse>(cx, (out, err), (&answered.notices, &answered), |out| {
        text::discovered(out, &answered, &query)
    })
}

fn dependencies(
    cx: &Context<'_>,
    verb: &str,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    match verb {
        "" | "list" => {
            // The daemon's read (step 10a U2), its text from the message.
            let read = cx
                .served
                .list_dependencies("", v1::ListDependenciesRequest::default());
            served::<v2::ListDependenciesResponse>(cx, read, out, err, text::deps_list)?;
        }
        "pull" => {
            // The daemon's sequence (step 10c U4): whole trees, then the lock.
            let _ = writeln!(err, "Pulling dependencies...");
            let lock = args.get_one::<bool>("lock").copied().unwrap_or(true);
            let request = v1::PullDependenciesRequest {
                force: flag(args, "reinstall"),
                lock: Some(lock),
                validate_only: !flag(args, "materialize"),
                caller: v1::Caller::of(cx.globals.clone(), None),
                ..v1::PullDependenciesRequest::default()
            };
            let answered = cx.served.pull_dependencies("", request)?;
            if !flag(args, "materialize") {
                cx.speaker.previewed("ctxloom deps pull --materialize", err);
            }
            let text = |out: &mut dyn Write| {
                text::pull(out, &answered, cx.speaker)?;
                answered.skipped_refresh.as_ref().map_or(Ok(()), |skipped| {
                    refresh::text(out, skipped, "ctxloom deps pull --materialize")
                })
            };
            // A pull that failed, or whose consented refresh was refused once
            // it applied (a decline), is the answer and the failure in one
            // document.
            let failed = text::pull_failures(&answered);
            let failure = (!failed.is_empty())
                .then(|| {
                    AppError::PullFailed {
                        count: failed.len() as u64,
                        refs: failed.join(", "),
                    }
                    .into_failure()
                })
                .or_else(|| {
                    answered.refresh_refusal.as_ref().map(|refused| {
                        Failure::new(library_api::reads::reported(refused), Exit::REFUSED)
                    })
                });
            let said = (answered.notices.as_slice(), &answered);
            match failure {
                Some(failure) => {
                    written_failed::<v2::PullDependenciesResponse>(
                        cx,
                        (out, err),
                        said,
                        &failure,
                        text,
                    )?;
                    return Err(failure);
                }
                None => written::<v2::PullDependenciesResponse>(cx, (out, err), said, text)?,
            }
        }
        "check" => return check(cx, args, out, err),
        "upgrade" => {
            let _ = writeln!(err, "Resolving latest commits for pinned dependencies...");
            let reference = args.get_one::<String>("reference");
            let request = v1::UpgradeDependenciesRequest {
                reference: reference.cloned().unwrap_or_default(),
                validate_only: !flag(args, "yes"),
                caller: v1::Caller::of(cx.globals.clone(), None),
                ..v1::UpgradeDependenciesRequest::default()
            };
            let answered = cx.served.upgrade_dependencies("", request)?;
            if !flag(args, "yes") {
                cx.speaker.previewed("ctxloom deps upgrade --yes", err);
            }
            written::<v2::UpgradeDependenciesResponse>(
                cx,
                (out, err),
                (&answered.notices, &answered),
                |out| text::upgrade(out, &answered),
            )?;
            // Ruling 153: a preview with a pin `--yes` would move or drop.
            let moves = !answered.changes.is_empty() || !answered.removed_references.is_empty();
            if moves && answered.applied != Some(true) {
                return Ok(Exit::WOULD_CHANGE);
            }
        }
        _ => hold(cx, args, out, err)?,
    }
    Ok(Exit::OK)
}

/// `deps hold <name> [--undo]`: the daemon's write (HoldDependency or
/// ReleaseDependency), its answer rendered from the message.
fn hold(
    cx: &Context<'_>,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let name = text_arg(args, "name");
    let caller = v1::Caller::of(cx.globals.clone(), None);
    if flag(args, "undo") {
        let released = cx.served.release_dependency(
            "",
            v1::ReleaseDependencyRequest {
                reference: name.clone(),
                caller,
                ..v1::ReleaseDependencyRequest::default()
            },
        )?;
        written::<v2::ReleaseDependencyResponse>(
            cx,
            (out, err),
            (&released.notices, &released),
            |out| text::hold(out, &name, released.dependency.as_ref()),
        )
    } else {
        let held = cx.served.hold_dependency(
            "",
            v1::HoldDependencyRequest {
                reference: name.clone(),
                caller,
                ..v1::HoldDependencyRequest::default()
            },
        )?;
        written::<v2::HoldDependencyResponse>(cx, (out, err), (&held.notices, &held), |out| {
            text::hold(out, &name, held.dependency.as_ref())
        })
    }
}

/// `deps check [reference]`: the daemon's call, git run where this command
/// runs; its warnings are the notices it said.
fn check(
    cx: &Context<'_>,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let reference = text_arg(args, "reference");
    let request = v1::CheckDependenciesRequest {
        reference: reference.clone(),
        caller: v1::Caller::of(cx.globals.clone(), None),
        ..v1::CheckDependenciesRequest::default()
    };
    let answered = cx.served.check_dependencies("", request)?;
    let said = (answered.notices.as_slice(), &answered);
    if !reference.is_empty() {
        written::<v2::CheckDependenciesResponse>(cx, (out, err), said, |out| {
            text::check_reference(out, &answered)
        })?;
        return Ok(Exit::OK);
    }
    if answered.dependency_count > 0 {
        let _ = writeln!(
            err,
            "Checking {} items for updates...",
            answered.dependency_count
        );
    }
    written::<v2::CheckDependenciesResponse>(cx, (out, err), said, |out| {
        text::check(out, &answered)
    })?;
    Ok(Exit::OK)
}

/// `bundle push` and `bundle move`: the daemon's writes, git run where this
/// command runs. A move to a remote publishes the bundle, and only then does
/// the daemon take the local one away; a move to a directory is the library's.
fn bundle(
    cx: &Context<'_>,
    verb: &str,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let caller = v1::Caller::of(cx.globals.clone(), None);
    if verb == "push" {
        let name = text_arg(args, "bundle");
        let request = v1::PushBundleRequest {
            remote: text_arg(args, "remote"),
            commit_message: text_arg(args, "message"),
            pull_request: flag(args, "pr"),
            caller,
            ..v1::PushBundleRequest::default()
        };
        let under = library_api::names::bundle_target(&name).map_err(refused)?;
        let answered = cx.served.push_bundle(&under, request)?;
        written::<v2::PushBundleResponse>(cx, (out, err), (&answered.notices, &answered), |out| {
            text::pushed(out, &answered)
        })?;
        return Ok(Exit::OK);
    }
    let name = text_arg(args, "name");
    let request = v1::MoveBundleRequest {
        destination: text_arg(args, "to"),
        force: flag(args, "force"),
        commit_message: text_arg(args, "message"),
        caller,
        ..v1::MoveBundleRequest::default()
    };
    let under = library_api::names::bundle_target(&name).map_err(refused)?;
    let answered = cx.served.move_bundle(&under, request)?;
    written::<v2::MoveBundleResponse>(cx, (out, err), (&answered.notices, &answered), |out| {
        text::moved(out, &answered)
    })?;
    Ok(Exit::OK)
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
