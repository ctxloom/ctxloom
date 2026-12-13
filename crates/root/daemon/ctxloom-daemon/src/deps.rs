//! The remotes', the lock's and the cache's writes, planned in the daemon
//! where the caller stands (step 10c U4): the deps use cases over a
//! RECORDING store, in a wiring of the caller's directory and environment,
//! so git runs on the caller's `PATH` with its `HOME` and credentials (the
//! remote-git adapter scrubs `GIT_*`, as ever), never in the daemon's. What
//! the store recorded is the daemon's sequence to write; each tree it
//! installed is told with git's own id of it, as remote-git reports it.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use daemon_api::{ApiError, DepsAnswer, DepsAsk, DepsPlanned, DepsTree};
use daemon_proto::v1;
use deps_application::{
    CreateRequest, DiscoverRequest, Edit, MoveRequest, MoveTarget, Outcome, PushRequest,
};
use deps_files::{ProjectFiles, Recorded, RecordingDepsFiles};
use deps_ports::{Remotes, Repository};
use surface_files::SurfaceFiles;

/// The deps use cases' writes, each planned as a process at the caller's
/// directory in the caller's environment would run it, with ctxloom's
/// `home`.
pub(crate) struct DepsWriters {
    pub(crate) home: PathBuf,
    pub(crate) temp: PathBuf,
}

/// A deps use case's notice as the API says it.
fn notice_of(notice: &deps_application::Notice) -> v1::Notice {
    super::foreign::notice_of(notice)
}

/// A deps use case's error said as a notice: its code, args and text.
fn notice_of_error(error: &deps_application::AppError) -> v1::Notice {
    super::foreign::notice_of(error)
}

/// `outcome`'s answer, or the call's refusal or failure; its notices as
/// the API says them.
fn answered<T>(outcome: Outcome<T>) -> Result<(T, Vec<v1::Notice>), ApiError> {
    let notices = outcome.notices.iter().map(notice_of).collect();
    let answer = outcome
        .result
        .map_err(|error| daemon_api::deps_error(&error))?;
    Ok((answer, notices))
}

/// The catalog a refresh's refusals are said from, as the CLI says them.
fn catalog() -> Result<presentation::Catalog, ApiError> {
    let mut sources = crate::catalog_sources();
    sources.extend([
        library::EN_US,
        library_application::EN_US,
        deps::EN_US,
        deps_application::EN_US,
        surface_ports::EN_US,
        setup_application::EN_US,
    ]);
    presentation::Catalog::en_us(&sources).map_err(|e| ApiError::Failed {
        detail: format!("{e:?}"),
    })
}

impl daemon_api::DepsPlans for DepsWriters {
    fn plan(
        &self,
        (dir, env): (&str, &[(String, String)]),
        flags: &client_args::Flags,
        parent: &str,
        ask: &DepsAsk,
    ) -> Result<DepsPlanned, ApiError> {
        let at = if dir.is_empty() {
            self.home.display().to_string()
        } else {
            dir.to_string()
        };
        let pairs = env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()));
        let wiring = super::caller_wiring(&self.home, &self.temp, (&at, None), pairs);
        let (_, app) = wiring.locate();
        let mut files = ProjectFiles::new(wiring.fs(), app.path.clone());
        if let Some(guard) = ctxloom_compose::home_deps_guard(&wiring) {
            files = files.guarded(guard);
        }
        let files = Arc::new(files);
        let store = Arc::new(RecordingDepsFiles::over(Arc::clone(&files)));
        let failed = |e: &dyn coded_diagnostic::Diagnostic| ApiError::diagnosed(e);
        let deps = Rc::new(
            ctxloom_compose::compose::build_deps_over(&wiring, store.clone(), Arc::clone(&files))
                .map_err(|e| failed(&e))?,
        );
        let mut foreign = Vec::new();
        let answer = match ask {
            DepsAsk::Hold { reference, held } => hold(&deps, parent, reference, *held)?,
            DepsAsk::Pull { force, lock, yes } => {
                let (answer, puts) = pull(&wiring, (&deps, flags, parent), (*force, *lock, *yes))?;
                foreign = puts;
                answer
            }
            DepsAsk::Upgrade { reference, apply } => {
                let outcome = match reference {
                    Some(reference) => deps.upgrade_only(reference, *apply),
                    None => deps.upgrade(*apply),
                };
                let (report, notices) = answered(outcome)?;
                DepsAnswer::Upgraded(v1::UpgradeDependenciesResponse {
                    notices,
                    ..library_api::deps_wire::dependency::upgraded(&report, reference.as_deref())
                })
            }
            DepsAsk::Check { .. }
            | DepsAsk::Discover { .. }
            | DepsAsk::Push { .. }
            | DepsAsk::Publish { .. } => called(&deps, parent, ask)?,
            DepsAsk::CreateRemote { name, url, forge } => {
                let (created, notices) = answered(deps.remote_create(&CreateRequest {
                    name: name.clone(),
                    url: url.clone(),
                    forge: forge.clone(),
                }))?;
                DepsAnswer::Created(v1::CreateRemoteResponse {
                    notices,
                    ..library_api::deps_wire::remote::created(parent, &created, forge)
                })
            }
            DepsAsk::EditRemote {
                remote,
                name,
                url,
                forge,
            } => {
                let edit = Edit {
                    name: name.clone(),
                    url: url.clone(),
                    forge: forge.clone(),
                };
                let (edited, notices) = answered(deps.remote_edit(remote, &edit))?;
                DepsAnswer::Edited(v1::UpdateRemoteResponse {
                    notices,
                    ..library_api::deps_wire::remote::edited(parent, &edited)
                })
            }
            DepsAsk::RemoveRemote { name, apply } => {
                let (removed, notices) = answered(deps.remote_remove(name, *apply))?;
                DepsAnswer::Removed(v1::DeleteRemoteResponse {
                    notices,
                    ..library_api::deps_wire::remote::removed(parent, name, &removed)
                })
            }
            DepsAsk::DefaultRemote { name } => {
                let (set, notices) = answered(deps.remote_default(name.as_deref()))?;
                DepsAnswer::Defaulted(v1::SetDefaultRemoteResponse {
                    notices,
                    ..library_api::deps_wire::remote::defaulted(parent, &set)
                })
            }
        };
        let remotes = ctxloom_compose::compose::git_remotes(&wiring, Arc::clone(&files));
        planned(answer, &store.take(), &remotes, foreign)
    }
}

/// `deps hold <reference> [--undo]` planned over `deps`: the Dependency as
/// the lock the recording store holds now carries it, none where the name
/// is a bundle of this project (its notice says why).
fn hold(
    deps: &deps_application::Deps,
    parent: &str,
    reference: &str,
    held: bool,
) -> Result<DepsAnswer, ApiError> {
    let (result, notices) = answered(deps.hold(reference, held))?;
    let listing = deps.list().result.unwrap_or(deps_application::DepsListing {
        deps: Vec::new(),
        count: 0,
    });
    let dependency = Some(library_api::deps_wire::dependency::held(
        parent, &result, &listing,
    ))
    .filter(|dependency| !dependency.name.is_empty());
    Ok(if held {
        DepsAnswer::Held(v1::HoldDependencyResponse {
            dependency,
            notices,
            etag: String::new(),
        })
    } else {
        DepsAnswer::Released(v1::ReleaseDependencyResponse {
            dependency,
            notices,
            etag: String::new(),
        })
    })
}

/// `deps pull` planned over `deps` in `wiring`, its project refresh over
/// a recording surface store: its answer, and the engine files a consented
/// refresh would write (none where the project refused it, which the answer
/// says: the pull itself applies).
fn pull(
    wiring: &crate::Wiring,
    (deps, flags, parent): (&Rc<deps_application::Deps>, &client_args::Flags, &str),
    (force, lock, yes): (bool, bool, bool),
) -> Result<(DepsAnswer, Vec<daemon_api::ForeignPut>), ApiError> {
    let surfaces = Arc::new(SurfaceFiles::recording(
        wiring.fs(),
        wiring.home().join("records"),
    ));
    let setup =
        ctxloom_compose::compose::build_setup_over(wiring, Rc::clone(deps), surfaces.clone())
            .map_err(|e| ApiError::diagnosed(&e))?;
    let refresher = ctxloom_compose::compose::SetupRefresh {
        setup: &setup,
        flags: flags.clone(),
    };
    let (pulled, notices) = answered(deps.pull_and_refresh(&refresher, force, lock, yes))?;
    let refresh_refusal = pulled.failure.as_ref().map(notice_of_error);
    let foreign = match refresh_refusal {
        Some(_) => Vec::new(),
        None => super::foreign::puts_of(&surfaces),
    };
    let catalog = catalog()?;
    let skipped = pulled
        .skipped
        .as_ref()
        .map(|refresh| library_api::deps_wire::refresh::view(refresh, &catalog));
    let answer = DepsAnswer::Pulled(v1::PullDependenciesResponse {
        notices,
        refresh_refusal,
        ..library_api::deps_wire::dependency::pulled(parent, &pulled.report, skipped.as_ref())
    });
    Ok((answer, foreign))
}

/// The asks that write no file of the project's (a check, a search, a
/// publication), planned over `deps`: each answers its message with what the
/// use case said beside it.
fn called(
    deps: &deps_application::Deps,
    parent: &str,
    ask: &DepsAsk,
) -> Result<DepsAnswer, ApiError> {
    Ok(match ask {
        DepsAsk::Check { reference } => check(deps, parent, reference.as_deref())?,
        DepsAsk::Discover {
            query,
            source,
            limit,
            min_stars,
        } => {
            let (found, notices) = answered(deps.remote_discover(&DiscoverRequest {
                query: query.clone(),
                source: source.clone(),
                limit: *limit as usize,
                min_stars: u64::from(*min_stars),
            }))?;
            DepsAnswer::Discovered(v1::DiscoverRemotesResponse {
                notices,
                ..library_api::deps_wire::remote::discovered(&found)
            })
        }
        DepsAsk::Push {
            bundle,
            remote,
            message,
            pr,
            preview,
        } => {
            let (pushed, notices) = answered(deps.push(&PushRequest {
                bundle: bundle.clone(),
                remote: remote.clone(),
                message: message.clone(),
                pr: *pr,
                dry_run: *preview,
            }))?;
            DepsAnswer::Pushed(v1::PushBundleResponse {
                notices,
                ..library_api::deps_wire::bundle::pushed(parent, bundle, &pushed, !preview)
            })
        }
        DepsAsk::Publish {
            bundle,
            to,
            message,
            preview,
        } => match deps
            .move_target(to)
            .map_err(|error| daemon_api::deps_error(&error))?
        {
            MoveTarget::Directory => DepsAnswer::Published(None),
            MoveTarget::Remote => {
                let (moved, notices) = answered(deps.publish_move(&MoveRequest {
                    name: bundle.clone(),
                    to: to.clone(),
                    message: message.clone(),
                    dry_run: *preview,
                }))?;
                DepsAnswer::Published(Some(v1::MoveBundleResponse {
                    notices,
                    ..library_api::deps_wire::bundle::moved(parent, &moved, !preview)
                }))
            }
        },
        DepsAsk::Hold { .. }
        | DepsAsk::Pull { .. }
        | DepsAsk::Upgrade { .. }
        | DepsAsk::CreateRemote { .. }
        | DepsAsk::EditRemote { .. }
        | DepsAsk::RemoveRemote { .. }
        | DepsAsk::DefaultRemote { .. } => {
            return Err(ApiError::Failed {
                detail: format!("{ask:?} writes a file of the project's"),
            })
        }
    })
}

/// `deps check [reference]` planned over `deps`: the one reference's state,
/// or the whole closure's, with a warning for each clone it could not refresh
/// and each entry it could not check.
fn check(
    deps: &deps_application::Deps,
    parent: &str,
    reference: Option<&str>,
) -> Result<DepsAnswer, ApiError> {
    let (answer, notices) = match reference {
        Some(reference) => {
            let (checked, notices) = answered(deps.check_reference(reference))?;
            (
                library_api::deps_wire::dependency::checked_one(parent, &checked),
                notices,
            )
        }
        None => {
            let (report, mut notices) = answered(deps.check())?;
            notices.extend(
                library_api::deps_wire::dependency::check_warnings(&report)
                    .iter()
                    .map(notice_of),
            );
            (
                library_api::deps_wire::dependency::checked(parent, &report),
                notices,
            )
        }
    };
    Ok(DepsAnswer::Checked(v1::CheckDependenciesResponse {
        notices,
        ..answer
    }))
}

/// What `recorded` would write, as the daemon writes it: the registry and
/// the lock where they differ from the files as the use case read them,
/// each with the content id of what it read (the write's base), each tree
/// installed with git's id of it (asked of `remotes`), each tree taken away
/// with the files it held.
pub(crate) fn planned(
    answer: DepsAnswer,
    recorded: &Recorded,
    remotes: &dyn Remotes,
    foreign: Vec<daemon_api::ForeignPut>,
) -> Result<DepsPlanned, ApiError> {
    let changed = |written: &Option<String>, read: &Option<Option<String>>| {
        let read = read.clone().flatten();
        written
            .as_ref()
            .filter(|text| read.as_ref() != Some(*text))
            .map(|text| text.as_bytes().to_vec())
    };
    let base = |read: &Option<Option<String>>| {
        read.clone()
            .flatten()
            .map(|text| library_tree::content_id(text.as_bytes()))
            .unwrap_or_default()
    };
    let installs = recorded
        .installs
        .iter()
        .map(|install| {
            let bundle = install.slot.bundle.segments().join("/");
            let url = deps::reference::RemoteRef::parse(&install.slot.identity)
                .map(|remote| remote.url)
                .unwrap_or_default();
            let repo = Repository {
                url,
                cache: install.slot.repository.clone(),
            };
            let tree = remotes
                .bundle_tree(&repo, &install.sha, &bundle)
                .map_err(|why| ApiError::diagnosed(&why))?;
            Ok(DepsTree {
                path: install.path.clone(),
                files: install
                    .files
                    .iter()
                    .map(|(path, bytes, executable)| ctxloom_ports::Put {
                        path: path.clone(),
                        bytes: bytes.clone(),
                        executable: *executable,
                    })
                    .collect(),
                identity: install.slot.identity.clone(),
                sha: install.sha.clone(),
                tree,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(DepsPlanned {
        answer,
        registry: changed(&recorded.registry, &recorded.registry_read),
        registry_base: base(&recorded.registry_read),
        lock: changed(&recorded.lock, &recorded.lock_read),
        lock_base: base(&recorded.lock_read),
        installs,
        removed: recorded
            .removed
            .iter()
            .map(|path| {
                let files = recorded
                    .removed_files
                    .get(path)
                    .map_or(&[][..], Vec::as_slice);
                let bases = files
                    .iter()
                    .map(|(file, bytes)| ctxloom_ports::Base {
                        path: file.clone(),
                        oid: library_tree::content_id(bytes),
                    })
                    .collect();
                (path.clone(), bases)
            })
            .collect(),
        foreign,
    })
}

#[cfg(test)]
#[path = "deps.test.rs"]
mod tests;
