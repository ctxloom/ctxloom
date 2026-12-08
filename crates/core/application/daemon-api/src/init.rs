//! `InitProject` (step 10c U6, protos.md §4.3): `ctxloom init` is the
//! daemon's write. Its preview asks the questions as needs, every one
//! OPTIONAL (QUESTIONS.md 2): the output folder, the conditional guidance,
//! each shipped companion found on the caller's machine and companions by
//! name. Its apply creates the project's `.ctxloom` as ONE `CreateDirectory`
//! of the tree's root on a NEW checkout stream: the project is named first
//! and the checkout's harp minted and staged with the scaffold (at
//! `state/checkout`), so the stream's name exists before the command; then
//! the tree is made by one atomic operation, recorded done, and its baseline
//! observed. No git is asked or run: the library is git-free (owner,
//! 2026-11-18). A re-run (the directory is there) writes nothing. A retry
//! under the same request id finds its tree's names in its intent and
//! finishes it.
//!
//! Init answers ONE message (owner ruling 2026-11-19, batch 3; ruling 146):
//! the request carries each `--remote` (`remotes`), and the apply registers
//! them as `remote create` registers them, and the companions the answers
//! accepted as `companion add` registers them (`CreateCompanion`, a write of
//! the home's library), after the project is made, each under a request id
//! derived from the init's own (a retry finds each write as it left it). What
//! came of each is in the response (`remotes`, `companions`); one that would
//! not register is said there, never a failure of the init. The interview
//! is a terminal `CreateRun`, as every `ctxloom run`.

use coded_diagnostic::Diagnostic as _;
use daemon_proto::v1;
use daemon_proto::Carries as _;
use init_application::needs::{self, Given};
use library::write::scaffold::Answered;
use library_api::writes::{self, Shape};
use library_api::Site;
use library_application::ProjectInitialized;
use library_checkout::End;
use library_tree::{Evidence, TreeName};
use run_ports::Edge;
use sessions::ProjectName;

use crate::library_writes::{notice_of, Made};
use crate::server::Api;
use daemon_api_contract::{ApiError, ApiRefusal, LibraryWriteRequest};

/// The verb an init's intent is recorded under.
pub(crate) const VERB: &str = "init";

/// `need` as the preview asks it: optional, so an apply that leaves it
/// unanswered takes its suggestion or writes nothing it alone would.
pub(crate) fn need_of(need: &needs::Need) -> v1::Need {
    let kind = match &need.kind {
        needs::Kind::Ask { suggestion } => v1::need::Kind::Ask(v1::Ask {
            text: need.text.clone(),
            suggestion: suggestion.clone(),
            ..v1::Ask::default()
        }),
        needs::Kind::Choose { choices } => v1::need::Kind::Choose(v1::Choose {
            text: need.text.clone(),
            choices: choices.clone(),
            ..v1::Choose::default()
        }),
        needs::Kind::Confirm => v1::need::Kind::Confirm(v1::Confirm {
            text: need.text.clone(),
            ..v1::Confirm::default()
        }),
    };
    v1::Need {
        id: need.id.clone(),
        kind: Some(kind),
        optional: true,
    }
}

/// The companions init offers a project that is (or is not) `rust`, those
/// of the ones it knows of whose programs are `installed`, in the order it
/// knows them; and what it says of the rest: one lead-in saying they are
/// optional, then a hint with each one's install command. Nothing is said
/// when every one it knows of is installed.
pub(crate) fn companion_offers(
    rust: bool,
    installed: impl Fn(&str) -> bool,
) -> (Vec<String>, Vec<v1::Notice>) {
    type Kept = Vec<&'static library::companion::Known>;
    let (present, missing): (Kept, Kept) = library::companion::known(rust)
        .into_iter()
        .partition(|known| installed(known.name));
    let mut notices = Vec::new();
    if !missing.is_empty() {
        notices.push(run_control::client::notice_of(
            &library_application::Notice::CompanionHintsIntro,
        ));
    }
    notices.extend(missing.iter().map(|known| {
        run_control::client::notice_of(&library_application::Notice::CompanionNotInstalled {
            name: known.name.to_string(),
            install: known.install.to_string(),
        })
    }));
    (
        present.iter().map(|known| known.name.to_string()).collect(),
        notices,
    )
}

/// The apply's answers, by need id; an answer of no kind is none.
pub(crate) fn given_of(answers: &[v1::Answer]) -> Vec<(String, Given)> {
    answers
        .iter()
        .filter_map(|answer| {
            let given = match answer.answer.as_ref()? {
                v1::answer::Answer::Text(text) | v1::answer::Answer::Edited(text) => {
                    Given::Text(text.clone())
                }
                v1::answer::Answer::Chosen(word) => Given::Chosen(word.clone()),
                v1::answer::Answer::Confirmed(yes) => Given::Confirmed(*yes),
            };
            Some((answer.need_id.clone(), given))
        })
        .collect()
}

/// `shape` (the scaffold's one create) with the checkout's harp staged in
/// it at `state/checkout`, as the harp's file is written: the stream the
/// tree is recorded on is named by it before the tree exists.
pub(crate) fn with_checkout(shape: Shape, harp: &str) -> Shape {
    match shape {
        Shape::Create { path, mut files } => {
            files.push(ctxloom_ports::Put::file(
                library_tree::CHECKOUT_FILE,
                format!("{harp}\n"),
            ));
            Shape::Create { path, files }
        }
        other => other,
    }
}

/// What a plan shaped for the scaffold: its one create, if it made one.
type PlannedShape = Result<Option<library_api::writes::Shaped>, library_tree::LibraryTreeRejection>;

/// An init's plan: its notices, what the scaffold came to, and what it shaped.
type InitPlan = (
    Vec<v1::Notice>,
    Result<ProjectInitialized, ApiError>,
    PlannedShape,
);

/// The tree an init tried before under the same request id is recorded on:
/// its intent's one create names it.
pub(crate) fn tree_of(known: &library_checkout::Known) -> Option<TreeName> {
    let create = known.intent.steps.first()?.create.as_ref()?;
    TreeName::parse_checkout(&create.name)
}

/// The refusal code of a companion whose program is not on the caller's
/// machine, as `companion add`'s own write names it: read from the write's
/// typed error, so a renamed code cannot leave init matching a stale literal.
fn program_missing_code() -> String {
    use coded_diagnostic::Diagnostic as _;
    library_application::WriteError::CompanionProgramMissing {
        program: String::new(),
        name: String::new(),
        path: String::new(),
    }
    .code()
    .to_string()
}

/// What a companion's write that did not register says in `result`: its
/// program when it is not on the caller's machine, else the failure.
fn companion_refused(result: &mut v1::InitCompanionResult, error: &ApiError) {
    if error_report(error).code() == program_missing_code() {
        result.outcome = "missing".to_string();
        result.program = error_report(error)
            .args()
            .into_iter()
            .find_map(|(name, arg)| match arg {
                coded_diagnostic::Arg::Str(value) if name == "program" => Some(value),
                _ => None,
            })
            .unwrap_or_default();
    } else {
        result.outcome = "failed".to_string();
        result.error = Some(error_notice(error));
    }
}

/// The request id of a write init makes beside the project: derived from
/// the init's own, so a retry of the init finds each write as it left it;
/// none where the init named none.
pub(crate) fn derived_id(request_id: &str, key: &str) -> String {
    match sessions::parse_id(request_id) {
        Ok(namespace) => uuid::Uuid::new_v5(&namespace, key.as_bytes()).to_string(),
        Err(_) => String::new(),
    }
}

/// The companion answers of an apply, as init-application reads them: a
/// confirmed offer is `yes`, a text the by-name question's line.
pub(crate) fn companion_answers(answers: &[v1::Answer]) -> Vec<init_application::Answer> {
    answers
        .iter()
        .map(|answer| init_application::Answer {
            id: answer.need_id.clone(),
            given: match &answer.answer {
                Some(v1::answer::Answer::Confirmed(yes)) => {
                    Some(if *yes { "yes" } else { "no" }.to_string())
                }
                Some(v1::answer::Answer::Text(text)) => Some(text.clone()),
                _ => None,
            },
        })
        .collect()
}

/// What a person is told of `error`: a typed refusal this crate knows in
/// its own words (a declined write is its cause's code and args), anything
/// else the error itself.
pub(crate) fn error_report(error: &ApiError) -> coded_diagnostic::Report {
    if let ApiError::Refused(refused) = error {
        if let Some(rejection) = daemon_api_contract::rejection_of(&refused.refusal) {
            return rejection.report();
        }
    }
    coded_diagnostic::Report::of(error)
}

/// `error` as the notice a result says it in.
pub(crate) fn error_notice(error: &ApiError) -> v1::Notice {
    let report = error_report(error);
    v1::Notice {
        code: report.code().to_string(),
        args: run_control::client::flat_args(&report),
        text: report.to_string(),
    }
}

/// The scaffold's one create as the plan shaped it: an empty one where the
/// plan made none; the plan's own refusal where it was refused.
fn scaffold_shape(
    shaped: Result<Option<library_api::writes::Shaped>, library_tree::LibraryTreeRejection>,
) -> Result<Shape, ApiError> {
    match shaped.map_err(|rejection| ApiError::Refused(crate::library_refusal(&rejection)))? {
        Some(shaped) => Ok(shaped.shape),
        None => Ok(Shape::Create {
            path: String::new(),
            files: Vec::new(),
        }),
    }
}

/// The resource name of the project a checkout `tree` is of.
fn project_of(tree: &TreeName) -> String {
    match tree {
        TreeName::Checkout { project, .. } => project.to_string(),
        TreeName::Home { .. } => unreachable!("an init's tree is a checkout's"),
    }
}

/// What init's apply answers.
fn answered_init(
    initialized: &ProjectInitialized,
    project_id: &str,
    answered: &Answered,
    notices: Vec<v1::Notice>,
) -> v1::InitProjectResponse {
    let written = if initialized.existed || project_id.is_empty() {
        Vec::new()
    } else {
        vec![initialized.app_dir.clone()]
    };
    v1::InitProjectResponse {
        written,
        app_dir: initialized.app_dir.clone(),
        existed: initialized.existed,
        project_id: project_id.to_string(),
        output_dir: answered.output_dir.clone().unwrap_or_default(),
        premised: answered.premised.clone().unwrap_or_default(),
        notices,
        ..v1::InitProjectResponse::default()
    }
}

impl<E: Edge + 'static> Api<E> {
    /// `InitProject`: its preview's needs, or its apply (module docs). A
    /// re-run (the project was there) gives its `.ctxloom/.gitignore`
    /// ctxloom's entries, as a first init's scaffold has them from the start.
    pub(crate) async fn init_project(
        &self,
        request: v1::InitProjectRequest,
    ) -> Result<v1::InitProjectResponse, ApiError> {
        let engine = request.engine.clone();
        let mut done = self.init_with(request.clone(), (&engine, VERB)).await?;
        if done.existed && !request.validate_only {
            let wrote = self
                .library_write(&request, "init gitignore", |library, _, _| {
                    library.gitignore_install()
                })
                .await?;
            let installed = crate::setup_reads::gitignore_installed(&wrote);
            done.gitignore_status = installed.status;
            done.notices.extend(installed.notices);
        }
        Ok(done)
    }

    /// [`Api::init_project`]'s preview or apply, the new project's default
    /// agent on `engine` (empty: claude-code), its intent recorded as
    /// `verb`.
    async fn init_with(
        &self,
        request: v1::InitProjectRequest,
        (engine, verb): (&str, &str),
    ) -> Result<v1::InitProjectResponse, ApiError> {
        let (done, project) = self.init_applied(&request, (engine, verb)).await?;
        if request.validate_only {
            return Ok(done);
        }
        self.registered_after(&request, done, project).await
    }

    /// The scaffold's plan at `site`, taken out of the plan before anything
    /// is awaited: what it says is not `Send`.
    fn init_planned(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
        request: &v1::InitProjectRequest,
        (engine, answered): (&str, &Answered),
    ) -> Result<InitPlan, ApiError> {
        let planned = self.planned(site, !request.validate_only, &|library, _, _| {
            library.project_init(engine, answered)
        })?;
        let notices = planned
            .outcome
            .notices
            .iter()
            .map(run_control::client::notice_of)
            .collect();
        let initialized = planned
            .outcome
            .result
            .map_err(|error| crate::library_reads::read_error(&error));
        Ok((notices, initialized, planned.shaped))
    }

    /// The project's `.ctxloom` as the apply (or the preview) leaves it,
    /// and the project it is of when this call named or found it.
    async fn init_applied(
        &self,
        request: &v1::InitProjectRequest,
        (engine, verb): (&str, &str),
    ) -> Result<(v1::InitProjectResponse, Option<String>), ApiError> {
        self.open()?;
        let (site, _) = self
            .resolve(
                request.target(),
                request.caller_cwd(),
                request.caller_env(),
                request.caller_globals(),
            )
            .await?;
        let chosen = needs::chosen(&given_of(&request.answers));
        let answered = Answered {
            output_dir: chosen.output_dir,
            premised: chosen.premised,
        };
        let (observations, _) = self.observing.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon observes no library".to_string(),
        })?;
        let request_id = request.request_id.clone();
        // Refused before anything is made: every write init derives from the
        // id is keyed by it, and a malformed one keys none of them.
        sessions::request_id(&request_id).map_err(ApiError::request_id_invalid)?;
        let known = (!request_id.is_empty())
            .then(|| observations.known(&request_id))
            .flatten();
        let (mut notices, initialized, shaped) =
            self.init_planned(&site, request, (engine, &answered))?;
        let initialized = initialized?;
        if request.validate_only {
            return Ok((self.previewed(&site, initialized, notices, request)?, None));
        }
        if !initialized.missing.is_empty() {
            return self
                .completed_in_place(
                    request,
                    (engine, &site.at),
                    &answered,
                    (initialized, notices),
                )
                .await;
        }
        let pending = match known.as_ref() {
            Some(known) => match known.end {
                End::Pending { done } => Some((done, known)),
                End::Done => {
                    // Made, its answer lost: answered from its tree's names.
                    let (tree, project_id) = self.named_before(known).await?;
                    let made = ProjectInitialized {
                        existed: false,
                        ..initialized
                    };
                    return Ok((
                        answered_init(&made, &project_id, &answered, notices),
                        Some(project_of(&tree)),
                    ));
                }
                End::Failed | End::Superseded => {
                    return Err(ApiError::Failed {
                        detail: format!(
                            "the init {request_id} was tried before and did not complete"
                        ),
                    });
                }
            },
            None => None,
        };
        if initialized.existed && pending.is_none() {
            return Ok((answered_init(&initialized, "", &answered, notices), None));
        }
        let shape = scaffold_shape(shaped)?;
        let root = site.at.clone();
        let (tree, project_id) = match pending {
            Some((_, known)) => {
                let (tree, project_id) = self.named_before(known).await?;
                (tree, project_id)
            }
            None => self.name_new(observations, &site, request).await?,
        };
        let shape = with_checkout(shape, tree.checkout_harp());
        let made = self
            .create_tree(
                (&tree, &initialized.app_dir, &root),
                (verb, &shape),
                &request_id,
                pending.map(|(done, known)| (done, known.intent.steps.clone())),
            )
            .await?;
        notices.extend(made);
        notices.extend(self.companions_known(&site)?.1);
        let initialized = ProjectInitialized {
            existed: false,
            ..initialized
        };
        Ok((
            answered_init(&initialized, &project_id, &answered, notices),
            Some(project_of(&tree)),
        ))
    }

    /// The project made in the `.ctxloom` a failed command left (its files
    /// `initialized.missing`): named as a clone's is, first, so its files are
    /// written below the project's own tree, never the home's.
    async fn completed_in_place(
        &self,
        request: &v1::InitProjectRequest,
        (engine, root): (&str, &str),
        answered: &Answered,
        (initialized, notices): (ProjectInitialized, Vec<v1::Notice>),
    ) -> Result<(v1::InitProjectResponse, Option<String>), ApiError> {
        let (observations, _) = self.observing.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon observes no library".to_string(),
        })?;
        let (tree, project_id) = self.name_new(observations, root, request).await?;
        let parent = project_of(&tree);
        self.complete_scaffold(request, (&parent, engine), answered, &initialized.missing)
            .await?;
        Ok((
            answered_init(&initialized, &project_id, answered, notices),
            Some(parent),
        ))
    }

    /// Each file of `missing`, written below the `.ctxloom` a failed command
    /// left, under a request id of its own derived from the init's.
    async fn complete_scaffold(
        &self,
        request: &v1::InitProjectRequest,
        (parent, engine): (&str, &str),
        answered: &Answered,
        missing: &[String],
    ) -> Result<(), ApiError> {
        for path in missing {
            let mut one = request.clone();
            one.set_target(parent.to_string());
            one.request_id = derived_id(&request.request_id, &format!("scaffold:{path}"));
            self.library_write(&one, "init complete", |library, _, _| {
                library.scaffold_file(engine, answered, path)
            })
            .await?;
        }
        Ok(())
    }

    /// `done` with what the request registered beside the project (module
    /// docs): the companions its answers accepted (a project made now only),
    /// then each `--remote`, in order, each answered in the message.
    async fn registered_after(
        &self,
        request: &v1::InitProjectRequest,
        mut done: v1::InitProjectResponse,
        project: Option<String>,
    ) -> Result<v1::InitProjectResponse, ApiError> {
        let names = if done.existed {
            Vec::new()
        } else {
            init_application::accepted_companions(&companion_answers(&request.answers))
        };
        let setup = !request.bare && !done.existed;
        if names.is_empty() && request.remotes.is_empty() && !setup {
            return Ok(done);
        }
        let parent = match project {
            Some(project) => project,
            None if ProjectName::parse(request.target()).is_ok() => request.target().to_string(),
            None => self.name_existing(request, &mut done).await?,
        };
        for name in &names {
            let result = self.add_companion(request, &parent, name).await;
            done.companions.push(result);
        }
        for remote in &request.remotes {
            let result = self.add_remote(request, &parent, remote).await;
            done.remotes.push(result);
        }
        if setup {
            self.default_setup(request, &parent, &mut done).await;
        }
        Ok(done)
    }

    /// A project that has its `.ctxloom` and no name yet (a clone's), named
    /// as a new project is (`name_new`, its id minted and registered at the
    /// root) so its remotes have a parent; its id is answered for the client
    /// to bind.
    async fn name_existing(
        &self,
        request: &v1::InitProjectRequest,
        done: &mut v1::InitProjectResponse,
    ) -> Result<String, ApiError> {
        let (observations, _) = self.observing.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon observes no library".to_string(),
        })?;
        let (site, _) = self
            .resolve(
                request.target(),
                request.caller_cwd(),
                request.caller_env(),
                request.caller_globals(),
            )
            .await?;
        let (tree, project_id) = self.name_new(observations, &site, request).await?;
        done.project_id = project_id;
        Ok(project_of(&tree))
    }

    /// The companion `name` registered under `parent` as `companion add`
    /// registers it, and what came of it.
    async fn add_companion(
        &self,
        request: &v1::InitProjectRequest,
        parent: &str,
        name: &str,
    ) -> v1::InitCompanionResult {
        let create = v1::CreateCompanionRequest {
            parent: parent.to_string(),
            companion_id: name.to_string(),
            request_id: derived_id(&request.request_id, &format!("companion:{name}")),
            caller: request.caller.clone(),
            ..v1::CreateCompanionRequest::default()
        };
        let wrote = self
            .library_write(&create, "companion add", |library, flags, apply| {
                library_api::served_writes::create_companion::plan(library, flags, &create, apply)
            })
            .await;
        let mut result = v1::InitCompanionResult {
            name: name.to_string(),
            ..v1::InitCompanionResult::default()
        };
        match wrote {
            Ok(wrote) => {
                let made = library_api::served_writes::create_companion::respond(&create, wrote);
                result.outcome = if made.applied.unwrap_or(false) {
                    "added"
                } else {
                    "already"
                }
                .to_string();
            }
            Err(error) => companion_refused(&mut result, &error),
        }
        result
    }

    /// The remote `remote` registered under `parent` as `remote create`
    /// registers it, and what came of it.
    async fn add_remote(
        &self,
        request: &v1::InitProjectRequest,
        parent: &str,
        remote: &v1::InitRemote,
    ) -> v1::InitRemoteResult {
        let create = v1::CreateRemoteRequest {
            parent: parent.to_string(),
            remote_id: remote.remote_id.clone(),
            remote: Some(v1::Remote {
                url: remote.url.clone(),
                forge: remote.forge.clone(),
                ..Default::default()
            }),
            request_id: derived_id(&request.request_id, &format!("remote:{}", remote.remote_id)),
            caller: request.caller.clone(),
            ..v1::CreateRemoteRequest::default()
        };
        match self.create_remote_write(&create).await {
            Ok(created) => v1::InitRemoteResult {
                remote_id: remote.remote_id.clone(),
                url: created.remote.map_or_else(|| remote.url.clone(), |r| r.url),
                registered: true,
                notices: created.notices,
                ..v1::InitRemoteResult::default()
            },
            Err(error) => v1::InitRemoteResult {
                remote_id: remote.remote_id.clone(),
                url: remote.url.clone(),
                registered: false,
                error: Some(error_notice(&error)),
                ..v1::InitRemoteResult::default()
            },
        }
    }

    /// A preview's answer: the project's `.ctxloom`, whether it is there,
    /// and (it is not) init's needs.
    fn previewed(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
        initialized: ProjectInitialized,
        mut notices: Vec<v1::Notice>,
        request: &v1::InitProjectRequest,
    ) -> Result<v1::InitProjectResponse, ApiError> {
        let ask_runtime = !request.bare && request.runtime.is_empty();
        let asked = if initialized.existed {
            Vec::new()
        } else {
            let (offered, hints) = self.companions_known(site)?;
            notices.extend(hints);
            needs::needs(&offered, ask_runtime)
                .iter()
                .map(need_of)
                .collect()
        };
        Ok(v1::InitProjectResponse {
            app_dir: initialized.app_dir,
            existed: initialized.existed,
            needs: asked,
            notices,
            ..v1::InitProjectResponse::default()
        })
    }

    /// The companions init knows of for the project at the site, as
    /// [`companion_offers`] says: those whose programs are on the caller's
    /// machine, as the site's library looks for them (never run), and what
    /// to say of the rest.
    fn companions_known(
        &self,
        site: &crate::library_reads::ReadSite<'_>,
    ) -> Result<(Vec<String>, Vec<v1::Notice>), ApiError> {
        let rust = !site
            .libraries
            .present_files(&site.at, &site.env, &[library::companion::RUST_MARKER])
            .is_empty();
        let mut on_path: Option<Vec<&'static str>> = None;
        site.libraries.read(&site.at, &site.env, &mut |library| {
            if on_path.is_none() {
                on_path = Some(
                    library::companion::known(true)
                        .iter()
                        .map(|known| known.name)
                        .filter(|name| library.companion_available(&site.flags, name))
                        .collect(),
                );
            }
        })?;
        let on_path = on_path.unwrap_or_default();
        Ok(companion_offers(rust, |name| on_path.contains(&name)))
    }

    /// A new project named: its id the one the root's marker records, else
    /// minted, the project registered at `root` under it unless the registry
    /// already holds that id (as a client's registration names it), and its
    /// checkout's harp minted; the tree it is recorded on, and the id.
    async fn name_new(
        &self,
        observations: &library_api::Observations<E>,
        site: &crate::library_reads::ReadSite<'_>,
        request: &v1::InitProjectRequest,
    ) -> Result<(TreeName, String), ApiError> {
        let root = site.at.as_str();
        let recorded = site.libraries.recorded_project(root, &site.env);
        let project_id = recorded
            .clone()
            .unwrap_or_else(|| observations.fresh_harp());
        // A project the registry already holds is kept as registered: its
        // identity was judged when it was, and a re-registration without
        // the caller's git identity would be refused against it.
        let known = match recorded {
            Some(_) => self.project(&project_id).await?.harp,
            None => String::new(),
        };
        let project_name = match known.is_empty() {
            false => format!("projects/{known}"),
            true => {
                self.resolve_project(v1::ResolveProjectRequest {
                    project_id: project_id.clone(),
                    root: root.to_string(),
                    caller: request.caller.clone(),
                    ..v1::ResolveProjectRequest::default()
                })
                .await?
                .name
            }
        };
        let name = ProjectName::parse(&project_name)
            .map_err(|rejection| crate::server::invalid(&project_name, &rejection))?;
        let checkout = observations.fresh_harp();
        let tree = TreeName::checkout(name, &checkout)
            .map_err(|rejection| crate::server::invalid(&checkout, &rejection))?;
        Ok((tree, project_id))
    }

    /// The tree an init tried before is recorded on, and its project's id
    /// as the daemon's index holds it.
    async fn named_before(
        &self,
        known: &library_checkout::Known,
    ) -> Result<(TreeName, String), ApiError> {
        let tree = tree_of(known).ok_or_else(|| ApiError::Failed {
            detail: "an init's intent names no checkout tree".to_string(),
        })?;
        let TreeName::Checkout { project, .. } = &tree else {
            unreachable!("parse_checkout parses a checkout's tree")
        };
        let (_, project_id) = self.registered_project(project).await?;
        Ok((tree, project_id))
    }

    /// The tree `tree` (its `.ctxloom` at `dir`, its checkout's root
    /// `root`) created whole: its one `CreateDirectory` intended (unless
    /// `pending` holds it already, a retry's), made by one atomic
    /// operation, recorded done, then its baseline observed. What it says.
    async fn create_tree(
        &self,
        (tree, dir, root): (&TreeName, &str, &str),
        (verb, shape): (&str, &Shape),
        request_id: &str,
        pending: Option<(u32, Vec<library_tree::Step>)>,
    ) -> Result<Vec<v1::Notice>, ApiError> {
        let (observations, observers) =
            self.observing.as_ref().ok_or_else(|| ApiError::Failed {
                detail: "this daemon observes no library".to_string(),
            })?;
        let operations = observations.operations().ok_or_else(|| ApiError::Failed {
            detail: "this daemon makes no library write".to_string(),
        })?;
        let scanner = observers.scanner();
        let id = sessions::request_id(request_id).map_err(ApiError::request_id_invalid)?;
        let request_id = id.to_string();
        let evidence = Evidence {
            tree_reads: true,
            plan_rejection: None,
            builtin: false,
        };
        let (start, steps) = match pending {
            Some(pending) => pending,
            None => {
                let intended =
                    writes::intent_of(&tree.to_string(), verb, shape, evidence, &request_id);
                observations
                    .send(writes::command_book(tree, &intended, id.into_bytes()))
                    .await
                    .map_err(|failure| match failure {
                        angzarr_embedded::Failure::Rejected(rejected) => {
                            ApiError::Refused(ApiRefusal::rejected(&rejected))
                        }
                        other => ApiError::failed(other),
                    })?;
                (0, intended.steps(&request_id))
            }
        };
        self.dies_at("intended");
        let made = Made {
            tree,
            dir,
            request_id: &request_id,
        };
        for (at, step) in steps.iter().enumerate().skip(start as usize) {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            self.make_step(
                &made,
                scanner.as_ref(),
                operations.as_ref(),
                (at, step),
                shape,
            )
            .await?;
        }
        let project = match tree {
            TreeName::Checkout { project, .. } => project.clone(),
            TreeName::Home { .. } => unreachable!("an init's tree is a checkout's"),
        };
        let observed = observations
            .observe(scanner.as_ref(), &Site::checkout(project, root))
            .await
            .map_err(|library_api::ReadError::Failed(failure)| {
                ApiError::diagnosed(failure.as_ref())
            })?;
        self.dies_at("done");
        Ok(observed.notices.iter().map(notice_of).collect())
    }
}

#[cfg(test)]
#[path = "init.test.rs"]
mod tests;
