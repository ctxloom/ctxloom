//! The remote and dependency commands as the program runs them: the command
//! line parsed by this crate's own nouns, the application over in-memory
//! ports, the answer as bytes.

use clap::Command;
use ctxloom_presentation::Speaker;
use deps_application::dependency_id;
use deps_application::fakes::{demo, FakeRefresh, Fixture, BUNDLES};
use presentation::{Catalog, Format};

use super::*;

const URL: &str = "file:///srv/origin.git";

struct Ran {
    exit: Result<u8, (String, u8)>,
    out: String,
    err: String,
    /// What the daemon served, as the `ctxloom.v2` messages' proto3 JSON,
    /// each by the name of its message, in the order they were served.
    served: Vec<(&'static str, serde_json::Value)>,
}

impl Ran {
    fn ok(&self) -> &Ran {
        assert_eq!(self.exit, Ok(16), "out {:?} err {:?}", self.out, self.err);
        self
    }

    /// A preview that would change something (ruling 153): the
    /// distinguishing success 17.
    fn would_change(&self) -> &Ran {
        assert_eq!(self.exit, Ok(17), "out {:?} err {:?}", self.out, self.err);
        self
    }

    fn refused(&self) -> (&str, u8) {
        match &self.exit {
            Err((code, exit)) => (code.as_str(), *exit),
            Ok(code) => panic!("exit {code}: {:?}", self.out),
        }
    }

    /// The one document the command printed.
    fn document(&self) -> serde_json::Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("{e}: {}", self.out))
    }

    /// The document's value.
    fn json(&self) -> serde_json::Value {
        self.document()["value"].clone()
    }

    /// The document says the last message the daemon served, as served: its
    /// `type` names the `ctxloom.v2` message and its `value` is that
    /// message's proto3 JSON, whole.
    fn prints_the_served(&self, message: &str) -> &Ran {
        let (served, expected) = self.served.last().expect("the daemon served something");
        assert_eq!(*served, message, "the last message served");
        let document = self.document();
        assert_eq!(
            document["type"],
            format!("ctxloom.v2.{message}"),
            "{}",
            self.out
        );
        assert_eq!(document["value"], *expected, "{}", self.out);
        self
    }
}

/// [`ServedBy`], recording each message it served as `ctxloom.v2`'s proto3
/// JSON: what the document's value must equal.
struct Recording<'a> {
    inner: ServedBy<'a>,
    served: std::cell::RefCell<Vec<(&'static str, serde_json::Value)>>,
}

impl Recording<'_> {
    fn record<V: daemon_proto::Lifts + serde::Serialize>(&self, name: &'static str, first: &V::V1)
    where
        V::V1: Clone,
    {
        let lifted = V::from_v1(first.clone()).expect("lifts to ctxloom.v2");
        self.served
            .borrow_mut()
            .push((name, serde_json::to_value(&lifted).expect("serializes")));
    }
}

macro_rules! recording_reads {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            fn $method(
                &self,
                under: &str,
                request: daemon_proto::v1::$request,
            ) -> Result<(daemon_proto::v1::$response, Vec<daemon_proto::v1::Notice>), Failure> {
                let answered = self.inner.$method(under, request)?;
                self.record::<daemon_proto::v2::$response>(stringify!($response), &answered.0);
                Ok(answered)
            }
        )*
    };
}

macro_rules! recording_writes {
    ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
        $(
            fn $method(
                &self,
                under: &str,
                request: daemon_proto::v1::$request,
            ) -> Result<daemon_proto::v1::$response, Failure> {
                let answered = self.inner.$method(under, request)?;
                self.record::<daemon_proto::v2::$response>(stringify!($response), &answered);
                Ok(answered)
            }
        )*
    };
}

impl Served for Recording<'_> {
    crate::served_reads!(recording_reads);
    crate::served_writes!(recording_writes);

    fn move_bundle(
        &self,
        under: &str,
        request: daemon_proto::v1::MoveBundleRequest,
    ) -> Result<daemon_proto::v1::MoveBundleResponse, Failure> {
        let answered = self.inner.move_bundle(under, request)?;
        self.record::<daemon_proto::v2::MoveBundleResponse>("MoveBundleResponse", &answered);
        Ok(answered)
    }
}

#[derive(Clone, Copy)]
struct How {
    explicit: Option<Format>,
    terminal: bool,
}

const JSON: How = How {
    explicit: Some(Format::Json),
    terminal: false,
};

const TEXT: How = How {
    explicit: Some(Format::Text),
    terminal: false,
};

fn program() -> Command {
    let mut bundle = Command::new("bundle").subcommand_required(false);
    for verb in bundle_verbs() {
        bundle = bundle.subcommand(verb);
    }
    Command::new("ctxloom")
        .subcommand_required(true)
        .subcommands(nouns())
        .subcommand(bundle)
}

fn go(fx: &Fixture, line: &[&str], how: How) -> Ran {
    go_refreshing(fx, &FakeRefresh::default(), line, how)
}

/// The project the names are rooted at, as the daemon's `ResolveProject`
/// would name it (OD-40, OQ-2).
pub(crate) const PARENT: &str = "projects/calm-otter";

/// The daemon's reads in the tests: answered as the daemon answers them
/// (library-api's deps reads), over the fixture's dependencies, each
/// target [`PARENT`] followed by `under`.
struct ServedBy<'a>(
    &'a deps_application::Deps,
    &'a dyn deps_application::ProjectRefresh,
);

/// [`ServedBy`]'s reads, from [`served_reads!`](crate::served_reads).
macro_rules! served_by_library_api {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            fn $method(
                &self,
                under: &str,
                request: daemon_proto::v1::$request,
            ) -> Result<(daemon_proto::v1::$response, Vec<daemon_proto::v1::Notice>), Failure> {
                let request = daemon_proto::v1::$request {
                    $target: library_api::names::join(PARENT, under).map_err(crate::refused)?,
                    ..request
                };
                let outcome = library_api::deps::$method(self.0, PARENT, &request);
                let read = outcome.result.map_err(IntoFailure::into_failure)?;
                Ok((read, Vec::new()))
            }
        )*
    };
}

impl ServedBy<'_> {
    /// A hold as the daemon plans it: the use case over the fixture's lock,
    /// then the Dependency read from the listing that follows it.
    fn holding(
        &self,
        reference: &str,
        held: bool,
    ) -> Result<
        (
            Option<daemon_proto::v1::Dependency>,
            Vec<daemon_proto::v1::Notice>,
        ),
        Failure,
    > {
        let (result, notices) = written(self.0.hold(reference, held))?;
        let listing = self
            .0
            .list()
            .result
            .unwrap_or(deps_application::DepsListing {
                deps: Vec::new(),
                count: 0,
            });
        let dependency = library_api::deps_wire::dependency::held(PARENT, &result, &listing);
        Ok(((!dependency.name.is_empty()).then_some(dependency), notices))
    }
}

impl Served for ServedBy<'_> {
    crate::served_reads!(served_by_library_api);

    /// The daemon's move as it answers one (the move itself is library-api's
    /// and the daemon's, tested there): to a remote, the bundle published;
    /// to a directory, the bundle's manifest as its source, and where it
    /// lands below the destination project.
    fn move_bundle(
        &self,
        under: &str,
        request: daemon_proto::v1::MoveBundleRequest,
    ) -> Result<daemon_proto::v1::MoveBundleResponse, Failure> {
        let name = under.rsplit('/').next().unwrap_or(under).to_string();
        let target = self
            .0
            .move_target(&request.destination)
            .map_err(IntoFailure::into_failure)?;
        if target == deps_application::MoveTarget::Remote {
            let (moved, notices) = written(self.0.publish_move(&deps_application::MoveRequest {
                name,
                to: request.destination,
                message: request.commit_message,
                dry_run: request.validate_only,
            }))?;
            return Ok(library_api::deps_wire::bundle::moved(
                PARENT,
                &moved,
                !request.validate_only,
            )
            .noticed(notices));
        }
        let moved = deps_application::Moved {
            status: "moved",
            source: format!("/p/.ctxloom/content/bundles/v2/{name}/bundle.yaml"),
            dest_kind: "path",
            dest: format!("{}/.ctxloom/content/bundles/v2/{name}", request.destination),
            remote: String::new(),
            commit_sha: String::new(),
            name,
        };
        Ok(daemon_proto::v1::MoveBundleResponse {
            path: moved.dest,
            source: moved.source,
            applied: Some(true),
            ..daemon_proto::v1::MoveBundleResponse::default()
        })
    }

    // The daemon's writes (step 10c U4) as it answers them: the use case
    // over the fixture's files (the daemon's over a recording store, its
    // writes made as a sequence: tested there), its answer as its message.
    fn create_remote(
        &self,
        _: &str,
        request: daemon_proto::v1::CreateRemoteRequest,
    ) -> Result<daemon_proto::v1::CreateRemoteResponse, Failure> {
        let remote = request.remote.unwrap_or_default();
        let created = written(self.0.remote_create(&deps_application::CreateRequest {
            name: request.remote_id,
            url: remote.url,
            forge: remote.forge.clone(),
        }))?;
        Ok(
            library_api::deps_wire::remote::created(PARENT, &created.0, &remote.forge)
                .noticed(created.1),
        )
    }

    fn update_remote(
        &self,
        under: &str,
        request: daemon_proto::v1::UpdateRemoteRequest,
    ) -> Result<daemon_proto::v1::UpdateRemoteResponse, Failure> {
        let remote = request.remote.unwrap_or_default();
        let mask = request.update_mask.unwrap_or_default();
        let some =
            |field: &str, text: String| mask.paths.iter().any(|p| p == field).then_some(text);
        let edit = deps_application::Edit {
            name: some("name", request.new_remote_id),
            url: some("url", remote.url),
            forge: some("forge", remote.forge),
        };
        let asked = under.rsplit('/').next().unwrap_or(under);
        let edited = written(self.0.remote_edit(asked, &edit))?;
        Ok(library_api::deps_wire::remote::edited(PARENT, &edited.0).noticed(edited.1))
    }

    fn delete_remote(
        &self,
        under: &str,
        request: daemon_proto::v1::DeleteRemoteRequest,
    ) -> Result<daemon_proto::v1::DeleteRemoteResponse, Failure> {
        let asked = under.rsplit('/').next().unwrap_or(under);
        let removed = written(self.0.remote_remove(asked, !request.validate_only))?;
        Ok(library_api::deps_wire::remote::removed(PARENT, asked, &removed.0).noticed(removed.1))
    }

    fn set_default_remote(
        &self,
        _: &str,
        request: daemon_proto::v1::SetDefaultRemoteRequest,
    ) -> Result<daemon_proto::v1::SetDefaultRemoteResponse, Failure> {
        let name = (!request.remote.is_empty()).then_some(request.remote.as_str());
        let set = written(self.0.remote_default(name))?;
        Ok(library_api::deps_wire::remote::defaulted(PARENT, &set.0).noticed(set.1))
    }

    fn hold_dependency(
        &self,
        _: &str,
        request: daemon_proto::v1::HoldDependencyRequest,
    ) -> Result<daemon_proto::v1::HoldDependencyResponse, Failure> {
        let (dependency, notices) = self.holding(&request.reference, true)?;
        Ok(daemon_proto::v1::HoldDependencyResponse {
            dependency,
            notices,
            etag: String::new(),
        })
    }

    fn release_dependency(
        &self,
        _: &str,
        request: daemon_proto::v1::ReleaseDependencyRequest,
    ) -> Result<daemon_proto::v1::ReleaseDependencyResponse, Failure> {
        let (dependency, notices) = self.holding(&request.reference, false)?;
        Ok(daemon_proto::v1::ReleaseDependencyResponse {
            dependency,
            notices,
            etag: String::new(),
        })
    }

    fn check_dependencies(
        &self,
        _: &str,
        request: daemon_proto::v1::CheckDependenciesRequest,
    ) -> Result<daemon_proto::v1::CheckDependenciesResponse, Failure> {
        use library_api::deps_wire::dependency::{check_warnings, checked, checked_one};
        if request.reference.is_empty() {
            let (report, mut notices) = written(self.0.check())?;
            notices.extend(check_warnings(&report).iter().map(said));
            return Ok(checked(PARENT, &report).noticed(notices));
        }
        let (one, notices) = written(self.0.check_reference(&request.reference))?;
        Ok(checked_one(PARENT, &one).noticed(notices))
    }

    fn discover_remotes(
        &self,
        _: &str,
        request: daemon_proto::v1::DiscoverRemotesRequest,
    ) -> Result<daemon_proto::v1::DiscoverRemotesResponse, Failure> {
        let (found, notices) =
            written(self.0.remote_discover(&deps_application::DiscoverRequest {
                query: request.query,
                source: request.source,
                limit: usize::try_from(request.page_size).unwrap_or_default(),
                min_stars: u64::from(request.min_star_count),
            }))?;
        Ok(library_api::deps_wire::remote::discovered(&found).noticed(notices))
    }

    fn push_bundle(
        &self,
        under: &str,
        request: daemon_proto::v1::PushBundleRequest,
    ) -> Result<daemon_proto::v1::PushBundleResponse, Failure> {
        let name = under.rsplit('/').next().unwrap_or(under).to_string();
        let (pushed, notices) = written(self.0.push(&deps_application::PushRequest {
            bundle: name.clone(),
            remote: request.remote,
            message: request.commit_message,
            pr: request.pull_request,
            dry_run: request.validate_only,
        }))?;
        Ok(
            library_api::deps_wire::bundle::pushed(PARENT, &name, &pushed, !request.validate_only)
                .noticed(notices),
        )
    }

    fn pull_dependencies(
        &self,
        _: &str,
        request: daemon_proto::v1::PullDependenciesRequest,
    ) -> Result<daemon_proto::v1::PullDependenciesResponse, Failure> {
        let pulled = written(self.0.pull_and_refresh(
            self.1,
            request.force,
            request.lock.unwrap_or(true),
            !request.validate_only,
        ))?;
        let refresh_refusal = pulled
            .0
            .failure
            .as_ref()
            .map(|failure| daemon_proto::v1::Notice {
                code: coded_diagnostic::Diagnostic::code(failure).to_string(),
                args: run_control::client::flat_args(failure),
                text: failure.to_string(),
            });
        let catalog = Catalog::en_us(&[deps_application::EN_US]).expect("a catalog");
        let skipped = pulled
            .0
            .skipped
            .as_ref()
            .map(|r| library_api::deps_wire::refresh::view(r, &catalog));
        Ok(daemon_proto::v1::PullDependenciesResponse {
            refresh_refusal,
            ..library_api::deps_wire::dependency::pulled(PARENT, &pulled.0.report, skipped.as_ref())
                .noticed(pulled.1)
        })
    }

    fn upgrade_dependencies(
        &self,
        _: &str,
        request: daemon_proto::v1::UpgradeDependenciesRequest,
    ) -> Result<daemon_proto::v1::UpgradeDependenciesResponse, Failure> {
        let reference = (!request.reference.is_empty()).then_some(request.reference.as_str());
        let apply = !request.validate_only;
        let report = written(match reference {
            Some(reference) => self.0.upgrade_only(reference, apply),
            None => self.0.upgrade(apply),
        })?;
        Ok(library_api::deps_wire::dependency::upgraded(&report.0, reference).noticed(report.1))
    }
}

/// A use case's answer and its notices as the daemon says them, or its
/// error as the failure it ends the command in.
fn written<T>(
    outcome: deps_application::Outcome<T>,
) -> Result<(T, Vec<daemon_proto::v1::Notice>), Failure> {
    let notices = outcome.notices.iter().map(said).collect();
    Ok((outcome.result.map_err(IntoFailure::into_failure)?, notices))
}

/// A use case's notice as the daemon says it.
fn said(notice: &deps_application::Notice) -> daemon_proto::v1::Notice {
    daemon_proto::v1::Notice {
        code: coded_diagnostic::Diagnostic::code(notice).to_string(),
        args: run_control::client::flat_args(notice),
        text: notice.to_string(),
    }
}

/// A served write's message, its notices set.
trait Noticed {
    fn noticed(self, notices: Vec<daemon_proto::v1::Notice>) -> Self;
}

macro_rules! noticed {
    ($($message:ident),*) => {
        $(
            impl Noticed for daemon_proto::v1::$message {
                fn noticed(self, notices: Vec<daemon_proto::v1::Notice>) -> Self {
                    daemon_proto::v1::$message { notices, ..self }
                }
            }
        )*
    };
}
noticed!(
    CreateRemoteResponse,
    UpdateRemoteResponse,
    DeleteRemoteResponse,
    SetDefaultRemoteResponse,
    PullDependenciesResponse,
    UpgradeDependenciesResponse,
    HoldDependencyResponse,
    ReleaseDependencyResponse,
    CheckDependenciesResponse,
    DiscoverRemotesResponse,
    PushBundleResponse,
    MoveBundleResponse
);

/// A resource name under [`PARENT`].
fn named(rest: &str) -> String {
    format!("{PARENT}/{rest}")
}

fn go_refreshing(fx: &Fixture, refresh: &FakeRefresh, line: &[&str], how: How) -> Ran {
    let mut argv = vec!["ctxloom"];
    argv.extend_from_slice(line);
    let matches = program()
        .try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("{line:?} does not parse: {e}"));
    let noun = matches.subcommand_name().expect("a noun").to_string();
    let call = Call {
        stdout_is_terminal: how.terminal,
        ..Call::new(
            &matches,
            how.explicit,
            if how.terminal {
                Format::Text
            } else {
                Format::Json
            },
        )
    };
    let catalog = Catalog::en_us(&[
        deps_application::EN_US,
        deps_application::DEPS_EN_US,
        angzarr_yaml::EN_US,
        ctxloom_presentation::EN_US,
    ])
    .expect("a catalog");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let speaker = Speaker::new(call.format(), &catalog);
    let served = Recording {
        inner: ServedBy(&fx.deps, refresh),
        served: std::cell::RefCell::default(),
    };
    let exit = run((&served, None), &noun, &call, &speaker, &mut out, &mut err);
    speaker.close(&mut out).expect("closed");
    let exit = exit
        .map(|exit| exit.code(true))
        .map_err(|f| (f.cause.code().to_string(), f.exit.code(true)));
    Ran {
        exit,
        out: String::from_utf8(out).expect("utf-8"),
        err: String::from_utf8(err).expect("utf-8"),
        served: served.served.into_inner(),
    }
}

fn demo_ref() -> String {
    Fixture::reference(URL, "demo")
}

fn pulled() -> (Fixture, String) {
    let fx = Fixture::new();
    let sha = fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    go(&fx, &["deps", "pull"], JSON).ok();
    (fx, sha)
}

// ---------------------------------------------------------------- remote

/// `remote list` (and its `ls` alias) prints remotes sorted with the default marked, an empty registry says how to add one, and the bare noun lists too.
#[test]
fn test_remote_list_json_and_text_and_the_bare_noun() {
    let fx = Fixture::new();
    // OD-40: `ListRemotesResponse`; an empty registry is an empty list.
    let empty = go(&fx, &["remote", "list"], JSON);
    assert_eq!(empty.json(), serde_json::json!({"remotes": []}));
    assert_eq!(
        go(&fx, &["remote"], TEXT).ok().out,
        "No remotes configured.\nUse 'ctxloom remote create <name> <url>' to add a remote.\nUse 'ctxloom remote discover' to find public repositories.\n"
    );
    fx.register("zeta", "file:///z.git");
    fx.register("alpha", "file:///a.git");
    go(&fx, &["remote", "default", "zeta"], JSON).ok();
    assert_eq!(
        go(&fx, &["remote", "ls"], JSON).json(),
        serde_json::json!({"remotes": [
            {"name": named("remotes/alpha"), "url": "file:///a.git", "forge": "git", "default": false},
            {"name": named("remotes/zeta"), "url": "file:///z.git", "forge": "git", "default": true},
        ]})
    );
    assert_eq!(
        go(&fx, &["remote", "list"], TEXT).ok().out,
        "Configured remotes:\n  alpha           file:///a.git\n  zeta            file:///z.git (default)\n"
    );
}

/// `remote create` says what was added and warns when the first clone of it failed.
#[test]
fn test_remote_create_says_what_was_added_and_warns_of_a_clone_that_failed() {
    let fx = Fixture::new();
    fx.remotes.serve(URL);
    let created = go(
        &fx,
        &["remote", "create", "origin", URL, "--forge", "git"],
        TEXT,
    );
    assert_eq!(
        created.ok().out,
        format!("Added remote 'origin' \u{2192} {URL}\n")
    );
    assert_eq!(created.err, "");
    let json = go(
        &fx,
        &["remote", "create", "gone", "file:///nonexistent/x.git"],
        JSON,
    );
    json.ok();
    // OD-40: `CreateRemoteResponse`; the clone that failed is a notice, in
    // the message and said beside it.
    let value = json.json();
    assert_eq!(
        value["remote"],
        serde_json::json!({"name": named("remotes/gone"), "url": "file:///nonexistent/x.git"})
    );
    assert_eq!(value["applied"], true);
    assert_eq!(
        value["notices"][0]["code"],
        "deps-application-notice-remote-not-fetched"
    );
    assert_eq!(json.err, "", "nothing on the error stream under json");
    let said = &json.document()["notes"][0];
    assert_eq!(said["source"], "ctxloom");
    assert_eq!(said["severity_text"], "WARN");
    assert!(said["message"]
        .as_str()
        .expect("words")
        .starts_with("gone: clone failed: "));
    // The forge it was bound to, as asked.
    let bound = go(
        &fx,
        &[
            "remote",
            "create",
            "bound",
            "file:///nonexistent/y.git",
            "--forge",
            "git",
        ],
        JSON,
    );
    assert_eq!(bound.ok().json()["remote"]["forge"], "git");
    let refused = go(&fx, &["remote", "create", "again", URL], TEXT);
    assert_eq!(refused.refused(), ("deps-same-repository", 48));
}

/// Under text a warning is words followed by its fix.
#[test]
fn test_a_warning_under_text_is_words_with_its_fix() {
    let fx = Fixture::new();
    let said = go(
        &fx,
        &["remote", "create", "gone", "file:///nonexistent/x.git"],
        TEXT,
    );
    said.ok();
    assert!(
        said.err
            .starts_with("ctxloom: warning: gone: clone failed: "),
        "{}",
        said.err
    );
}

/// `remote edit` treats a flag that was given as an edit even when its value is empty, so a field can be cleared.
#[test]
fn test_remote_edit_reads_a_flag_given_even_when_it_is_empty() {
    let fx = Fixture::new();
    fx.register("origin", URL);
    let nothing = go(&fx, &["remote", "edit", "origin"], TEXT);
    assert_eq!(nothing.refused(), ("deps-nothing-to-edit", 48));
    let same = go(&fx, &["remote", "edit", "origin", "--name", "origin"], TEXT);
    assert_eq!(same.ok().out, "remote \"origin\" unchanged\n");
    let rebound = go(
        &fx,
        &["remote", "edit", "origin", "--forge", "github"],
        TEXT,
    );
    assert_eq!(
        rebound.ok().out,
        "Edited remote \"origin\" (forge)\n  forge: git \u{2192} github\n"
    );
    let cleared = go(&fx, &["remote", "edit", "origin", "--forge", ""], TEXT);
    assert_eq!(
        cleared.ok().out,
        "Edited remote \"origin\" (forge)\n  forge: github \u{2192} (resolved from URL host)\n"
    );
    go(&fx, &["remote", "default", "origin"], JSON).ok();
    let moved = go(
        &fx,
        &[
            "remote",
            "edit",
            "origin",
            "--name",
            "up",
            "--url",
            "file:///moved.git",
        ],
        TEXT,
    );
    assert_eq!(
        moved.ok().out,
        format!("Edited remote \"up\" (name, url)\n  name:  origin \u{2192} up\n  url:   {URL} \u{2192} file:///moved.git\n  the default remote followed the rename\n")
    );
    let json = go(&fx, &["remote", "edit", "up", "--forge", "git"], JSON);
    // OD-40: `UpdateRemoteResponse`, the remote after the write and its
    // `changes` (OQ-18); the default that followed a rename says so.
    assert_eq!(
        json.ok().json(),
        serde_json::json!({
            "remote": {"name": named("remotes/up"), "url": "file:///moved.git", "forge": "git"},
            "applied": true,
            "changes": ["forge"],
        })
    );
    let renamed = go(&fx, &["remote", "edit", "up", "--name", "upper"], JSON);
    assert_eq!(renamed.ok().json()["remote"]["default"], true);
    let unchanged = go(&fx, &["remote", "edit", "upper", "--name", "upper"], JSON);
    assert_eq!(
        unchanged.ok().json(),
        serde_json::json!({
            "remote": {"name": named("remotes/upper"), "url": "file:///moved.git", "forge": "git"},
            "applied": false,
        })
    );
}

/// `remote remove` previews without `--yes` and removes with it.
#[test]
fn test_remote_remove_previews_and_then_removes() {
    let fx = Fixture::new();
    fx.register("origin", URL);
    let preview = go(&fx, &["remote", "remove", "origin"], TEXT);
    assert_eq!(
        preview.would_change().out,
        "Would remove remote \"origin\".\n\nNothing was removed. Re-run with --yes to apply:\n  ctxloom remote remove origin --yes\n"
    );
    assert_eq!(
        go(&fx, &["remote", "rm", "origin"], JSON).json(),
        serde_json::json!({
            "remote": {"name": named("remotes/origin")},
            "applied": false,
            "detail": ["remote \"origin\""],
            "apply_command": "ctxloom remote remove origin --yes",
        })
    );
    assert_eq!(
        go(&fx, &["remote", "remove", "origin", "--yes"], TEXT)
            .ok()
            .out,
        "Removed remote 'origin'\n"
    );
    fx.register("again", "file:///again.git");
    assert_eq!(
        go(&fx, &["remote", "remove", "again", "--yes"], JSON)
            .ok()
            .json(),
        serde_json::json!({"remote": {"name": named("remotes/again")}, "applied": true})
    );
    assert_eq!(
        go(&fx, &["remote", "remove", "origin"], TEXT).refused(),
        ("deps-application-no-remote-named", 48)
    );
    assert_eq!(
        go(&fx, &["remote", "remove", "origin", "-y"], JSON).refused(),
        ("deps-remote-not-found", 48)
    );
}

/// `remote default` sets and clears the default remote in both formats, and refuses a call that gives neither a name nor `--unset`.
#[test]
fn test_remote_default_sets_clears_and_wants_a_name() {
    let fx = Fixture::new();
    fx.register("origin", URL);
    assert_eq!(
        go(&fx, &["remote", "default", "origin"], TEXT).ok().out,
        "Set default remote to: origin\n"
    );
    assert_eq!(
        go(&fx, &["remote", "default", "--unset"], TEXT).ok().out,
        "Cleared default remote.\n"
    );
    assert_eq!(
        go(&fx, &["remote", "default", "origin"], JSON).json(),
        serde_json::json!({"remote": named("remotes/origin"), "applied": true})
    );
    assert_eq!(
        go(&fx, &["remote", "default", "--unset"], JSON).json(),
        serde_json::json!({"applied": true})
    );
    assert_eq!(
        go(&fx, &["remote", "default"], TEXT).refused(),
        ("deps-application-default-needs-name", 48)
    );
}

/// `remote show` accepts the name that `remote list` prints.
#[test]
fn test_remote_show_takes_the_name_remote_list_prints() {
    let fx = Fixture::new();
    fx.origin("origin", URL);
    let listed = go(&fx, &["remote", "list"], JSON).json();
    let full = listed["remotes"][0]["name"].as_str().unwrap().to_string();
    assert_eq!(full, named("remotes/origin"));
    for how in [JSON, TEXT] {
        let short = go(&fx, &["remote", "show", "origin"], how);
        let canonical = go(&fx, &["remote", "show", &full], how);
        assert_eq!(short.ok().out, canonical.ok().out);
    }
}

/// `remote show` refuses a name that belongs to another project or is not a remote.
#[test]
fn test_remote_show_refuses_a_name_in_another_project_or_of_another_kind() {
    let fx = Fixture::new();
    fx.origin("origin", URL);
    assert_eq!(
        go(
            &fx,
            &["remote", "show", "projects/able-baker/remotes/origin"],
            JSON
        )
        .refused(),
        ("library-api-name-foreign-project", 48)
    );
    assert_eq!(
        go(&fx, &["remote", "show", &named("agents/dev")], JSON).refused(),
        ("library-api-name-wrong-kind", 48)
    );
}

/// `remote show` lists what the remote has published and what it has not.
#[test]
fn test_remote_show_lists_what_is_published_and_what_is_not() {
    let fx = Fixture::new();
    fx.origin("origin", URL);
    assert_eq!(
        go(&fx, &["remote", "show", "origin", "--recursive=false"], TEXT).ok().out,
        format!("Bundles in origin ({URL}):\n\n  {}\n\nUse one: add its ref to a profile (ctxloom profile create/edit), then ctxloom deps pull\n", demo_ref())
    );
    // OD-40: `BrowseRemoteResponse`; a browsed bundle has no resource name.
    let json = go(&fx, &["remote", "show", "origin", "-r"], JSON);
    assert_eq!(
        json.json(),
        serde_json::json!({
            "remote": named("remotes/origin"),
            "url": URL,
            "items": [{
                "item": "demo",
                "kind": "ITEM_KIND_BUNDLE",
                "path": "demo",
                "pull_reference": demo_ref(),
            }],
        })
    );
    fx.remotes.serve("file:///srv/empty.git");
    fx.remotes
        .commit("file:///srv/empty.git", &[("README.md", "x")]);
    fx.register("empty", "file:///srv/empty.git");
    assert_eq!(
        go(&fx, &["remote", "show", "empty"], TEXT).ok().out,
        "No bundles found in empty\n"
    );
    assert_eq!(
        go(&fx, &["remote", "show", "nope"], TEXT).refused(),
        ("deps-application-browse", 32)
    );
}

fn forge_repo(owner: &str, name: &str, stars: u64, description: &str) -> deps_ports::ForgeRepo {
    deps_ports::ForgeRepo {
        owner: owner.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        stars,
        url: format!("https://github.com/{owner}/{name}"),
    }
}

fn two_repositories() -> Fixture {
    let fx = Fixture::new();
    fx.forge.serves(vec![
        forge_repo("bob", "ctxloom-golang", 10, "bob's context"),
        forge_repo("alice", "ctxloom", 3, "alice's context"),
    ]);
    fx
}

/// `remote discover` prints the repositories found as a table and says how to add one.
#[test]
fn test_remote_discover_prints_the_repositories_as_a_table_and_how_to_add_one() {
    let fx = two_repositories();
    let ran = go(&fx, &["remote", "discover"], TEXT);
    let (bar, rule, cross) = ("\u{2502}", "\u{2500}", "\u{253c}");
    let long = rule.repeat(20);
    let tail = rule.repeat(37);
    assert_eq!(
        ran.ok().out,
        format!(
            "  # {bar} Forge  {bar} Repository         {bar} Stars {bar} Description\n\
             {r4}{cross}{r8}{cross}{long}{cross}{r7}{cross}{tail}\n\
             \x20 1 {bar} GitHub {bar} bob/ctxloom-golang {bar}    10 {bar} bob's context\n\
             \x20 2 {bar} GitHub {bar} alice/ctxloom      {bar}     3 {bar} alice's context\n\
             \n\
             Add one with: ctxloom remote create <name> <url>\n",
            r4 = rule.repeat(4),
            r8 = rule.repeat(8),
            r7 = rule.repeat(7),
        )
    );
    assert_eq!(ran.err, "Searching repositories... found 2\n");
}

/// In the discover table only the description is cut, a repository name never is, and text a stranger wrote cannot drive the terminal.
#[test]
fn test_the_table_cuts_a_long_description_and_never_a_name_and_escapes_the_rest() {
    let fx = Fixture::new();
    fx.forge.serves(vec![
        forge_repo(
            "a",
            "ctxloom",
            1,
            "a description far longer than thirty-five bytes",
        ),
        forge_repo("b", "ctxloom-esc", 2, "\u{1b}[31mred"),
    ]);
    let ran = go(&fx, &["remote", "discover"], TEXT);
    let out = ran.ok().out.clone();
    assert!(
        out.contains("a description far longer than th\u{2026}\n"),
        "{out}"
    );
    assert!(out.contains("\\u{1b}[31mred"), "{out}");
    assert!(!out.contains('\u{1b}'), "{out:?}");
}

/// Table columns are counted in terminal width, so a wide character takes two cells.
#[test]
fn test_the_table_aligns_wide_characters_by_display_width() {
    let fx = Fixture::new();
    fx.forge.serves(vec![
        forge_repo(
            "a",
            "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{540d}\u{524d}",
            1,
            "d",
        ),
        forge_repo("b", "ab", 2, "d"),
    ]);
    let out = go(&fx, &["remote", "discover"], TEXT).ok().out.clone();
    assert!(
        out.contains("\u{2502} a/\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{540d}\u{524d} \u{2502}"),
        "{out}"
    );
    assert!(out.contains("\u{2502} b/ab           \u{2502}"), "{out}");
}

/// `remote discover` in JSON is the repositories found.
#[test]
fn test_remote_discover_json_is_the_repositories_found() {
    // OD-40: `DiscoverRemotesResponse`; nothing found is `{}`.
    let fx = two_repositories();
    let ran = go(&fx, &["remote", "discover", "--stars", "5"], JSON);
    assert_eq!(
        ran.ok().json(),
        serde_json::json!({
            "repositories": [{
                "owner": "bob",
                "repository": "ctxloom-golang",
                "description": "bob's context",
                "star_count": 10,
                "url": "https://github.com/bob/ctxloom-golang",
                "forge": "github",
                "add_command": "ctxloom remote create ctxloom-golang bob/ctxloom-golang",
            }],
        })
    );
    let none = go(&fx, &["remote", "discover", "--stars", "500"], JSON);
    assert_eq!(none.ok().json(), serde_json::json!({}));
}

/// `remote discover` with no match says so and how to widen the search.
#[test]
fn test_remote_discover_says_when_nothing_matches_and_how_to_widen_the_search() {
    let fx = Fixture::new();
    assert_eq!(
        go(&fx, &["remote", "discover"], TEXT).ok().out,
        "No ctxloom repositories found.\n"
    );
    assert_eq!(
        go(&fx, &["remote", "discover", "golang", "tools"], TEXT)
            .ok()
            .out,
        "No ctxloom repositories found.\nTry a different search term or remove the filter.\n"
    );
}

/// `remote discover` hands its search words, flags and source on to the search.
#[test]
fn test_remote_discover_hands_its_words_flags_and_source_to_the_search() {
    let fx = two_repositories();
    go(
        &fx,
        &[
            "remote", "discover", "golang", "tools", "--stars", "4", "-n", "5", "-s", "github",
        ],
        TEXT,
    )
    .ok();
    let (_, query, limit) = fx.forge.searches().remove(0);
    assert_eq!((query.as_str(), limit), ("golang tools", 5));
    assert_eq!(
        go(&fx, &["remote", "discover", "-s", "gitlab"], TEXT).refused(),
        ("deps-application-discover-source", 48)
    );
}

/// A discover that failed closes the progress line, warns why, and fails.
#[test]
fn test_a_remote_discover_that_failed_closes_the_progress_line_and_warns_why() {
    let fx = two_repositories();
    fx.forge
        .fail_search("search failed: HTTP 403: rate limit exceeded");
    let ran = go(&fx, &["remote", "discover"], TEXT);
    assert_eq!(ran.refused(), ("deps-application-discover-failed", 32));
    // The reason is the failure's own words (its `why` arg), not a warning.
    assert_eq!(ran.err, "Searching repositories...\n");
    assert_eq!(ran.out, "");
}

// ------------------------------------------------------------------ deps

/// `deps list` prints in both formats, and the bare `deps` noun does the same.
#[test]
fn test_deps_list_in_both_formats_and_the_bare_noun() {
    let fx = Fixture::new();
    // OD-40: `ListDependenciesResponse`; nothing installed is an empty list.
    assert_eq!(
        go(&fx, &["deps"], JSON).json(),
        serde_json::json!({"dependencies": []})
    );
    assert_eq!(
        go(&fx, &["deps", "list"], TEXT).ok().out,
        "No dependencies installed.\nA profile that names a remote bundle gets one; run 'ctxloom deps pull' to install it.\n"
    );
    let (fx, sha) = pulled();
    go(&fx, &["deps", "hold", "origin/demo"], JSON).ok();
    // Each dependency by its name (OQ-15), the bundle and remote by theirs.
    assert_eq!(
        go(&fx, &["deps", "list"], JSON).json(),
        serde_json::json!({"dependencies": [{
            "name": named(&format!("dependencies/{}", dependency_id(&demo_ref()))),
            "reference": demo_ref(),
            "bundle": named("remotes/origin/bundles/demo"),
            "commit": sha,
            "held": true,
            "remote": named("remotes/origin"),
            "url": URL,
        }]})
    );
    assert_eq!(
        go(&fx, &["deps", "ls"], TEXT).ok().out,
        format!(
            "Installed dependencies:\n  demo                 {}    origin  [held]\n",
            &sha[..7]
        )
    );
    fx.files.set_lock(&format!(
        "schema_version: 3\nbundles:\n  {}:\n    sha: {sha}\n    url: {URL}\n    requested_version: main\n",
        demo_ref()
    ));
    fx.files.set_registry("schema_version: 1\n");
    assert_eq!(
        go(&fx, &["deps"], TEXT).ok().out,
        format!(
            "Installed dependencies:\n  demo                 {}    {URL}  (main)\n",
            &sha[..7]
        )
    );
    // No remote matches: the bundle keeps its text (OQ-16), no remote.
    let json = go(&fx, &["deps", "list"], JSON).json();
    let row = &json["dependencies"][0];
    assert_eq!(row["constraint"], "main");
    assert_eq!(row["held"], false);
    assert_eq!(row["bundle"], "demo");
    assert!(row.get("remote").is_none(), "{json}");
}

/// `deps pull` in text says what it installed, kept and removed.
#[test]
fn test_deps_pull_text_says_what_it_installed_kept_and_removed() {
    let fx = Fixture::new();
    let sha = fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let first = go(&fx, &["deps", "pull"], TEXT);
    first.ok();
    assert_eq!(
        first.err,
        "Pulling dependencies...\nctxloom: note: nothing was changed: this is a preview. To apply exactly this: ctxloom deps pull --materialize\n"
    );
    let want = format!(
        "\nDependencies (1):\n  Installed: 1\nNew pins, with everything each one brings in:\n{} first pin -> unversioned  (new -> {})\n  + fragment demo-frag\n  + file bundle.yaml\n  + file fragments/demo-frag.md\n",
        format_args!("{} ", demo_ref()).to_string().trim_end(),
        &sha[..7]
    )
    .replace(&format!("{}  first", demo_ref()), &format!("{}  first", demo_ref()));
    assert_eq!(
        first.out.replace("  first pin", " first pin"),
        want.replace("  first pin", " first pin")
    );
    let again = go(&fx, &["deps", "pull"], TEXT);
    assert_eq!(
        again.ok().out,
        "\nDependencies (1):\n  Skipped (kept at their locked commit): 1\n    Pull never moves an existing pin and does not ask upstream whether one could move.\n    Run 'ctxloom deps check' to find out.\n"
    );
    let forced = go(&fx, &["deps", "pull", "--reinstall"], TEXT);
    assert!(
        forced.ok().out.contains("  Reinstalled at their pin: 1\n"),
        "{}",
        forced.out
    );
    assert_eq!(
        go(&fx, &["deps", "pull", "--reinstall", "--lock=false"], JSON).json()["reconciliation"],
        serde_json::Value::Null
    );
}

/// `deps pull` in JSON is one result per dependency by its state, with a first pin's disclosure as a pin change.
#[test]
fn test_deps_pull_json_is_each_result_by_its_state_and_the_first_pins() {
    let fx = Fixture::new();
    let sha = fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let dependency = named(&format!("dependencies/{}", dependency_id(&demo_ref())));
    let first = go(&fx, &["deps", "pull"], JSON).json();
    assert_eq!(
        first,
        serde_json::json!({
            "applied": true,
            "results": [{
                "dependency": dependency,
                "reference": demo_ref(),
                "kind": "ITEM_KIND_BUNDLE",
                "state": "STATE_INSTALLED",
            }],
            "changes": [{
                "reference": demo_ref(),
                "url": URL,
                "new_commit": sha,
                "items": [{"kind": "ITEM_KIND_FRAGMENT", "item": "demo-frag", "change": "CHANGE_KIND_ADDED"}],
                "files": [
                    {"path": "bundle.yaml", "change": "CHANGE_KIND_ADDED"},
                    {"path": "fragments/demo-frag.md", "change": "CHANGE_KIND_ADDED"},
                ],
            }],
            "reconciliation": {},
        })
    );
    let again = go(&fx, &["deps", "pull"], JSON).json();
    assert_eq!(again["results"][0]["state"], "STATE_KEPT", "{again}");
    assert!(again.get("changes").is_none(), "{again}");
    let forced = go(&fx, &["deps", "pull", "--reinstall"], JSON).json();
    assert_eq!(
        forced["results"][0]["state"], "STATE_REINSTALLED",
        "{forced}"
    );
    for gone in [
        "status",
        "message",
        "total",
        "installed",
        "synced",
        "skipped",
    ] {
        assert!(forced.get(gone).is_none(), "{gone}: {forced}");
    }
}

/// A pull with nothing to pull says so.
#[test]
fn test_a_pull_over_nothing_says_so() {
    let fx = Fixture::new();
    assert_eq!(
        go(&fx, &["deps", "pull"], TEXT).ok().out,
        "No remote dependencies to pull.\n"
    );
    // OD-40: an empty pull is `{}` (no status, message or counts).
    assert_eq!(
        go(&fx, &["deps", "pull"], JSON).json(),
        serde_json::json!({})
    );
}

/// A pull says what upstream withdrew and what it could not check.
#[test]
fn test_a_pull_says_what_upstream_withdrew_and_what_it_could_not_check() {
    let (fx, _) = pulled();
    fx.remotes.set_unreachable(URL, true);
    let unreachable = go(&fx, &["deps", "pull"], TEXT);
    let out = unreachable.ok().out.clone();
    assert!(
        out.contains(&format!(
            "\n{URL} could not be reached, so its dependencies were left exactly as they are ("
        )),
        "{out}"
    );
    assert!(out.contains(&format!("  - kept: {}\n  Nothing is removed on the strength of a remote that could not be read.\n", demo_ref())), "{out}");
    assert!(
        unreachable
            .err
            .contains("ctxloom: warning: fetch file:///srv/origin.git: "),
        "{}",
        unreachable.err
    );
    let json = go(&fx, &["deps", "pull"], JSON).json();
    let unreachable = &json["reconciliation"]["unreachable_remotes"][0];
    assert_eq!(unreachable["url"], URL, "{json}");
    assert_eq!(unreachable["references"][0], demo_ref(), "{json}");
    fx.remotes.set_unreachable(URL, false);
    fx.remotes.delete(
        URL,
        &[
            &format!("{BUNDLES}/demo/bundle.yaml"),
            &format!("{BUNDLES}/demo/fragments/demo-frag.md"),
        ],
    );
    let gone = go(&fx, &["deps", "pull"], TEXT);
    assert!(
        gone.ok().out.ends_with(&format!(
            "\nRemoved 1 dependency(ies) no longer published by their remote:\n  - {}\n  Re-adding them upstream and pulling again restores them; nothing authored here was touched.\n",
            demo_ref()
        )),
        "{}",
        gone.out
    );
}

/// A pull in JSON names what upstream withdrew as the reconciliation's gone references.
#[test]
fn test_a_pull_json_names_what_upstream_withdrew() {
    let (fx, _) = pulled();
    fx.remotes.delete(
        URL,
        &[
            &format!("{BUNDLES}/demo/bundle.yaml"),
            &format!("{BUNDLES}/demo/fragments/demo-frag.md"),
        ],
    );
    let json = go(&fx, &["deps", "pull"], JSON).json();
    assert_eq!(
        json["reconciliation"]["gone_references"],
        serde_json::json!([demo_ref()]),
        "{json}"
    );
}

/// A pull names a part of the closure it could not reach and a constraint that changed.
#[test]
fn test_a_pull_names_a_part_of_the_closure_it_could_not_reach_and_a_changed_constraint() {
    let (fx, sha) = pulled();
    fx.register("gone", "file:///nonexistent/gone");
    let kit = Fixture::reference("file:///nonexistent/gone", "kit");
    fx.content.bundle(
        "project",
        &[
            deps_application::fakes::ENVELOPE,
            (
                "profiles/dev.yaml",
                &format!("bundles:\n  - {}@main\n", demo_ref()),
            ),
            (
                "profiles/orphan.yaml",
                &format!("parents:\n  - {kit}#profiles/p\n"),
            ),
        ],
    );
    let json = go(&fx, &["deps", "pull"], JSON).json();
    assert_eq!(json["incomplete"], true, "{json}");
    assert!(
        json["unreachable_profiles"][0]
            .as_str()
            .is_some_and(|p| p.starts_with(&kit)),
        "{json}"
    );
    assert_eq!(
        json["constraint_changes"][0],
        serde_json::json!({"reference": demo_ref(), "declared": "main", "commit": sha}),
        "{json}"
    );
    let ran = go(&fx, &["deps", "pull"], TEXT);
    let out = ran.ok().out.clone();
    assert!(
        out.contains(&format!(
            "  Lock incomplete: could not reach {kit}; their previous lock entries were kept.\n"
        )),
        "{out}"
    );
    assert!(
        out.contains(&format!("  {}: the manifest now asks for main; the pin stays at {} (resolved from the default branch).\n  Only 'ctxloom deps upgrade' moves a pin: run it to see the change, then 'ctxloom deps upgrade --yes' to apply it.\n", demo_ref(), &sha[..7])),
        "{out}"
    );
}

/// A pull that failed prints its answer first, then exits failed.
#[test]
fn test_a_pull_that_failed_prints_its_answer_first_then_exits_failed() {
    let fx = Fixture::new();
    fx.remotes.serve(URL);
    fx.remotes
        .commit(URL, &[(&format!("{BUNDLES}/demo/note.txt"), "x")]);
    fx.register("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let json = go(&fx, &["deps", "pull"], JSON);
    assert_eq!(json.refused(), ("deps-application-pull-failed", 32));
    let failed = &json.json()["results"][0];
    assert_eq!(failed["state"], "STATE_FAILED", "{failed}");
    // One document: the answer is its value and the failure its error.
    assert_eq!(
        json.document()["error"]["code"],
        "deps-application-pull-failed"
    );
    // The failure is its code and args, not words: the catalog says it where
    // it is read.
    assert_eq!(failed["error"]["code"], "deps-application-not-a-bundle");
    assert!(failed.get("fix").is_none(), "{failed}");
    let ran = go(&fx, &["deps", "pull"], TEXT);
    assert_eq!(ran.refused(), ("deps-application-pull-failed", 32));
    assert!(ran.out.contains("  Failed: 1\n"), "{}", ran.out);
    // A failed row says why, in the catalog's words for its code.
    assert!(
        ran.out.contains(&format!("    - {}: ", demo_ref()))
            && ran.out.contains(": it is not a bundle\n")
            && ran.out.contains(" has no bundle.yaml at "),
        "{}",
        ran.out
    );
    assert!(
        ran.out
            .contains("      fix: check network/auth and retry (ctxloom deps pull)"),
        "{}",
        ran.out
    );
}

/// A pull says what it dropped and pruned.
#[test]
fn test_a_pull_says_what_it_dropped_and_pruned() {
    let (fx, _) = pulled();
    fx.origin("other", "file:///srv/other.git");
    let other = Fixture::reference("file:///srv/other.git", "demo");
    fx.profile("dev", &[&demo_ref(), &other]);
    go(&fx, &["deps", "pull"], JSON).ok();
    fx.profile("dev", &[&demo_ref()]);
    let json = go(&fx, &["deps", "pull"], JSON).json();
    assert_eq!(
        json["removed_references"],
        serde_json::json!([other]),
        "{json}"
    );
    assert_eq!(
        json["pruned_checkouts"],
        serde_json::json!([other]),
        "{json}"
    );
    fx.profile("dev", &[&demo_ref(), &other]);
    go(&fx, &["deps", "pull"], JSON).ok();
    fx.profile("dev", &[&demo_ref()]);
    let out = go(&fx, &["deps", "pull"], TEXT).ok().out.clone();
    assert!(out.contains(&format!("  Removed {other} from the lockfile: nothing this project composes depends on it any more.\n")), "{out}");
    assert!(
        out.contains(&format!(
            "  Pruned the checkout at {other}: the lockfile no longer names its bundle.\n"
        )),
        "{out}"
    );
}

/// `deps check` speaks differently for nothing installed, all current and an update available, in text and JSON.
#[test]
fn test_deps_check_in_its_five_voices() {
    let fx = Fixture::new();
    let nothing = go(&fx, &["deps", "check"], TEXT);
    assert_eq!(
        nothing.ok().out,
        "Nothing is installed, so there is nothing to check.\nInstall this project's closure with: ctxloom deps pull\n"
    );
    assert_eq!(nothing.err, "");
    // OD-40: `CheckDependenciesResponse`; nothing to check is `{}`.
    assert_eq!(
        go(&fx, &["deps", "check"], JSON).json(),
        serde_json::json!({})
    );
    let (fx, sha) = pulled();
    // A whole check lists the outdated and unchecked entries only.
    assert_eq!(
        go(&fx, &["deps", "check"], JSON).json(),
        serde_json::json!({"dependency_count": 1})
    );
    let current = go(&fx, &["deps", "check"], TEXT);
    assert_eq!(current.ok().out, "All items are up to date!\n");
    assert_eq!(current.err, "Checking 1 items for updates...\n");
    let later = fx.remotes.commit(URL, &demo("1.1.0", "two"));
    assert_eq!(
        go(&fx, &["deps", "check"], TEXT).ok().out,
        format!("Found 1 items with updates available:\n\nBundles:\n  {}  (tracking branch default branch)\n    Current: {} \u{2192} Latest: {}\n\nRun 'ctxloom deps upgrade' to advance these pins.\n", demo_ref(), &sha[..7], &later[..7])
    );
    let json = go(&fx, &["deps", "check"], JSON).json();
    let row = &json["checks"][0];
    assert_eq!(
        row["dependency"],
        named(&format!("dependencies/{}", dependency_id(&demo_ref())))
    );
    assert_eq!(row["reference"], demo_ref());
    assert_eq!(row["kind"], "ITEM_KIND_BUNDLE");
    assert_eq!(row["state"], "STATE_OUTDATED");
    assert_eq!(row["commit"], sha);
    assert_eq!(row["latest_commit"], later);
    assert_eq!(row["selector"], "SELECTOR_BRANCH");
    for gone in ["updates", "unchecked", "entries"] {
        assert!(json.get(gone).is_none(), "{gone}: {json}");
    }
    fx.remotes.set_unreachable(URL, true);
    let json = go(&fx, &["deps", "check"], JSON).json();
    let row = &json["checks"][0];
    assert_eq!(row["state"], "STATE_UNCHECKED", "{json}");
    assert_eq!(row["reason"], "UNCHECKED_REASON_NOT_REFRESHED", "{json}");
    assert_eq!(row["url"], URL, "{json}");
    assert_eq!(json["refresh_failures"][0]["url"], URL, "{json}");
    let unreachable = go(&fx, &["deps", "check"], TEXT);
    let out = unreachable.ok().out.clone();
    assert!(
        out.contains(&format!(
            "  {}: not checked \u{2014} {URL} could not be fetched (see warning above)\n",
            demo_ref()
        )),
        "{out}"
    );
    assert!(out.ends_with("No updates found among the entries that could be checked \u{2014} 1 entry(ies) could not be checked (see warnings above).\n"), "{out}");
    assert!(
        unreachable
            .err
            .contains("ctxloom: warning: fetch file:///srv/origin.git: "),
        "{}",
        unreachable.err
    );
}

/// `deps check` describes a version range and says what it could not resolve.
#[test]
fn test_deps_check_describes_a_range_and_says_what_it_could_not_resolve() {
    let (fx, sha) = pulled();
    fx.files.set_lock(&format!(
        "schema_version: 3\nbundles:\n  {}:\n    sha: {sha}\n    url: {URL}\n    requested_version: ^1.0\n    version: v1.0.0\n    kind: version\n",
        demo_ref()
    ));
    let ran = go(&fx, &["deps", "check"], TEXT);
    ran.ok();
    let checked = go(&fx, &["deps", "check"], JSON).json();
    let row = &checked["checks"][0];
    assert_eq!(row["state"], "STATE_UNCHECKED", "{checked}");
    assert_eq!(row["reason"], "UNCHECKED_REASON_UNRESOLVABLE", "{checked}");
    assert_eq!(row["constraint"], "^1.0", "{checked}");
    assert!(
        ran.err.contains("could not resolve \"^1.0\""),
        "{}",
        ran.err
    );
    assert!(
        ran.err.contains("skipping the update check for it"),
        "{}",
        ran.err
    );
    let json = go(&fx, &["deps", "check"], JSON);
    let said: Vec<serde_json::Value> = json.document()["notes"].as_array().unwrap().clone();
    assert!(
        said.iter().any(|w| w["message"]
            .as_str()
            .is_some_and(|t| t.contains("could not resolve"))),
        "{said:?}"
    );
}

/// `deps check` of one reference reports only that reference.
#[test]
fn test_deps_check_of_one_reference() {
    let (fx, sha) = pulled();
    // OD-40: one reference is one `DependencyCheck`, its state three-way.
    let dependency = named(&format!("dependencies/{}", dependency_id(&demo_ref())));
    assert_eq!(
        go(&fx, &["deps", "check", "origin/demo"], JSON).json(),
        serde_json::json!({"checks": [{
            "dependency": dependency,
            "reference": "origin/demo",
            "kind": "ITEM_KIND_BUNDLE",
            "state": "STATE_CURRENT",
            "commit": sha,
            "latest_commit": sha,
        }]})
    );
    assert_eq!(
        go(&fx, &["deps", "check", "origin/demo"], TEXT).ok().out,
        format!("origin/demo is up to date (SHA: {})\n", &sha[..7])
    );
    let later = fx.remotes.commit(URL, &demo("1.1.0", "two"));
    assert_eq!(
        go(&fx, &["deps", "check", &demo_ref()], TEXT).ok().out,
        format!("{} has update available:\n  Current: {}\n  Latest:  {}\n\nRun 'ctxloom deps upgrade' to advance it.\n", demo_ref(), &sha[..7], &later[..7])
    );
    let other = Fixture::reference(URL, "other");
    assert_eq!(
        go(&fx, &["deps", "check", &other], TEXT).ok().out,
        format!("{other} not found in lockfile, checking latest version...\n\nRun 'ctxloom deps upgrade' to advance it.\n")
    );
    let behind = go(&fx, &["deps", "check", &demo_ref()], JSON).json();
    assert_eq!(behind["checks"][0]["state"], "STATE_OUTDATED", "{behind}");
    assert_eq!(behind["checks"][0]["latest_commit"], later, "{behind}");
    let unpinned = go(&fx, &["deps", "check", &other], JSON).json();
    assert_eq!(
        unpinned["checks"][0]["state"], "STATE_NOT_PINNED",
        "{unpinned}"
    );
    assert!(
        unpinned["checks"][0].get("dependency").is_none(),
        "{unpinned}"
    );
    assert!(unpinned["checks"][0].get("commit").is_none(), "{unpinned}");
    assert_eq!(
        go(&fx, &["deps", "check", "demo"], TEXT).refused(),
        ("deps-application-not-remote-reference", 48)
    );
}

/// `deps upgrade` previews without `--yes`, applies with it, and says when there is nothing to upgrade.
#[test]
fn test_deps_upgrade_previews_applies_and_says_when_there_is_nothing() {
    let (fx, sha) = pulled();
    let current = go(&fx, &["deps", "upgrade"], TEXT);
    assert_eq!(current.ok().out, "Everything is up to date.\n");
    assert_eq!(
        current.err,
        "Resolving latest commits for pinned dependencies...\nctxloom: note: nothing was changed: this is a preview. To apply exactly this: ctxloom deps upgrade --yes\n"
    );
    // OD-40: `UpgradeDependenciesResponse`; nothing to move applied nothing.
    let json = go(&fx, &["deps", "upgrade", "-y"], JSON).json();
    assert_eq!(json, serde_json::json!({"applied": true}));
    let later = fx.remotes.commit(URL, &demo("1.1.0", "two edition"));
    // A preview that would move a pin: each move as `PinChange`, and the
    // command that applies it.
    let json = go(&fx, &["deps", "upgrade"], JSON);
    let json = json.would_change().json();
    assert_eq!(
        json["apply_command"], "ctxloom deps upgrade --yes",
        "{json}"
    );
    let change = &json["changes"][0];
    assert_eq!(change["reference"], demo_ref(), "{json}");
    assert_eq!(change["old_commit"], sha, "{json}");
    assert_eq!(change["new_commit"], later, "{json}");
    assert_eq!(
        change["compatibility"], "COMPATIBILITY_COMPATIBLE",
        "{json}"
    );
    assert_eq!(
        change["items"][0],
        serde_json::json!({"kind": "ITEM_KIND_FRAGMENT", "item": "demo-frag", "change": "CHANGE_KIND_MODIFIED"})
    );
    let preview = go(&fx, &["deps", "upgrade"], TEXT);
    assert_eq!(
        preview.would_change().out,
        format!("{}  unversioned -> unversioned  ({} -> {})  [compatible]\n  ~ fragment demo-frag\n  ~ file bundle.yaml\n  ~ file fragments/demo-frag.md\n1 pin(s) would move. Re-run with --yes to apply.\n", demo_ref(), &sha[..7], &later[..7])
    );
    let applied = go(&fx, &["deps", "upgrade", "--yes"], TEXT);
    assert!(
        applied.ok().out.ends_with("Applied 1 pin(s).\n"),
        "{}",
        applied.out
    );
    let json = go(&fx, &["deps", "upgrade", "-y"], JSON).json();
    assert_eq!(json, serde_json::json!({"applied": true}));
}

/// `deps upgrade` names what it drops, what it could not reach, and what is not declared.
#[test]
fn test_deps_upgrade_names_what_it_drops_what_it_could_not_reach_and_what_is_not_declared() {
    let (fx, _) = pulled();
    fx.origin("other", "file:///srv/other.git");
    let other = Fixture::reference("file:///srv/other.git", "demo");
    fx.profile("dev", &[&demo_ref(), &other]);
    go(&fx, &["deps", "pull"], JSON).ok();
    fx.profile("dev", &[&demo_ref()]);
    // OD-40: a dropped pin is `removed_references`, and would change.
    let json = go(&fx, &["deps", "upgrade"], JSON);
    assert_eq!(
        json.would_change().json(),
        serde_json::json!({
            "applied": false,
            "apply_command": "ctxloom deps upgrade --yes",
            "removed_references": [other],
        })
    );
    let preview = go(&fx, &["deps", "upgrade"], TEXT);
    assert_eq!(
        preview.would_change().out,
        format!("Would remove {other} from the lockfile: nothing this project composes depends on it any more.\nEverything is up to date.\n0 pin(s) would move. Re-run with --yes to apply.\n")
    );
    let applied = go(&fx, &["deps", "upgrade", "--yes"], TEXT);
    assert_eq!(
        applied.ok().out,
        format!("Removed {other} from the lockfile: nothing this project composes depends on it any more.\nEverything is up to date.\n")
    );
    fx.remotes.set_unreachable(URL, true);
    let json = go(&fx, &["deps", "upgrade"], JSON).json();
    assert_eq!(json["incomplete"], true, "{json}");
    let incomplete = go(&fx, &["deps", "upgrade"], TEXT);
    assert!(incomplete.ok().out.starts_with("No pins advanced among what could be resolved \u{2014} part of the dependency closure was unreachable this round"), "{}", incomplete.out);
    let empty = Fixture::new();
    assert_eq!(
        go(&empty, &["deps", "upgrade"], JSON).json(),
        serde_json::json!({"applied": false, "nothing_declared": true})
    );
    let nothing = go(&empty, &["deps", "upgrade"], TEXT);
    assert!(nothing.ok().out.starts_with("Nothing to upgrade: no dependencies are declared here, so there was nothing to check and no lockfile was written.\n  If you expected some"), "{}", nothing.out);
    assert!(
        nothing
            .out
            .ends_with("and 'ctxloom init' sets a new project up.\n"),
        "{}",
        nothing.out
    );
}

/// `hold --undo` releases the hold with the same words as a release, and the listing then shows it unheld.
#[test]
fn test_hold_undo_releases_the_hold() {
    let (fx, _) = pulled();
    go(&fx, &["deps", "hold", "origin/demo"], JSON).ok();
    assert_eq!(
        go(&fx, &["deps", "hold", "origin/demo", "--undo"], TEXT)
            .ok()
            .out,
        "Released hold on \"origin/demo\"; the next 'ctxloom deps upgrade' may advance it.\n"
    );
    let listing = go(&fx, &["deps", "list"], JSON).json();
    assert_eq!(listing["dependencies"][0]["held"], false, "{listing}");
}

/// `upgrade <ref>` previews and applies the move of that one pin.
#[test]
fn test_deps_upgrade_of_one_reference_moves_that_pin() {
    let (fx, sha) = pulled();
    let later = fx.remotes.commit(URL, &demo("1.1.0", "two edition"));
    let preview = go(&fx, &["deps", "upgrade", "origin/demo"], TEXT);
    assert!(
        preview
            .would_change()
            .out
            .contains(&format!("({} -> {})", &sha[..7], &later[..7])),
        "{}",
        preview.out
    );
    // OD-40: one reference's preview applies with that reference.
    let json = go(&fx, &["deps", "upgrade", "origin/demo"], JSON);
    assert_eq!(
        json.would_change().json()["apply_command"],
        "ctxloom deps upgrade origin/demo --yes"
    );
    let applied = go(&fx, &["deps", "upgrade", "origin/demo", "--yes"], TEXT);
    assert!(
        applied.ok().out.ends_with("Applied 1 pin(s).\n"),
        "{}",
        applied.out
    );
    assert_eq!(
        go(&fx, &["deps", "upgrade", "origin/typo", "--yes"], TEXT).refused(),
        ("deps-application-nothing-to-hold", 48)
    );
}

/// Check, discover, push and move run git where the caller stands through the daemon, and the verbs only render the messages it answers.
#[test]
fn test_check_discover_push_and_move_render_what_the_daemon_answers() {
    let (daemon, _) = pulled();
    daemon
        .files
        .author("authored", &[("bundle.yaml", "description: d\n")]);
    daemon.origin("team", "file:///srv/team.git");
    daemon.forge.serves(vec![forge_repo(
        "bob",
        "ctxloom-golang",
        10,
        "bob's context",
    )]);
    let go = |line: &[&str], how| go(&daemon, line, how);
    assert_eq!(
        go(&["deps", "check"], TEXT).ok().out,
        "All items are up to date!\n"
    );
    assert_eq!(
        go(&["deps", "check", "origin/demo"], JSON).ok().json()["checks"][0]["state"],
        "STATE_CURRENT"
    );
    assert!(go(&["remote", "discover"], TEXT)
        .ok()
        .out
        .contains("bob/ctxloom-golang"));
    let head = daemon.remotes.head("file:///srv/team.git");
    let pushed = go(&["bundle", "push", "authored", "team"], TEXT);
    assert!(
        pushed
            .ok()
            .out
            .starts_with("Pushed .ctxloom/content/bundles/v2/authored to team\nCommit: "),
        "{}",
        pushed.out
    );
    assert_ne!(daemon.remotes.head("file:///srv/team.git"), head);
    let moved = go(&["bundle", "move", "authored", "--to", "team"], TEXT);
    assert!(
        moved.ok().out.contains("(remote team, commit "),
        "{}",
        moved.out
    );
}

/// `hold` and `hold --undo` say what they did, answer with the Dependency in JSON, and a local bundle or typo is refused as not holdable.
#[test]
fn test_hold_and_hold_undo_say_what_they_did() {
    let (fx, _) = pulled();
    assert_eq!(
        go(&fx, &["deps", "hold", "origin/demo"], TEXT).ok().out,
        "Held \"origin/demo\" at its locked SHA.\n"
    );
    assert_eq!(
        go(&fx, &["deps", "hold", "origin/demo", "--undo"], TEXT)
            .ok()
            .out,
        "Released hold on \"origin/demo\"; the next 'ctxloom deps upgrade' may advance it.\n"
    );
    // `HoldDependencyResponse` and `ReleaseDependencyResponse` hold the
    // Dependency (AIP-136), held or not.
    let held = go(&fx, &["deps", "hold", "origin/demo"], JSON).json();
    assert_eq!(held["dependency"]["reference"], demo_ref());
    assert_eq!(
        held["dependency"]["name"],
        named(&format!("dependencies/{}", dependency_id(&demo_ref())))
    );
    assert_eq!(held["dependency"]["held"], true);
    let released = go(&fx, &["deps", "hold", "origin/demo", "--undo"], JSON).json();
    assert_eq!(released["dependency"]["held"], false, "{released}");
    fx.files.author("mine", &[("bundle.yaml", "v: 1\n")]);
    let local = go(&fx, &["deps", "hold", "mine"], TEXT);
    assert_eq!(local.ok().out, "");
    assert!(local.err.contains("nothing to hold"), "{}", local.err);
    // A local bundle is no dependency: its name is unresolved, and prints
    // as null, never left out (owner ruling 2026-11-14).
    let local = go(&fx, &["deps", "hold", "mine"], JSON);
    let value = local.ok().json();
    assert!(value.get("dependency").is_none(), "{value}");
    assert_eq!(
        value["notices"][0]["code"],
        "deps-application-notice-local-not-tracked"
    );
    assert_eq!(
        go(&fx, &["deps", "hold", "typo"], TEXT).refused(),
        ("deps-application-nothing-to-hold", 48)
    );
}

// ---------------------------------------------------------------- bundle

/// `bundle push` and `bundle move` say where the bundle went.
#[test]
fn test_bundle_push_and_move_say_where_the_bundle_went() {
    let fx = Fixture::new();
    fx.files
        .author("authored", &[("bundle.yaml", "description: d\n")]);
    fx.origin("team", "file:///srv/team.git");
    let pushed = go(
        &fx,
        &["bundle", "push", "authored", "team", "-m", "ship it"],
        TEXT,
    );
    let head = fx.remotes.head("file:///srv/team.git");
    assert_eq!(
        pushed.ok().out,
        format!(
            "Pushed .ctxloom/content/bundles/v2/authored to team\nCommit: {}\n",
            &head[..7]
        )
    );
    // OD-40: `PushBundleResponse`, its outcome a state (AIP-216).
    let json = go(&fx, &["bundle", "push", "authored", "team"], JSON).json();
    let head = fx.remotes.head("file:///srv/team.git");
    assert_eq!(
        json,
        serde_json::json!({
            "bundle": named("bundles/authored"),
            "path": "/p/.ctxloom/content/bundles/v2/authored/bundle.yaml",
            "applied": true,
            "remote": named("remotes/team"),
            "target_path": ".ctxloom/content/bundles/v2/authored",
            "title": "Update bundle: authored",
            "state": "STATE_COMMITTED",
            "size_bytes": json["size_bytes"],
            "commit": head,
        })
    );
    assert!(json["size_bytes"].is_string(), "uint64 is a string: {json}");
    assert_eq!(
        go(&fx, &["bundle", "push", "authored", "team", "--pr"], TEXT).refused(),
        ("deps-application-pull-request-needs-forge", 48)
    );
    fx.register_on("hub", "https://github.com/acme/hub", "github");
    let opened = go(&fx, &["bundle", "push", "authored", "hub", "--pr"], TEXT);
    assert_eq!(
        opened.ok().out,
        "Created pull request: https://github.com/acme/hub/pull/7\n"
    );
    let json = go(&fx, &["bundle", "push", "authored", "hub", "--pr"], JSON).json();
    assert_eq!(json["state"], "STATE_PULL_REQUEST_OPENED");
    assert_eq!(
        json["pull_request_url"],
        "https://github.com/acme/hub/pull/7"
    );
    assert_eq!(json["remote"], named("remotes/hub"));
    assert!(json.get("create_pr").is_none(), "{json}");
    fx.files.directory("other-project");
    let moved = go(
        &fx,
        &["bundle", "move", "authored", "--to", "other-project"],
        TEXT,
    );
    assert_eq!(
        moved.ok().out,
        "Moved /p/.ctxloom/content/bundles/v2/authored/bundle.yaml -> other-project/.ctxloom/content/bundles/v2/authored\n"
    );
    fx.files
        .author("second", &[("bundle.yaml", "description: d\n")]);
    let remote = go(
        &fx,
        &[
            "bundle", "move", "second", "--to", "team", "--force", "-m", "relocate",
        ],
        TEXT,
    );
    let head = fx.remotes.head("file:///srv/team.git");
    let shown = remote.ok().out.clone();
    assert_eq!(
        shown,
        format!("Moved /p/.ctxloom/content/bundles/v2/second/bundle.yaml -> .ctxloom/content/bundles/v2/second (remote team, commit {})\n", &head[..7])
    );
    assert_eq!(
        go(&fx, &["bundle", "move", "ghost", "--to", "team"], JSON).refused(),
        ("deps-application-bundle-not-found", 48)
    );
}

/// `bundle move` in JSON names where the bundle went.
#[test]
fn test_bundle_move_json_names_where_the_bundle_went() {
    let fx = Fixture::new();
    fx.origin("team", "file:///srv/team.git");
    fx.files.directory("other-project");
    fx.files
        .author("third", &[("bundle.yaml", "description: d\n")]);
    // OD-40: `MoveBundleResponse`: to a remote, the bundle under its new
    // name with the commit it landed in; to a directory, where it went.
    let json = go(&fx, &["bundle", "move", "third", "--to", "team"], JSON).json();
    assert_eq!(
        json,
        serde_json::json!({
            "bundle": {
                "name": named("remotes/team/bundles/third"),
                "origin": "ORIGIN_REMOTE",
                "commit": fx.remotes.head("file:///srv/team.git"),
            },
            "path": ".ctxloom/content/bundles/v2/third",
            "source": "/p/.ctxloom/content/bundles/v2/third/bundle.yaml",
            "applied": true,
        })
    );
    fx.files
        .author("fourth", &[("bundle.yaml", "description: d\n")]);
    let json = go(
        &fx,
        &["bundle", "move", "fourth", "--to", "other-project"],
        JSON,
    )
    .json();
    // The other project's bundle this project cannot name: the message
    // holds none, and none is printed.
    assert_eq!(
        json,
        serde_json::json!({
            "path": "other-project/.ctxloom/content/bundles/v2/fourth",
            "source": "/p/.ctxloom/content/bundles/v2/fourth/bundle.yaml",
            "applied": true,
        })
    );
}

// ------------------------------------------------- the envelope's value

// Each verb's document is the message the daemon served, as `ctxloom.v2`
// prints it: `type` names the message, `value` is its proto3 JSON (proto
// field names), nothing rebuilt or left null, nothing taken out of it.

/// The remote read verbs print exactly the messages the daemon served, as `ctxloom.v2` proto3 JSON.
#[test]
fn test_the_remote_reads_print_the_messages_the_daemon_served() {
    let fx = Fixture::new();
    go(&fx, &["remote", "list"], JSON)
        .ok()
        .prints_the_served("ListRemotesResponse");
    fx.register("zeta", "file:///z.git");
    fx.register("alpha", "file:///a.git");
    go(&fx, &["remote", "default", "zeta"], JSON).ok();
    go(&fx, &["remote", "list"], JSON)
        .ok()
        .prints_the_served("ListRemotesResponse");
    fx.origin("origin", URL);
    go(&fx, &["remote", "show", "origin"], JSON)
        .ok()
        .prints_the_served("BrowseRemoteResponse");
}

/// The remote write verbs print exactly the messages the daemon served.
#[test]
fn test_the_remote_writes_print_the_messages_the_daemon_served() {
    let fx = Fixture::new();
    // The clone that failed is a notice, and the notice is in the message.
    let created = go(
        &fx,
        &["remote", "create", "gone", "file:///nonexistent/x.git"],
        JSON,
    );
    created.ok().prints_the_served("CreateRemoteResponse");
    assert!(
        created.json()["notices"][0]["code"].is_string(),
        "{}",
        created.out
    );
    go(
        &fx,
        &["remote", "edit", "gone", "--forge", "git", "--name", "kept"],
        JSON,
    )
    .ok()
    .prints_the_served("UpdateRemoteResponse");
    go(&fx, &["remote", "edit", "kept", "--name", "kept"], JSON)
        .ok()
        .prints_the_served("UpdateRemoteResponse");
    go(&fx, &["remote", "default", "kept"], JSON)
        .ok()
        .prints_the_served("SetDefaultRemoteResponse");
    go(&fx, &["remote", "default", "--unset"], JSON)
        .ok()
        .prints_the_served("SetDefaultRemoteResponse");
    go(&fx, &["remote", "remove", "kept"], JSON)
        .would_change()
        .prints_the_served("DeleteRemoteResponse");
    go(&fx, &["remote", "remove", "kept", "--yes"], JSON)
        .ok()
        .prints_the_served("DeleteRemoteResponse");
}

/// `remote discover` prints the message the daemon served.
#[test]
fn test_remote_discover_prints_the_message_the_daemon_served() {
    let fx = two_repositories();
    go(&fx, &["remote", "discover", "--stars", "5"], JSON)
        .ok()
        .prints_the_served("DiscoverRemotesResponse");
    go(&fx, &["remote", "discover", "--stars", "500"], JSON)
        .ok()
        .prints_the_served("DiscoverRemotesResponse");
}

/// `deps list` and `deps pull` print the messages the daemon served.
#[test]
fn test_deps_list_and_pull_print_the_messages_the_daemon_served() {
    let fx = Fixture::new();
    go(&fx, &["deps", "list"], JSON)
        .ok()
        .prints_the_served("ListDependenciesResponse");
    go(&fx, &["deps", "pull"], JSON)
        .ok()
        .prints_the_served("PullDependenciesResponse");
    let (fx, _) = pulled();
    go(&fx, &["deps", "list"], JSON)
        .ok()
        .prints_the_served("ListDependenciesResponse");
    go(&fx, &["deps", "pull"], JSON)
        .ok()
        .prints_the_served("PullDependenciesResponse");
    go(&fx, &["deps", "pull", "--reinstall"], JSON)
        .ok()
        .prints_the_served("PullDependenciesResponse");
}

/// A pull that failed prints the served message beside its error in one document.
#[test]
fn test_a_pull_that_failed_prints_the_message_the_daemon_served_beside_its_error() {
    let fx = Fixture::new();
    fx.remotes.serve(URL);
    fx.remotes
        .commit(URL, &[(&format!("{BUNDLES}/demo/note.txt"), "x")]);
    fx.register("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let ran = go(&fx, &["deps", "pull"], JSON);
    assert_eq!(ran.refused(), ("deps-application-pull-failed", 32));
    ran.prints_the_served("PullDependenciesResponse");
    assert_eq!(
        ran.document()["error"]["code"],
        "deps-application-pull-failed"
    );
}

/// `deps check` prints the message the daemon served.
#[test]
fn test_deps_check_prints_the_message_the_daemon_served() {
    let (fx, _) = pulled();
    go(&fx, &["deps", "check"], JSON)
        .ok()
        .prints_the_served("CheckDependenciesResponse");
    go(&fx, &["deps", "check", "origin/demo"], JSON)
        .ok()
        .prints_the_served("CheckDependenciesResponse");
    fx.remotes.commit(URL, &demo("1.1.0", "two"));
    go(&fx, &["deps", "check"], JSON)
        .ok()
        .prints_the_served("CheckDependenciesResponse");
    go(&fx, &["deps", "check", &demo_ref()], JSON)
        .ok()
        .prints_the_served("CheckDependenciesResponse");
    go(
        &fx,
        &["deps", "check", &Fixture::reference(URL, "other")],
        JSON,
    )
    .ok()
    .prints_the_served("CheckDependenciesResponse");
}

/// `deps upgrade` and `hold` print the messages the daemon served.
#[test]
fn test_deps_upgrade_and_hold_print_the_messages_the_daemon_served() {
    let (fx, _) = pulled();
    go(&fx, &["deps", "upgrade"], JSON)
        .ok()
        .prints_the_served("UpgradeDependenciesResponse");
    fx.remotes.commit(URL, &demo("1.1.0", "two"));
    go(&fx, &["deps", "upgrade"], JSON)
        .would_change()
        .prints_the_served("UpgradeDependenciesResponse");
    go(&fx, &["deps", "upgrade", "--yes"], JSON)
        .ok()
        .prints_the_served("UpgradeDependenciesResponse");
    go(&fx, &["deps", "hold", "origin/demo"], JSON)
        .ok()
        .prints_the_served("HoldDependencyResponse");
    go(&fx, &["deps", "hold", "origin/demo", "--undo"], JSON)
        .ok()
        .prints_the_served("ReleaseDependencyResponse");
    // A local bundle is no dependency: the message holds none, and the
    // document does not invent a null one.
    fx.files.author("mine", &[("bundle.yaml", "v: 1\n")]);
    let local = go(&fx, &["deps", "hold", "mine"], JSON);
    local.ok().prints_the_served("HoldDependencyResponse");
    assert!(local.json().get("dependency").is_none(), "{}", local.out);
}

/// The bundle verbs print the messages the daemon served.
#[test]
fn test_the_bundle_verbs_print_the_messages_the_daemon_served() {
    let fx = Fixture::new();
    fx.files
        .author("authored", &[("bundle.yaml", "description: d\n")]);
    fx.origin("team", "file:///srv/team.git");
    fx.register_on("hub", "https://github.com/acme/hub", "github");
    go(&fx, &["bundle", "push", "authored", "team"], JSON)
        .ok()
        .prints_the_served("PushBundleResponse");
    go(&fx, &["bundle", "push", "authored", "hub", "--pr"], JSON)
        .ok()
        .prints_the_served("PushBundleResponse");
    fx.files.directory("other-project");
    go(
        &fx,
        &["bundle", "move", "authored", "--to", "other-project"],
        JSON,
    )
    .ok()
    .prints_the_served("MoveBundleResponse");
    fx.files
        .author("second", &[("bundle.yaml", "description: d\n")]);
    go(
        &fx,
        &["bundle", "move", "second", "--to", "team", "--force"],
        JSON,
    )
    .ok()
    .prints_the_served("MoveBundleResponse");
}

// ---------------------------------------------------------------- format

/// A terminal gets text unless a format was asked for, and a pipe gets JSON.
#[test]
fn test_a_terminal_gets_text_unless_a_format_was_asked_for_and_a_pipe_gets_json() {
    let fx = Fixture::new();
    let terminal = How {
        explicit: None,
        terminal: true,
    };
    assert!(go(&fx, &["remote", "list"], terminal)
        .ok()
        .out
        .starts_with("No remotes configured."));
    let piped = How {
        explicit: None,
        terminal: false,
    };
    assert!(go(&fx, &["remote", "list"], piped)
        .ok()
        .out
        .starts_with('{'));
    let asked = How {
        explicit: Some(Format::Json),
        terminal: true,
    };
    assert!(go(&fx, &["remote", "list"], asked)
        .ok()
        .out
        .starts_with('{'));
}

/// The bundle verbs are exactly push and move, and the nouns exactly remote and deps.
#[test]
fn test_the_bundle_verbs_are_these_and_only_these() {
    assert!(is_bundle_verb("push") && is_bundle_verb("move"));
    assert!(!is_bundle_verb("list") && !is_bundle_verb(""));
    let names: Vec<String> = bundle_verbs()
        .iter()
        .map(|c| c.get_name().to_string())
        .collect();
    assert_eq!(names, vec!["push", "move"]);
    let nouns: Vec<String> = nouns().iter().map(|c| c.get_name().to_string()).collect();
    assert_eq!(nouns, vec!["remote", "deps"]);
}

/// Every diagnostic the commands can raise has English words in the catalog.
#[test]
fn test_every_diagnostic_the_commands_raise_has_words() {
    let catalog = Catalog::en_us(&[
        deps_application::EN_US,
        deps_application::DEPS_EN_US,
        angzarr_yaml::EN_US,
        ctxloom_presentation::EN_US,
    ])
    .expect("a catalog");
    for sample in deps_application::diagnostic_samples()
        .iter()
        .chain(deps_application::deps_diagnostic_samples().iter())
    {
        let message = catalog.message(sample.as_ref());
        assert!(
            !message.is_empty() && message != sample.code(),
            "{}: {message}",
            sample.code()
        );
    }
}

fn report() -> v1::CheckDependenciesResponse {
    v1::CheckDependenciesResponse {
        dependency_count: 1,
        ..v1::CheckDependenciesResponse::default()
    }
}

fn update(selector: i32, requested: &str, resolved: &str) -> v1::DependencyCheck {
    v1::DependencyCheck {
        reference: "ref".to_string(),
        kind: v1::ItemKind::Bundle as i32,
        state: v1::dependency_check::State::Outdated as i32,
        commit: "a".repeat(40),
        latest_commit: "b".repeat(40),
        selector,
        constraint: requested.to_string(),
        resolved_version: resolved.to_string(),
        ..v1::DependencyCheck::default()
    }
}

fn check_text(report: &v1::CheckDependenciesResponse) -> String {
    let mut out = Vec::new();
    text::check(&mut out, report).expect("writes");
    String::from_utf8(out).expect("utf-8")
}

/// Entries with no commit are counted in a check's output only when there are some.
#[test]
fn test_entries_with_no_commit_are_counted_only_when_there_are_some() {
    let mut r = report();
    assert_eq!(check_text(&r), "All items are up to date!\n");
    r.skipped_count = 2;
    assert_eq!(
        check_text(&r),
        "Skipped 2 entries with empty SHA (run 'ctxloom deps pull' to clean up)\n\nAll items are up to date!\n"
    );
}

/// An update says what its pin tracks: a branch, a version range with its resolved version, or a sha.
#[test]
fn test_an_update_says_what_its_pin_tracks() {
    use v1::dependency_check::Selector::{Branch, Sha, Version};
    for (selector, requested, resolved, tracks) in [
        (Branch, "", "", "tracking branch default branch"),
        (Branch, "dev", "", "tracking branch dev"),
        (Version, "^1", "", "range ^1"),
        (Version, "^1", "v1.2.0", "range ^1 \u{2192} v1.2.0"),
        (Sha, "", "", "sha"),
    ] {
        let mut r = report();
        r.checks.push(update(selector as i32, requested, resolved));
        assert!(
            check_text(&r).contains(&format!("  ref  ({tracks})\n")),
            "{}: {}",
            selector.as_str_name(),
            check_text(&r)
        );
    }
}

fn writing_hooks() -> FakeRefresh {
    FakeRefresh {
        planned: vec![deps_application::RefreshEngine {
            engine: "claude-code".to_string(),
            wrote: vec!["hooks".to_string()],
            ..deps_application::RefreshEngine::default()
        }],
        ..FakeRefresh::default()
    }
}

/// A pull without `--yes` says what the project refresh would have written and how to apply it.
#[test]
fn test_a_pull_without_yes_says_what_the_refresh_would_have_written() {
    let fx = Fixture::new();
    fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let refresh = writing_hooks();
    let ran = go_refreshing(&fx, &refresh, &["deps", "pull"], TEXT);
    ran.ok();
    assert!(
        ran.out.contains(
            "Project refresh skipped: without --materialize nothing was written into /project."
        ),
        "{}",
        ran.out
    );
    assert!(
        ran.out.contains("claude-code: would write hooks"),
        "{}",
        ran.out
    );
    assert!(
        ran.out.contains("Apply it with 'ctxloom deps pull --materialize', or 'ctxloom project materialize --yes --surface hooks'."),
        "{}",
        ran.out
    );
    assert_eq!(*refresh.asked.lock().unwrap(), [false]);
}

/// In JSON a pull without `--yes` carries the skipped refresh as data.
#[test]
fn test_a_pull_without_yes_carries_the_skipped_refresh_in_json() {
    let fx = Fixture::new();
    fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let ran = go_refreshing(&fx, &writing_hooks(), &["deps", "pull"], JSON);
    ran.ok();
    // OD-40: the refresh skipped, its engine by name, and the command that
    // applies it.
    let json = ran.json();
    let skipped = &json["skipped_refresh"];
    assert_eq!(skipped["target"], "/project");
    assert_eq!(
        skipped["engines"][0],
        serde_json::json!({"engine": named("engines/claude-code"), "written_kinds": ["hooks"]})
    );
    assert_eq!(json["apply_command"], "ctxloom deps pull --materialize");
    assert_eq!(json["results"][0]["state"], "STATE_INSTALLED");
}

/// A pull with `--yes` asks for the refresh write and carries no skipped-refresh note.
#[test]
fn test_a_pull_with_yes_asks_for_the_write_and_carries_no_note() {
    let fx = Fixture::new();
    fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let refresh = writing_hooks();
    let ran = go_refreshing(&fx, &refresh, &["deps", "pull", "--materialize"], TEXT);
    ran.ok();
    assert!(!ran.out.contains("Project refresh skipped"), "{}", ran.out);
    assert_eq!(*refresh.asked.lock().unwrap(), [true]);
    let json = go_refreshing(
        &fx,
        &writing_hooks(),
        &["deps", "pull", "--materialize"],
        JSON,
    );
    assert!(json.json().get("skipped_refresh").is_none());
    assert!(json.json().get("apply_command").is_none());
}

/// A consented refresh that is refused exits 48 as a refusal, yet the pull already landed and its result is still reported.
#[test]
fn test_a_pull_with_yes_whose_refresh_is_refused_exits_20_after_the_pull() {
    let fx = Fixture::new();
    fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    let refresh = FakeRefresh {
        refused: Some("hooks".to_string()),
        ..FakeRefresh::default()
    };
    let ran = go_refreshing(&fx, &refresh, &["deps", "pull", "--materialize"], JSON);
    assert_eq!(ran.refused(), ("deps-application-refresh-aborted", 48));
    assert_eq!(ran.json()["results"][0]["state"], "STATE_INSTALLED");
}
