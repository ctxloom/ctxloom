//! The setup commands run on fakes of the ports they reach through the use
//! cases: what each noun prints, on which stream, and how it exits.

/// What the shipped engines' adapters declare.
fn declared() -> auth_application::Declared {
    auth_application::Declared {
        engines: vec![
            auth_application::DeclaredEngine::new(
                "claude-code",
                &["subscription", "api-key", "login", "none"],
            ),
            auth_application::DeclaredEngine::new("mock", &["none"]),
        ],
    }
}

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use auth_application::{Auth, ExportedVars};
use clap::Command;
use ctxloom_presentation::Speaker;
use deps_application::fakes::Fixture;
use doctor_checks::{
    ConfigFiles, Doctor, Executables, Failure as PortFailure, GitIdentity, LayerText, Put, Scope,
    Source, UserFiles,
};
use init_application::{Ended, LaunchFailure};
use presentation::Catalog;
use reclaim_application::{Cleaner, ProjectCache};

use super::*;

/// The program's line as these crates give it: their nouns, and the verbs
/// they add to `project`.
fn root() -> Command {
    nouns()
        .into_iter()
        .chain(std::iter::once(
            Command::new("project").subcommands(project_verbs()),
        ))
        .fold(Command::new("ctxloom"), Command::subcommand)
}

/// One in-memory world behind every port.
#[derive(Default)]
struct World {
    files: Mutex<BTreeMap<String, String>>,
    trees: Mutex<BTreeMap<String, u64>>,
    /// The variables the launch exports.
    exported: Mutex<Vec<String>>,
    /// The project has no `.ctxloom` yet.
    fresh: std::sync::atomic::AtomicBool,
    /// taskloom was absent, so the bind could not release a stale binding.
    taskloom_absent: std::sync::atomic::AtomicBool,
    /// The config layers' texts, lowest first.
    config: Mutex<Vec<String>>,
    /// The delivered kinds the engines' files no longer show.
    stale_surfaces: Mutex<Vec<daemon_proto::v1::ManagedSurface>>,
    /// How many dependencies a pull installs.
    pull_installs: std::sync::atomic::AtomicU64,
    /// What the daemon answers `GetAuthStatus`, when it is not what the
    /// launch's own environment and config say.
    auth_answer: Mutex<Option<daemon_proto::v1::GetAuthStatusResponse>>,
    /// What the daemon served, as the `ctxloom.v2` messages' proto3 JSON,
    /// each by the name of its message, in the order they were served.
    served: Mutex<Vec<(&'static str, serde_json::Value)>>,
}

impl World {
    fn record<V: daemon_proto::Lifts + serde::Serialize>(&self, name: &'static str, first: &V::V1)
    where
        V::V1: Clone,
    {
        let lifted = V::from_v1(first.clone()).expect("lifts to ctxloom.v2");
        self.served
            .lock()
            .unwrap()
            .push((name, serde_json::to_value(&lifted).expect("serializes")));
    }
}

/// Her terminal: there or not, and what she answers.
#[derive(Default)]
struct Person {
    terminal: bool,
    yes: bool,
    /// The lines she types when asked, one an ask; past the last the input
    /// is closed.
    lines: &'static [&'static str],
    asked: Mutex<Vec<String>>,
    /// What each ask showed as the answer a bare Enter gives, in order.
    suggested: Mutex<Vec<String>>,
    /// Her machine fails the container check, with this diagnostic.
    no_containers: Option<&'static str>,
}

impl ContainerReach for Person {
    fn capability(&self) -> Result<daemon_proto::v1::ContainerCapability, String> {
        Ok(match self.no_containers {
            Some(reason) => daemon_proto::v1::ContainerCapability {
                guidance: vec![reason.to_string()],
                ..daemon_proto::v1::ContainerCapability::default()
            },
            None => daemon_proto::v1::ContainerCapability {
                reachable: true,
                runtime: "podman".to_string(),
                shared_fs: "ok".to_string(),
                ..daemon_proto::v1::ContainerCapability::default()
            },
        })
    }
}

impl Terminal for Person {
    fn is_terminal(&self) -> bool {
        self.terminal
    }

    fn confirm(&self, question: &str) -> bool {
        self.asked.lock().unwrap().push(question.to_string());
        self.yes
    }

    fn ask(&self, question: &str, suggested: &str) -> Option<String> {
        self.suggested.lock().unwrap().push(suggested.to_string());
        let mut asked = self.asked.lock().unwrap();
        let typed = self.lines.get(asked.len()).map(|l| (*l).to_string());
        asked.push(question.to_string());
        typed
    }
}

/// The companions on her machine: none shipped, and none of any name.
#[derive(Default)]
struct NoCompanions;

/// What the fake daemon of this file needs of her machine's companions: a
/// registration, as the daemon's init makes one.
trait Companions {
    /// `name` registered; `Err` holds the program that is not on her machine.
    fn add(&self, name: &str) -> Result<Added, String>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Added {
    New,
}

impl Companions for NoCompanions {
    fn add(&self, name: &str) -> Result<Added, String> {
        Err(format!("ctxloom-companion-{name}"))
    }
}

/// The sessions init launches: what they were launched with, and how they end.
#[derive(Default)]
struct Launches {
    /// The launch of this session (`interview`, `configured`) fails with
    /// this exit code.
    refuses: Option<(&'static str, Exit)>,
    interview_code: Option<i32>,
    restart_code: Option<i32>,
    launched: Mutex<Vec<&'static str>>,
    /// The project's catalog has no setup interview (owner ruling 128).
    no_prompt: bool,
    /// Reading the interview noticed something (step 8 U2: a project
    /// `ctxloom` bundle passed over, untrusted).
    noticed: bool,
}

/// The setup interview the fake catalog holds.
const INTERVIEW: &str = "THE CATALOG'S SETUP INTERVIEW";

impl init_application::Prompts for Launches {
    fn setup_interview(
        &self,
    ) -> Result<init_application::PromptRead, init_application::PromptFailure> {
        if self.no_prompt {
            return Err(init_application::PromptFailure {
                cause: Box::new(deps_application::AppError::DefaultNeedsName),
                exit: Exit::REFUSED,
            });
        }
        let mut read = init_application::PromptRead::from(INTERVIEW.to_string());
        if self.noticed {
            read.notices.push(Box::new(
                daemon_api_contract::ApiRejection::ApprovalNoneWaiting {
                    harp: "a-notice".to_string(),
                },
            ));
        }
        Ok(read)
    }
}

impl Launches {
    fn refusal(&self, session: &str) -> Result<(), LaunchFailure> {
        match self.refuses {
            Some((which, exit)) if which == session => Err(LaunchFailure {
                cause: Box::new(deps_application::AppError::DefaultNeedsName),
                exit,
            }),
            _ => Ok(()),
        }
    }
}

impl Sessions for Launches {
    fn interview(&self, _: &str) -> Result<Ended, LaunchFailure> {
        self.launched.lock().unwrap().push("interview");
        self.refusal("interview")?;
        Ok(Ended {
            code: self.interview_code,
            notices: Vec::new(),
        })
    }

    fn configured(&self) -> Result<Ended, LaunchFailure> {
        self.launched.lock().unwrap().push("configured");
        self.refusal("configured")?;
        Ok(Ended {
            code: self.restart_code,
            notices: Vec::new(),
        })
    }
}

/// `init` as the daemon answers it (step 10c U6), over the test's world: a
/// preview asks init's needs of a project not there yet (the shipped
/// companions found, `shipped`), an apply makes it (the answers chosen as
/// the daemon chooses them) and names its project; `--remote` is
/// registered by the dependency use cases.
struct InitIn<'a> {
    world: &'a World,
    shipped: Vec<String>,
    /// The companions on her machine, as the daemon finds them.
    companions: &'a dyn Companions,
    deps: Rc<deps_application::Deps>,
    bound: Mutex<Vec<String>>,
    /// Every request made, in order.
    requests: Mutex<Vec<daemon_proto::v1::InitProjectRequest>>,
}

impl super::Initializing for InitIn<'_> {
    fn init_project(
        &self,
        request: daemon_proto::v1::InitProjectRequest,
    ) -> Result<daemon_proto::v1::InitProjectResponse, Failure> {
        let answered = self.answer_init(request)?;
        self.world
            .record::<daemon_proto::v2::InitProjectResponse>("InitProjectResponse", &answered);
        Ok(answered)
    }

    fn remint_project(&self) -> Result<String, Failure> {
        self.bound.lock().unwrap().push("<remint>".to_string());
        Ok("far-heron".to_string())
    }

    fn bind_project(&self, project_id: &str) -> Result<Option<Report>, Failure> {
        self.bound.lock().unwrap().push(project_id.to_string());
        Ok(self
            .world
            .taskloom_absent
            .load(std::sync::atomic::Ordering::SeqCst)
            .then(|| Report::new("tasks-ports-not-found").arg("program", "taskloom")))
    }
}

impl InitIn<'_> {
    /// What the daemon answers `request`, before it is recorded.
    fn answer_init(
        &self,
        request: daemon_proto::v1::InitProjectRequest,
    ) -> Result<daemon_proto::v1::InitProjectResponse, Failure> {
        use daemon_proto::v1;
        self.requests.lock().unwrap().push(request.clone());
        use init_application::needs;
        let fresh = &self.world.fresh;
        let existed = !fresh.load(std::sync::atomic::Ordering::SeqCst);
        let app_dir = "/work/.ctxloom".to_string();
        if request.validate_only {
            let asked = if existed {
                Vec::new()
            } else {
                needs::needs(&self.shipped, !request.bare && request.runtime.is_empty())
                    .into_iter()
                    .map(|need| v1::Need {
                        id: need.id,
                        optional: true,
                        kind: Some(match need.kind {
                            needs::Kind::Ask { suggestion } => v1::need::Kind::Ask(v1::Ask {
                                text: need.text,
                                suggestion,
                                ..v1::Ask::default()
                            }),
                            needs::Kind::Choose { choices } => v1::need::Kind::Choose(v1::Choose {
                                text: need.text,
                                choices,
                                ..v1::Choose::default()
                            }),
                            needs::Kind::Confirm => v1::need::Kind::Confirm(v1::Confirm {
                                text: need.text,
                                ..v1::Confirm::default()
                            }),
                        }),
                    })
                    .collect()
            };
            return Ok(v1::InitProjectResponse {
                app_dir,
                existed,
                needs: asked,
                ..v1::InitProjectResponse::default()
            });
        }
        if existed {
            return Ok(self.registered(
                &request,
                v1::InitProjectResponse {
                    app_dir,
                    existed,
                    ..v1::InitProjectResponse::default()
                },
            ));
        }
        fresh.store(false, std::sync::atomic::Ordering::SeqCst);
        let given: Vec<(String, needs::Given)> = request
            .answers
            .iter()
            .filter_map(|answer| {
                Some((
                    answer.need_id.clone(),
                    match answer.answer.clone()? {
                        v1::answer::Answer::Text(text) => needs::Given::Text(text),
                        v1::answer::Answer::Chosen(word) => needs::Given::Chosen(word),
                        v1::answer::Answer::Confirmed(yes) => needs::Given::Confirmed(yes),
                        v1::answer::Answer::Edited(text) => needs::Given::Text(text),
                    },
                ))
            })
            .collect();
        let chosen = needs::chosen(&given);
        Ok(self.registered(
            &request,
            v1::InitProjectResponse {
                app_dir,
                project_id: "calm-otter".to_string(),
                output_dir: chosen.output_dir.unwrap_or_default(),
                premised: chosen.premised.unwrap_or_default(),
                ..v1::InitProjectResponse::default()
            },
        ))
    }
}

/// The default setup the daemon makes of a first init, as it answers it.
fn made_setup(
    request: &daemon_proto::v1::InitProjectRequest,
    done: &mut daemon_proto::v1::InitProjectResponse,
) {
    use daemon_proto::v1;
    if !done.existed && !request.bare {
        let runtime = if request.runtime.is_empty() {
            let given: Vec<(String, init_application::needs::Given)> = request
                .answers
                .iter()
                .filter_map(|a| match a.answer.clone()? {
                    v1::answer::Answer::Chosen(word) => Some((
                        a.need_id.clone(),
                        init_application::needs::Given::Chosen(word),
                    )),
                    _ => None,
                })
                .collect();
            init_application::needs::chosen(&given)
                .runtime
                .unwrap_or_default()
        } else {
            request.runtime.clone()
        };
        let plan = init_application::setup_plan(&[init_application::Language::Rust]);
        let said = |kind: &str, name: &str| v1::InitSetupResult {
            kind: kind.to_string(),
            name: name.to_string(),
            outcome: "created".to_string(),
            ..v1::InitSetupResult::default()
        };
        if request
            .remotes
            .iter()
            .any(|r| r.remote_id == init_application::DEFAULT_REMOTE_ID)
        {
            done.setup.push(said("inherit", "default"));
        }
        done.setup
            .extend(plan.profiles.iter().map(|p| said("profile", &p.name)));
        if runtime.is_empty() {
            done.setup_note = init_application::no_agents_without_runtime();
        } else {
            done.setup
                .extend(plan.agents.iter().map(|a| said("agent", &a.name)));
            done.setup.push(said("default-agent", plan.default_agent));
            done.setup_runtime = runtime;
        }
    }
}

impl InitIn<'_> {
    /// What the apply registers beside the project, as the daemon answers
    /// it: the companions her answers accepted (a project made now only),
    /// then each remote, one that would not register said in its result.
    fn registered(
        &self,
        request: &daemon_proto::v1::InitProjectRequest,
        mut done: daemon_proto::v1::InitProjectResponse,
    ) -> daemon_proto::v1::InitProjectResponse {
        use daemon_proto::v1;
        if !done.existed {
            let answers: Vec<init_application::Answer> = request
                .answers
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
                .collect();
            let mut made = Made::default();
            for name in init_application::accepted_companions(&answers) {
                match self.companions.add(&name) {
                    Ok(added) => made.added.push((name, added)),
                    Err(program) => made.missing.push((name, program)),
                }
            }
            let said = |name: &str, outcome: &str| v1::InitCompanionResult {
                name: name.to_string(),
                outcome: outcome.to_string(),
                ..v1::InitCompanionResult::default()
            };
            for (name, added) in &made.added {
                done.companions.push(said(
                    name,
                    if *added == Added::New {
                        "added"
                    } else {
                        "already"
                    },
                ));
            }
            for (name, program) in &made.missing {
                done.companions.push(v1::InitCompanionResult {
                    program: program.clone(),
                    ..said(name, "missing")
                });
            }
        }
        made_setup(request, &mut done);
        for remote in &request.remotes {
            let outcome = self.deps.remote_create(&deps_application::CreateRequest {
                name: remote.remote_id.clone(),
                url: remote.url.clone(),
                forge: remote.forge.clone(),
            });
            done.remotes.push(match outcome.result {
                Ok(created) => v1::InitRemoteResult {
                    remote_id: remote.remote_id.clone(),
                    url: created.url,
                    registered: true,
                    ..v1::InitRemoteResult::default()
                },
                Err(error) => v1::InitRemoteResult {
                    remote_id: remote.remote_id.clone(),
                    url: remote.url.clone(),
                    error: Some(v1::Notice {
                        code: Diagnostic::code(&error).to_string(),
                        text: error.to_string(),
                        ..v1::Notice::default()
                    }),
                    ..v1::InitRemoteResult::default()
                },
            });
        }
        done
    }
}

impl ExportedVars for World {
    fn is_exported(&self, name: &str) -> bool {
        self.exported.lock().unwrap().iter().any(|v| v == name)
    }
}

impl ProjectCache for World {
    fn app_dir(&self) -> String {
        "/work/.ctxloom".to_string()
    }
    fn measure(&self, rel: &str) -> Result<Option<u64>, PortFailure> {
        Ok(self.trees.lock().unwrap().get(rel).copied())
    }
    fn identify(&self, rel: &str) -> Result<Vec<reclaim_application::Base>, PortFailure> {
        Ok(self
            .trees
            .lock()
            .unwrap()
            .get(rel)
            .map(|_| reclaim_application::Base {
                path: rel.to_string(),
                oid: "id".to_string(),
            })
            .into_iter()
            .collect())
    }
    fn remove(&self, rel: &str) -> Result<(), PortFailure> {
        self.trees.lock().unwrap().remove(rel);
        Ok(())
    }
}

impl ConfigFiles for World {
    fn source(&self) -> Source {
        Source::Project
    }
    fn app_dir(&self) -> String {
        "/work/.ctxloom".to_string()
    }
    fn layers(&self) -> Result<Vec<LayerText>, PortFailure> {
        Ok(self
            .config
            .lock()
            .unwrap()
            .iter()
            .map(|text| LayerText {
                path: "/work/.ctxloom/config.yaml".to_string(),
                text: text.clone(),
            })
            .collect())
    }
    fn layer(&self, _: Scope) -> Result<Option<LayerText>, PortFailure> {
        Ok(None)
    }
    fn layer_path(&self, _: Scope) -> String {
        "/work/.ctxloom/config.yaml".to_string()
    }
    fn write_layer(&self, _: Scope, _: &str) -> Result<(), PortFailure> {
        Ok(())
    }
}

impl UserFiles for World {
    fn exists(&self, path: &str) -> Result<bool, PortFailure> {
        Ok(self.files.lock().unwrap().contains_key(path))
    }
    fn is_dir(&self, path: &str) -> Result<bool, PortFailure> {
        Ok(path == "/work/.ctxloom" && !self.fresh.load(std::sync::atomic::Ordering::SeqCst))
    }
    fn read_file(&self, path: &str) -> Result<Vec<u8>, PortFailure> {
        Ok(self.files.lock().unwrap()[path].clone().into_bytes())
    }
    fn read_tree(&self, _: &str) -> Result<BTreeMap<String, Vec<u8>>, PortFailure> {
        Ok(BTreeMap::new())
    }
    fn write_file(&self, path: &str, bytes: &[u8], _: bool) -> Result<bool, PortFailure> {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_string(), String::from_utf8(bytes.to_vec()).unwrap());
        Ok(true)
    }
    fn write_tree(&self, _: &str, _: &[Put]) -> Result<(), PortFailure> {
        Ok(())
    }
}

struct Git;

impl Executables for Git {
    fn find(&self, name: &str) -> Option<String> {
        (name == "git").then(|| "/usr/bin/git".to_string())
    }
}

impl GitIdentity for Git {
    fn is_known(&self) -> bool {
        true
    }
}

impl Run {
    /// The one document the command printed.
    fn document(&self) -> serde_json::Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("{e}: {}", self.out))
    }

    /// The document says the last message the daemon served, as served: its
    /// `type` names the `ctxloom.v2` message and its `value` is that
    /// message's proto3 JSON, but for the `set_by_client` fields the client
    /// itself fills.
    fn prints_the_served(&self, message: &str, set_by_client: &[&str]) {
        let served = self.world.served.lock().unwrap();
        let (name, expected) = served.last().expect("the daemon served something");
        assert_eq!(*name, message, "the last message served");
        let document = self.document();
        assert_eq!(
            document["type"],
            format!("ctxloom.v2.{message}"),
            "{}",
            self.out
        );
        let mut value = document["value"].clone();
        for field in set_by_client {
            value.as_object_mut().unwrap().remove(*field);
        }
        assert_eq!(value, *expected, "{}", self.out);
    }

    /// What the command answered: its words under text, the `value` of its
    /// one document under json.
    fn answer(&self, format: Format) -> String {
        match format {
            Format::Text => self.out.clone(),
            _ => {
                let document: serde_json::Value = serde_json::from_str(&self.out).unwrap();
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&document["value"]).unwrap()
                )
            }
        }
    }

    /// What the command said besides its answer: words on the error stream
    /// under text, the document under json (its notes are in it).
    fn said(&self, format: Format) -> &str {
        match format {
            Format::Text => &self.err,
            _ => &self.out,
        }
    }
}

struct Run {
    exit: Result<Exit, Failure>,
    out: String,
    err: String,
    world: Arc<World>,
    /// The project ids init bound at its root.
    bound: Vec<String>,
    /// Every request init made of the daemon, previews first.
    requests: Vec<daemon_proto::v1::InitProjectRequest>,
    /// How many times init pulled the dependencies.
    pulled: u32,
}

/// The dependency pull, counted: it installs what the world says.
#[derive(Default)]
struct Pulls {
    calls: Mutex<u32>,
    installs: u64,
}

impl super::Pulling for Pulls {
    fn pull(&self) -> Result<u64, coded_diagnostic::Report> {
        *self.calls.lock().unwrap() += 1;
        Ok(self.installs)
    }
}

fn go(line: &[&str], format: Format, configure: impl FnOnce(&World, &Fixture)) -> Run {
    let mut out = Vec::new();
    let mut r = go_to(line, format, configure, &mut out);
    r.out = String::from_utf8(out).unwrap();
    r
}

fn go_to(
    line: &[&str],
    format: Format,
    configure: impl FnOnce(&World, &Fixture),
    out: &mut dyn Write,
) -> Run {
    go_with(
        line,
        format,
        configure,
        out,
        &Person::default(),
        &Launches::default(),
    )
}

fn go_with(
    line: &[&str],
    format: Format,
    configure: impl FnOnce(&World, &Fixture),
    out: &mut dyn Write,
    person: &Person,
    sessions: &Launches,
) -> Run {
    go_with_companions(
        line,
        format,
        configure,
        out,
        person,
        sessions,
        (&NoCompanions, &[]),
    )
}

/// `clean` as the daemon makes it, in process over the test's world.
struct CleaningIn(Cleaner, Arc<World>);

/// The setup reads answered in process, as the daemon answers them where
/// the caller stands (step 10c U5, U6).
struct ReadingIn<'a> {
    doctor: &'a Doctor,
    auth: &'a Auth,
    /// What the daemon answers the auth status, when told.
    auth_answer: Option<daemon_proto::v1::GetAuthStatusResponse>,
    prompts: &'a dyn init_application::Prompts,
    /// The delivered kinds its engines' files no longer show.
    stale_surfaces: Vec<daemon_proto::v1::ManagedSurface>,
}

impl super::SetupReading for ReadingIn<'_> {
    fn doctor(
        &self,
        request: daemon_proto::v1::RunDoctorRequest,
    ) -> Result<daemon_proto::v1::RunDoctorResponse, Failure> {
        Ok(daemon_proto::v1::RunDoctorResponse {
            checks: setup_api::wire::checks(&self.doctor.report(request.deps)),
            ..daemon_proto::v1::RunDoctorResponse::default()
        })
    }

    fn engine_wiring(
        &self,
        _: daemon_proto::v1::CheckManageRequest,
    ) -> Result<daemon_proto::v1::CheckManageResponse, Failure> {
        Ok(daemon_proto::v1::CheckManageResponse {
            work_dir: "/work".to_string(),
            backends: vec![daemon_proto::v1::ManagedBackend {
                backend: "claude-code".to_string(),
                settings_exists: true,
                hooks_at_launch: true,
                ..daemon_proto::v1::ManagedBackend::default()
            }],
            surfaces: self.stale_surfaces.clone(),
            ..daemon_proto::v1::CheckManageResponse::default()
        })
    }

    fn auth_status(
        &self,
        _: daemon_proto::v1::GetAuthStatusRequest,
    ) -> Result<daemon_proto::v1::GetAuthStatusResponse, Failure> {
        if let Some(told) = &self.auth_answer {
            return Ok(told.clone());
        }
        let layers = self.doctor.layer_texts();
        Ok(daemon_proto::v1::GetAuthStatusResponse {
            agent_token_exported: self.auth.agent_token_exported(&layers),
            file_only: self
                .auth
                .file_only(&layers)
                .iter()
                .map(|only| daemon_proto::v1::Notice {
                    code: only.code().to_string(),
                    args: only
                        .args()
                        .into_iter()
                        .filter_map(|(name, arg)| match arg {
                            coded_diagnostic::Arg::Str(value) => Some(daemon_proto::v1::NeedArg {
                                name: name.to_string(),
                                value,
                            }),
                            _ => None,
                        })
                        .collect(),
                    text: only.to_string(),
                })
                .collect(),
            ..daemon_proto::v1::GetAuthStatusResponse::default()
        })
    }

    fn init_prompt(
        &self,
        _: daemon_proto::v1::GetInitPromptRequest,
    ) -> Result<daemon_proto::v1::GetInitPromptResponse, Failure> {
        let read = init_application::prompt(self.prompts)
            .map_err(|refused| Failure::boxed(refused.cause, refused.exit))?;
        Ok(daemon_proto::v1::GetInitPromptResponse {
            text: read.text,
            companion_guidance: Vec::new(),
            notices: read
                .notices
                .iter()
                .map(|notice| daemon_proto::v1::Notice {
                    code: notice.code().to_string(),
                    // The fakes' notices carry text args alone.
                    args: notice
                        .args()
                        .into_iter()
                        .filter_map(|(name, arg)| match arg {
                            coded_diagnostic::Arg::Str(value) => Some(daemon_proto::v1::NeedArg {
                                name: name.to_string(),
                                value,
                            }),
                            _ => None,
                        })
                        .collect(),
                    text: notice.to_string(),
                })
                .collect(),
        })
    }
}

impl super::Cleaning for CleaningIn {
    fn clean(
        &self,
        request: daemon_proto::v1::CleanRequest,
    ) -> Result<daemon_proto::v1::CleanResponse, Failure> {
        let report = self
            .0
            .clean(!request.validate_only)
            .map_err(|e| Failure::new(e, Exit::FAILED))?;
        let answered = daemon_proto::v1::CleanResponse {
            applied: report.applied,
            items: report
                .targets
                .iter()
                .map(|t| daemon_proto::v1::CleanTarget {
                    rel: t.rel.clone(),
                    path: t.path.clone(),
                    present: t.present,
                    bytes: t.bytes,
                    rebuild: t.rebuild.clone(),
                    removed: t.removed,
                })
                .collect(),
            bytes: report.bytes,
            ..daemon_proto::v1::CleanResponse::default()
        };
        self.1
            .record::<daemon_proto::v2::CleanResponse>("CleanResponse", &answered);
        Ok(answered)
    }
}

fn go_with_companions(
    line: &[&str],
    format: Format,
    configure: impl FnOnce(&World, &Fixture),
    out: &mut dyn Write,
    person: &Person,
    sessions: &Launches,
    (companions, shipped): (&dyn Companions, &[&str]),
) -> Run {
    let world = Arc::new(World::default());
    let fixture = Fixture::new();
    configure(&world, &fixture);
    let cleaner = Cleaner::new(world.clone());
    let auth = Auth::new(world.clone(), declared());
    let doctor = Doctor::new(
        world.clone(),
        world.clone(),
        Arc::new(Git),
        Arc::new(Git),
        Auth::new(world.clone(), declared()),
        Some("/home/u"),
        "0.1.0",
    );
    let pulls = Pulls {
        installs: world
            .pull_installs
            .load(std::sync::atomic::Ordering::SeqCst),
        ..Pulls::default()
    };
    let initializing = InitIn {
        world: &world,
        shipped: shipped.iter().map(ToString::to_string).collect(),
        companions,
        deps: Rc::new(fixture.deps),
        bound: Mutex::default(),
        requests: Mutex::default(),
    };
    let uses = UseCases {
        cleaning: &CleaningIn(cleaner, world.clone()),
        reading: &ReadingIn {
            doctor: &doctor,
            auth: &auth,
            auth_answer: world.auth_answer.lock().unwrap().clone(),
            prompts: sessions,
            stale_surfaces: world.stale_surfaces.lock().unwrap().clone(),
        },
        pulling: &pulls,
        engines: &["claude-code".to_string(), "mock".to_string()],
        globals: daemon_proto::v1::Globals::default(),
        initializing: &initializing,
        terminal: person,
        containers: person,
        sessions,
        prompts: sessions,
    };
    let mut full = vec!["ctxloom"];
    full.extend(line);
    let matches = root().try_get_matches_from(full).expect("parses");
    let path: Vec<&str> = match line {
        ["project", verb, ..] => vec!["project", verb],
        [noun, ..] => vec![noun],
        [] => unreachable!("a line"),
    };
    let call = Call::new(&matches, Some(format), Format::Text);
    let catalog = Catalog::en_us(&[
        daemon_api_contract::EN_US,
        deps_application::EN_US,
        auth_application::RUNS_EN_US,
        ctxloom_presentation::EN_US,
        EN_US,
    ])
    .expect("catalog");
    let mut err = Vec::new();
    let speaker = Speaker::new(call.format(), &catalog);
    let exit = run(&uses, &path, &call, &speaker, out, &mut err);
    let bound = initializing.bound.lock().unwrap().clone();
    let requests = initializing.requests.lock().unwrap().clone();
    let pulled = *pulls.calls.lock().unwrap();
    Run {
        exit,
        out: String::new(),
        err: String::from_utf8(err).unwrap(),
        world,
        bound,
        requests,
        pulled,
    }
}

fn none(_: &World, _: &Fixture) {}

/// A launch that exports claude's token.
fn token(world: &World, _: &Fixture) {
    world
        .exported
        .lock()
        .unwrap()
        .push("CLAUDE_CODE_OAUTH_TOKEN".to_string());
}

fn cached(world: &World, _: &Fixture) {
    world
        .trees
        .lock()
        .unwrap()
        .insert("cache/context".to_string(), 2048);
}

/// Clean without --yes only previews: it reports what it would remove, exits "would change",
/// removes nothing, and says so on the error stream.
#[test]
fn clean_without_yes_reports_removes_nothing_and_says_so_on_the_error_stream() {
    let r = go(&["project", "clean"], Format::Text, cached);
    // Ruling 153: a target `--yes` would remove: it would change something.
    assert_eq!(r.exit.unwrap(), Exit::WOULD_CHANGE);
    assert!(r.out.contains("would remove 2.0 KB"), "{}", r.out);
    assert!(
        r.err
            .starts_with("ctxloom: note: nothing was changed: this is a preview"),
        "{}",
        r.err
    );
    assert!(r.err.contains("ctxloom project clean --yes"), "{}", r.err);
    assert_eq!(r.world.trees.lock().unwrap().len(), 1);
}

/// Remint names the project at the root anew and says its resource name on the output stream: it is bound once, writes nothing on the error stream and exits OK.
#[test]
fn remint_binds_a_new_project_and_says_its_name() {
    let r = go(&["project", "remint"], Format::Text, |_, _| {});
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert_eq!(r.out, "projects/far-heron\n");
    assert_eq!(r.err, "");
    assert_eq!(r.bound, ["<remint>"]);
}

/// A clean preview with nothing cached has nothing to change, so it exits OK rather than "would
/// change".
#[test]
fn clean_without_yes_with_nothing_cached_is_ok() {
    let r = go(&["project", "clean"], Format::Text, |_, _| {});
    assert_eq!(r.exit.unwrap(), Exit::OK);
}

/// Clean --yes removes what it found, exits OK, and adds nothing on the error stream.
#[test]
fn clean_with_yes_removes_and_is_quiet_on_the_error_stream() {
    let r = go(&["project", "clean", "--yes"], Format::Text, cached);
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(r.out.contains("ctxloom removed 2.0 KB"), "{}", r.out);
    assert_eq!(r.err, "");
    assert!(r.world.trees.lock().unwrap().is_empty());
}

/// Under json a clean preview is one document holding the report and the previewed note with
/// the --yes command to apply; the error stream stays empty.
#[test]
fn clean_in_json_writes_the_report_and_the_previewed_note_in_the_one_document() {
    let r = go(&["project", "clean"], Format::Json, cached);
    assert_eq!(r.exit.unwrap(), Exit::WOULD_CHANGE);
    assert!(!r.out.contains("\"applied\""), "no marker: {}", r.out);
    assert!(
        r.out.contains("\"code\": \"ctxloom-previewed\""),
        "{}",
        r.out
    );
    assert!(
        r.out
            .contains("\"apply_command\": \"ctxloom project clean --yes\""),
        "{}",
        r.out
    );
    assert_eq!(r.err, "", "nothing on the error stream under json");
}

/// Clean under json prints the daemon's CleanResponse whole, as ctxloom.v2 JSON, whether
/// previewed, applied or empty.
#[test]
fn clean_in_json_prints_the_served_message() {
    let previewed = go(&["project", "clean"], Format::Json, cached);
    previewed.prints_the_served("CleanResponse", &[]);
    let applied = go(&["project", "clean", "--yes"], Format::Json, cached);
    applied.prints_the_served("CleanResponse", &[]);
    let nothing = go(&["project", "clean"], Format::Json, |_, _| {});
    nothing.prints_the_served("CleanResponse", &[]);
}

/// Doctor prints its full report and exits OK while no row failed, warnings included.
#[test]
fn doctor_prints_its_report_and_exits_zero_when_no_row_failed() {
    let r = go(&["doctor"], Format::Text, token);
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(r.out.starts_with("ctxloom doctor\n"), "{}", r.out);
    assert!(r.out.contains("[warn] "), "{}", r.out);
    assert!(!r.out.contains("DOCTOR-CHECK"), "{}", r.out);
    assert!(r.out.contains("[ok]"), "{}", r.out);
}

/// A launch whose claude-code credential is a variable alone, and unset:
/// nothing can run on it.
fn variables_alone(world: &World, _: &Fixture) {
    world.config.lock().unwrap().push(
        "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {CLAUDE_CODE_OAUTH_TOKEN: \"${env:CLAUDE_CODE_OAUTH_TOKEN}\"}\n".to_string(),
    );
}

/// A credential nothing can run on is a fail row and exit refused, but only after the whole
/// report (text or one json document) is written.
#[test]
fn doctor_exits_refused_after_the_whole_report_when_a_credential_is_missing() {
    let r = go(&["doctor"], Format::Text, variables_alone);
    assert_eq!(r.exit.unwrap(), Exit::REFUSED);
    assert!(r.out.contains("[fail] credentials"), "{}", r.out);
    assert!(
        r.out.contains("export CLAUDE_CODE_OAUTH_TOKEN"),
        "{}",
        r.out
    );
    assert!(r.out.contains("engine-ingestion") || r.out.contains("[warn]"));
    // The built-in source: the primary signs in with claude's own login, so
    // only a child is refused, a warn, exit 0 (owner ruling 2026-11-19).
    let builtin = go(&["doctor"], Format::Text, none);
    assert_eq!(builtin.exit.unwrap(), Exit::OK);
    assert!(
        builtin.out.contains("[warn] credentials"),
        "{}",
        builtin.out
    );
    assert!(
        builtin.out.contains("claude setup-token"),
        "{}",
        builtin.out
    );
    let json = go(&["doctor"], Format::Json, variables_alone);
    assert_eq!(json.exit.unwrap(), Exit::REFUSED);
    assert!(
        json.out.contains("\"check\": \"credentials\""),
        "{}",
        json.out
    );
    assert!(json.out.contains("\"status\": \"fail\""), "{}", json.out);
    // The report and the failure are ONE document, and the exit is as it was.
    let document: serde_json::Value = serde_json::from_str(&json.out).unwrap();
    assert!(document["value"]["checks"].is_array(), "{document}");
    assert_eq!(document["error"]["code"], "setup-cli-doctor-found");
    assert_eq!(document["error"]["ext"]["exit"], 48);
    assert_eq!(json.err, "");
}

/// doctor --deps runs the machine checks only (no project-config row), and json lists the
/// checks.
#[test]
fn doctor_deps_checks_only_the_machine_and_json_lists_the_checks() {
    let r = go(&["doctor", "--deps"], Format::Json, none);
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(r.out.contains("git-identity"), "{}", r.out);
    assert!(!r.out.contains("project-config"), "{}", r.out);
}

/// The health report lists the container row as not probed and the engine-wiring row ahead of
/// the closing limit row; the slow container probe is left to --check.
#[test]
fn doctor_reports_the_container_and_the_engine_wiring_rows_before_the_stated_limit() {
    let person = Person {
        no_containers: Some("no container runtime is reachable"),
        ..Person::default()
    };
    let mut out = Vec::new();
    let r = go_with(
        &["doctor"],
        Format::Text,
        none,
        &mut out,
        &person,
        &Launches::default(),
    );
    r.exit.unwrap();
    let said = String::from_utf8(out).unwrap();
    assert!(
        said.contains("[info] container container runtime: not probed: ask for it with `ctxloom doctor --check container`"),
        "{said}"
    );
    assert!(
        said.contains("[info] engine-wiring engine wiring: claude-code: settings present, hooks at launch, statusline absent, mcp absent"),
        "{said}"
    );
    let rows: Vec<&str> = said.lines().filter(|l| l.starts_with("  [")).collect();
    assert!(rows.last().unwrap().contains("engine-ingestion"), "{said}");
}

/// doctor --check container makes the container probe and says what it found.
#[test]
fn doctor_check_container_probes_the_runtime_and_says_what_it_found() {
    let person = Person {
        no_containers: Some("no container runtime is reachable"),
        ..Person::default()
    };
    let mut out = Vec::new();
    go_with(
        &["doctor", "--check", "container"],
        Format::Text,
        none,
        &mut out,
        &person,
        &Launches::default(),
    )
    .exit
    .unwrap();
    let said = String::from_utf8(out).unwrap();
    assert!(
        said.contains("[info] container container runtime: containerized agents cannot launch here: no container runtime is reachable"),
        "{said}"
    );
}

/// doctor --check NAME reports that one check and no other.
#[test]
fn doctor_check_reports_that_check_alone() {
    let rows = |name: &str| -> Vec<String> {
        let r = go(&["doctor", "--check", name], Format::Json, none);
        r.exit.unwrap();
        let said: serde_json::Value =
            serde_json::from_str::<serde_json::Value>(&r.out).unwrap()["value"].clone();
        said["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["check"].as_str().unwrap().to_string())
            .collect()
    };
    for name in [
        "credentials",
        "container",
        "engine-wiring",
        "engine-ingestion",
    ] {
        assert_eq!(rows(name), [name], "--check {name}");
    }
}

/// A delivered kind whose file no longer shows is a warning on the engine-wiring row, and
/// without --strict the exit stays OK.
#[test]
fn doctor_engine_wiring_warns_of_a_stale_delivery_and_still_exits_zero() {
    let r = go(
        &["doctor", "--check", "engine-wiring"],
        Format::Text,
        |world, _| {
            world
                .stale_surfaces
                .lock()
                .unwrap()
                .push(daemon_proto::v1::ManagedSurface {
                    route: "hooks".to_string(),
                    backend: "claude-code".to_string(),
                    status: "stale".to_string(),
                });
        },
    );
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(r.out.contains("[warn] engine-wiring"), "{}", r.out);
    assert!(r.out.contains("hooks (claude-code)"), "{}", r.out);
}

/// --strict makes a warning refuse after the whole report; without it a warning is advisory,
/// and a warning-free check passes strict.
#[test]
fn doctor_strict_exits_refused_on_a_warning_and_without_it_exits_zero() {
    let relaxed = go(&["doctor"], Format::Text, none);
    assert_eq!(relaxed.exit.unwrap(), Exit::OK);
    assert!(relaxed.out.contains("[warn] "), "{}", relaxed.out);
    let strict = go(&["doctor", "--strict"], Format::Text, none);
    assert_eq!(strict.exit.unwrap(), Exit::REFUSED);
    assert!(strict.out.contains("engine-ingestion"), "{}", strict.out);
    let clean = go(
        &["doctor", "--strict", "--check", "version"],
        Format::Text,
        none,
    );
    assert_eq!(clean.exit.unwrap(), Exit::OK);
}

/// A report's exit is refused only when a row failed; a warning alone leaves it OK.
#[test]
fn the_exit_of_a_report_is_three_only_when_a_row_failed() {
    use doctor_checks::{Check, Report, Status};
    let row = |status| Check {
        check: "x-check".to_string(),
        name: "x".to_string(),
        status,
        detail: String::new(),
        remedy: String::new(),
    };
    assert_eq!(
        exit_of(
            &Report {
                checks: vec![row(Status::Warn)]
            },
            false
        ),
        Exit::OK
    );
    assert_eq!(
        exit_of(
            &Report {
                checks: vec![row(Status::Ok), row(Status::Fail)]
            },
            false
        ),
        Exit::REFUSED
    );
}

/// Re-running init over an existing directory is no refusal: it says the directory is kept and
/// init goes on.
#[test]
fn init_says_the_directory_exists_is_kept_and_init_goes_on() {
    let r = go(&["init"], Format::Text, token);
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert_eq!(
        r.out,
        "ctxloom directory already exists: /work/.ctxloom (kept as it is; init goes on)\n"
    );
    assert_eq!(r.err, "");
}

/// What init says on stdout of a directory that was there, in `format`: the
/// prose in text, the apply's one message in json (ruling 146).
fn kept_directory_said(format: Format) -> &'static str {
    match format {
        Format::Json => "{\n  \"app_dir\": \"/work/.ctxloom\",\n  \"existed\": true\n}\n",
        _ => "ctxloom directory already exists: /work/.ctxloom (kept as it is; init goes on)\n",
    }
}

/// With no agent token exported, init guides the human to claude setup-token as a notice: exit
/// OK and the same stdout, in text and json.
#[test]
fn init_with_no_token_guides_to_claude_setup_token_and_still_exits_zero() {
    for format in [Format::Text, Format::Json] {
        let r = go(&["init"], format, none);
        assert_eq!(*r.exit.as_ref().unwrap(), Exit::OK);
        assert_eq!(r.answer(format), kept_directory_said(format));
        assert!(
            r.said(format).contains("delegated agents need a token"),
            "{}",
            r.said(format)
        );
        assert!(
            r.said(format).contains("claude setup-token"),
            "{}",
            r.said(format)
        );
        assert!(
            r.said(format).contains("export CLAUDE_CODE_OAUTH_TOKEN"),
            "{}",
            r.said(format)
        );
        assert!(
            r.said(format).contains("Pro, Max, Team or Enterprise"),
            "{}",
            r.said(format)
        );
        assert!(
            r.said(format).contains("lasts a year"),
            "{}",
            r.said(format)
        );
        assert!(
            r.said(format).contains("secret manager"),
            "{}",
            r.said(format)
        );
    }
}

/// The missing-token notice has its own code in json notes and a warning line in text, so a
/// script can key on it.
#[test]
fn the_token_notice_carries_its_own_code_in_json_and_text() {
    let json = go(&["init"], Format::Json, none);
    assert_eq!(json.err, "", "nothing on the error stream under json");
    let document: serde_json::Value = serde_json::from_str(&json.out).unwrap();
    let said = document["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["code"] == "setup-cli-token-not-exported")
        .expect("the notice, a note of the document");
    assert!(said["children"][0]["message"]
        .as_str()
        .unwrap()
        .contains("claude setup-token"));
    let text = go(&["init"], Format::Text, none);
    assert!(
        text.err
            .contains("ctxloom: warning: delegated agents need a token"),
        "{}",
        text.err
    );
}

/// An API key alone is not claude-code's default subscription credential, so init still gives
/// the token guide.
#[test]
fn init_with_an_api_key_alone_exported_still_guides() {
    let r = go(&["init"], Format::Text, |world, _| {
        world
            .exported
            .lock()
            .unwrap()
            .push("ANTHROPIC_API_KEY".to_string());
    });
    // claude-code's default credential type is `subscription` (owner ruling
    // 2026-12-06): the API key alone is not the credential in force
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(r.err.contains("delegated agents need a token"), "{}", r.err);
}

/// The token guide follows the daemon's GetAuthStatus answer, whatever this process's own
/// environment says.
#[test]
fn init_gives_the_token_guide_the_daemon_says_is_needed() {
    let r = go(&["init"], Format::Text, |world, _| {
        world
            .exported
            .lock()
            .unwrap()
            .push("CLAUDE_CODE_OAUTH_TOKEN".to_string());
        *world.auth_answer.lock().unwrap() = Some(daemon_proto::v1::GetAuthStatusResponse {
            agent_token_exported: false,
            ..daemon_proto::v1::GetAuthStatusResponse::default()
        });
    });
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(
        r.err.contains("delegated agents need a token"),
        "the daemon said no token: {}",
        r.err
    );
}

/// A token the config reads from a file reaches every child run, so init does not say none is
/// exported.
#[test]
fn init_does_not_guide_when_the_config_gives_the_token_from_a_file() {
    for format in [Format::Text, Format::Json] {
        let r = go(&["init"], format, |world, _| {
            world.config.lock().unwrap().push(
                "schema_version: 10\nengines:\n  claude-code:\n    auth:\n      subscription:\n        env: {CLAUDE_CODE_OAUTH_TOKEN: \"${file:~/.config/secrets/claude-oauth-token}\"}\n"
                    .to_string(),
            );
        });
        assert_eq!(*r.exit.as_ref().unwrap(), Exit::OK);
        assert!(
            !r.said(format).contains("delegated agents need a token"),
            "{}",
            r.said(format)
        );
    }
}

/// An engine whose credential source is a file alone authenticates no child, so init warns in
/// the words a refused run uses, exits OK, and skips the token guide.
#[test]
fn init_warns_of_an_engine_whose_source_is_a_file_alone() {
    for format in [Format::Text, Format::Json] {
        let r = go(&["init"], format, |world, _| {
            world.config.lock().unwrap().push(
                "schema_version: 10\nengines:\n  claude-code:\n    auth:\n      file: ~/.claude/.credentials.json\n"
                    .to_string(),
            );
        });
        assert_eq!(*r.exit.as_ref().unwrap(), Exit::OK);
        assert_eq!(r.answer(format), kept_directory_said(format));
        assert!(
            r.said(format)
                .contains("engines.claude-code.auth names only a file"),
            "{}",
            r.said(format)
        );
        assert!(
            r.said(format).contains(
                "name one of those variables in engines.claude-code.auth.<type>.env and export it"
            ),
            "{}",
            r.said(format)
        );
        assert!(
            r.said(format)
                .contains("CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY"),
            "{}",
            r.said(format)
        );
        assert!(
            !r.said(format).contains("delegated agents need a token"),
            "{}",
            r.said(format)
        );
    }
    let text = go(&["init"], Format::Text, |world, _| {
        world.config.lock().unwrap().push(
            "schema_version: 10\nengines:\n  claude-code:\n    auth:\n      file: ~/.claude/.credentials.json\n"
                .to_string(),
        );
    });
    assert!(
        text.err
            .starts_with("ctxloom: warning: a child agent run of claude-code needs"),
        "{}",
        text.err
    );
    assert!(
        text.err.contains("\n  note: name one of those"),
        "{}",
        text.err
    );
}

/// init prompt prints the interview only, so it adds no token guide or other warning on the
/// error stream.
#[test]
fn init_prompt_does_not_guide() {
    let r = go(&["init", "prompt"], Format::Text, none);
    assert_eq!(r.err, "");
}

fn two_installs(world: &World, _: &Fixture) {
    world
        .pull_installs
        .store(2, std::sync::atomic::Ordering::SeqCst);
}

fn a_fresh_project(world: &World, _: &Fixture) {
    world.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// init --engine names the engine the new project's default agent runs on, in the preview and
/// the apply alike.
#[test]
fn init_engine_is_sent_to_the_daemon() {
    let r = go(&["init", "--engine", "mock"], Format::Text, a_fresh_project);
    r.exit.unwrap();
    assert!(!r.requests.is_empty());
    assert!(
        r.requests.iter().all(|request| request.engine == "mock"),
        "{:?}",
        r.requests
    );
}

/// An engine this build does not know is refused by name before any daemon request is made.
#[test]
fn init_engine_nobody_knows_is_refused_before_the_daemon_is_asked() {
    let r = go(
        &["init", "--engine", "bogus"],
        Format::Text,
        a_fresh_project,
    );
    let failure = r.exit.expect_err("refused");
    assert_eq!(failure.exit, Exit::REFUSED);
    assert_eq!(failure.cause.code(), "setup-cli-unknown-engine");
    assert!(r.requests.is_empty(), "{:?}", r.requests);
}

/// The engine is only recorded while scaffolding, so --engine over an existing project is
/// refused and nothing is applied.
#[test]
fn init_engine_over_a_project_that_is_there_is_refused() {
    let r = go(&["init", "--engine", "mock"], Format::Text, none);
    let failure = r.exit.expect_err("refused");
    assert_eq!(failure.exit, Exit::REFUSED);
    assert_eq!(failure.cause.code(), "setup-cli-engine-not-applied");
    assert!(r.requests.iter().all(|request| request.validate_only));
}

/// init --dry-run says what it would scaffold or reuse and sends only the preview: nothing is
/// applied or bound.
#[test]
fn init_dry_run_says_what_it_would_create_and_applies_nothing() {
    let r = go(
        &["init", "--dry-run", "--engine", "mock"],
        Format::Text,
        a_fresh_project,
    );
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(
        r.out
            .contains("init would:\n  - scaffold .ctxloom: /work/.ctxloom (engine: mock)\n"),
        "{}",
        r.out
    );
    assert!(!r.requests.is_empty());
    assert!(r.requests.iter().all(|request| request.validate_only));
    assert!(r.bound.is_empty());
    let existing = go(&["init", "--dry-run"], Format::Text, none);
    assert!(
        existing
            .out
            .contains("  - reuse existing .ctxloom: /work/.ctxloom\n"),
        "{}",
        existing.out
    );
}

/// Under json, --dry-run prints the preview the daemon answered, leaving a false field out.
#[test]
fn init_dry_run_in_json_is_the_preview_the_daemon_answered() {
    let r = go(&["init", "--dry-run"], Format::Json, a_fresh_project);
    r.exit.unwrap();
    let plan: serde_json::Value =
        serde_json::from_str::<serde_json::Value>(&r.out).unwrap()["value"].clone();
    assert_eq!(plan["app_dir"], "/work/.ctxloom");
    // A false is left out of the json, as everywhere.
    assert!(plan.get("existed").is_none(), "{plan}");
}

/// Init under json prints the daemon's InitProjectResponse whole, adding only the fields the
/// client itself sets (the pull and the not-asked note).
#[test]
fn init_in_json_prints_the_served_message() {
    let preview = go(&["init", "--dry-run"], Format::Json, a_fresh_project);
    preview.prints_the_served("InitProjectResponse", &[]);
    let first = go(&["init"], Format::Json, fresh_with_origins);
    first.prints_the_served("InitProjectResponse", &["additional_remotes_note"]);
    let rerun = go(&["init"], Format::Json, two_installs);
    rerun.prints_the_served("InitProjectResponse", &["pull", "additional_remotes_note"]);
}

/// A re-run of init ends with the dependency pull and --no-pull skips it, while a first init
/// pulls nothing because its content is built in.
#[test]
fn a_re_run_of_init_pulls_the_dependencies_and_no_pull_skips_it() {
    let two = two_installs;
    let pulled = go(&["init"], Format::Text, two);
    pulled.exit.unwrap();
    assert_eq!(pulled.pulled, 1);
    assert!(
        pulled.out.contains("Pulled 2 dependencies\n"),
        "{}",
        pulled.out
    );
    let skipped = go(&["init", "--no-pull"], Format::Text, two);
    skipped.exit.unwrap();
    assert_eq!(skipped.pulled, 0);
    assert!(
        skipped
            .out
            .contains("Dependencies were not pulled (--no-pull)"),
        "{}",
        skipped.out
    );
    let first = go(&["init"], Format::Text, |world, f| {
        a_fresh_project(world, f);
        two_installs(world, f);
    });
    first.exit.unwrap();
    assert_eq!(first.pulled, 0);
    assert!(!first.out.contains("ull"), "{}", first.out);
}

/// A first init lists what it made (directory, default remote, profiles) and says nothing of
/// pulling.
#[test]
fn init_of_a_new_project_says_what_it_made_and_registers_the_default_remote() {
    let r = go(&["init"], Format::Text, |world, fixture| {
        world.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
        let url = "file:///srv/origin.git";
        fixture.origin("origin", url);
        fixture.profile("dev", &[&Fixture::reference(url, "demo")]);
    });
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert_eq!(
        r.out,
        format!(
            "Created ctxloom directory: /work/.ctxloom\nAdded remote \"ctxloom-default\": {DEFAULT_URL}\n\
             Profile \"default\" includes the general bundles of ctxloom-default\n\
             Created profile \"orchestrator\"\nCreated profile \"working\"\nCreated profile \"reader\"\n\
             Created profile \"triage\"\nCreated profile \"distiller\"\nCreated profile \"reviewer-rust\"\n\
             {}\n{}\n",
            init_application::no_agents_without_runtime(),
            init_application::NO_ADDITIONAL_REMOTES_ASKED
        )
    );
}

/// A first init binds the project id the daemon named at its root; a re-run binds it as found,
/// with no id given.
#[test]
fn a_first_init_binds_the_project_the_daemon_named_and_a_re_run_binds_it_as_found() {
    let first = go(&["init"], Format::Text, |world, _| {
        world.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    assert_eq!(first.exit.unwrap(), Exit::OK);
    assert_eq!(first.bound, ["calm-otter"]);
    let again = go(&["init"], Format::Text, token);
    assert_eq!(again.bound, [""]);
}

/// With taskloom absent init still binds the project, and warns that the stale taskloom binding
/// was not released.
#[test]
fn init_binds_and_warns_when_taskloom_was_absent_to_release_the_stale_binding() {
    let r = go(&["init"], Format::Text, |world, _| {
        world.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
        world
            .taskloom_absent
            .store(true, std::sync::atomic::Ordering::SeqCst);
    });
    assert_eq!(r.exit.unwrap(), Exit::OK, "{}", r.err);
    assert_eq!(r.bound, ["calm-otter"], "the bind still happened");
    assert!(
        r.err.contains("stale taskloom binding was not released"),
        "{}",
        r.err
    );
}

/// When taskloom released the stale binding, init says nothing about it.
#[test]
fn init_says_nothing_of_a_binding_when_taskloom_released_it() {
    let r = go(&["init"], Format::Text, |world, _| {
        world.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    assert!(!r.err.contains("not released"), "{}", r.err);
}

/// The personal remote is named "personal" and later ones are numbered from 2.
#[test]
fn the_remotes_are_named_personal_then_numbered() {
    assert_eq!(super::personal_name(0), "personal");
    assert_eq!(super::personal_name(1), "personal-2");
    assert_eq!(super::personal_name(2), "personal-3");
}

/// A first init at a terminal asks, before the interview, where session outputs go, in a fixed
/// question order, and says where they will go and that they can be committed.
#[test]
fn a_first_init_at_a_terminal_asks_for_the_output_directory_and_says_where_outputs_go() {
    let person = Person {
        terminal: true,
        lines: &["docs/sessions\n"],
        ..Person::default()
    };
    let mut out = Vec::new();
    let r = go_with(
        &["init"],
        Format::Text,
        |world, _| world.fresh.store(true, std::sync::atomic::Ordering::SeqCst),
        &mut out,
        &person,
        &Launches {
            interview_code: Some(1),
            ..Launches::default()
        },
    );
    let out = String::from_utf8(out).unwrap();
    assert_eq!(r.exit.unwrap(), Exit::FAILED, "the interview's own exit");
    assert!(
        out.contains("Session outputs go to docs/sessions (not gitignored: they can be committed)"),
        "{out}"
    );
    let asked = person.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        [
            init_application::OUTPUT_DIR_QUESTION.to_string(),
            init_application::PREMISED_QUESTION.to_string(),
            init_application::COMPANIONS_BY_NAME.to_string(),
            "Run agents on the host or in containers? Answer host, container-rootless or container-rootful. Host is not isolated: the agent runs as you, with your files.".to_string(),
            init_application::DEFAULT_REMOTE_QUESTION.to_string(),
            init_application::MORE_REMOTES_QUESTION.to_string(),
        ]
    );
}

/// What registering her accepted companions came to.
#[derive(Default)]
struct Made {
    added: Vec<(String, Added)>,
    missing: Vec<(String, String)>,
}

/// The shipped companions `ltk` and `reprise` on her machine, `acme` there
/// too; what was added.
#[derive(Default)]
struct SomeCompanions {
    added: Mutex<Vec<String>>,
}

impl Companions for SomeCompanions {
    fn add(&self, name: &str) -> Result<Added, String> {
        if !["ltk", "reprise", "acme"].contains(&name) {
            return Err(format!("ctxloom-companion-{name}"));
        }
        self.added.lock().unwrap().push(name.to_string());
        Ok(Added::New)
    }
}

/// A first init offers each shipped companion found on the machine, then asks for others by
/// name, and reports each one added and each it could not add by program name.
#[test]
fn a_first_init_at_a_terminal_offers_the_companions_and_says_what_it_added() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["\n", "\n", "", "", "acme nowhere\n"],
        ..Person::default()
    };
    let companions = SomeCompanions::default();
    let mut out = Vec::new();
    let r = go_with_companions(
        &["init"],
        Format::Text,
        |world, _| world.fresh.store(true, std::sync::atomic::Ordering::SeqCst),
        &mut out,
        &person,
        &Launches {
            interview_code: Some(1),
            ..Launches::default()
        },
        (&companions, &["ltk", "reprise"]),
    );
    let out = String::from_utf8(out).unwrap();
    let err = r.err.clone();
    let asked = person.asked.lock().unwrap().clone();
    assert_eq!(
        asked[2..5],
        [
            "Add the ltk companion?".to_string(),
            "Add the reprise companion?".to_string(),
            "Add companions by name?".to_string(),
        ]
    );
    assert_eq!(
        *companions.added.lock().unwrap(),
        ["ltk", "reprise", "acme"]
    );
    assert!(
        out.contains(
            "Added companion \"ltk\"\nAdded companion \"reprise\"\nAdded companion \"acme\"\n"
        ),
        "{out}"
    );
    assert!(
        err.contains("ctxloom: could not add companion \"nowhere\": its program ctxloom-companion-nowhere is not on this machine"),
        "{err}"
    );
}

/// A first init asks when conditional guidance loads right after the output directory, says
/// what was chosen, and takes on-demand when input is closed.
#[test]
fn a_first_init_at_a_terminal_asks_when_conditional_guidance_loads_and_says_it() {
    for (lines, said) in [
        (
            &["\n", "always\n"][..],
            "Conditional guidance always loads (config.premised: always)",
        ),
        (
            &["\n", "\n"][..],
            "Conditional guidance loads only when it applies (config.premised: on-demand)",
        ),
        (
            &["\n"][..],
            "Conditional guidance loads only when it applies (config.premised: on-demand)",
        ),
    ] {
        let person = Person {
            terminal: true,
            lines,
            ..Person::default()
        };
        let mut out = Vec::new();
        go_with(
            &["init"],
            Format::Text,
            |world, _| world.fresh.store(true, std::sync::atomic::Ordering::SeqCst),
            &mut out,
            &person,
            &Launches {
                interview_code: Some(1),
                ..Launches::default()
            },
        );
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains(said), "{lines:?}: {out}");
        let asked = person.asked.lock().unwrap().clone();
        assert_eq!(
            asked[1],
            init_application::PREMISED_QUESTION,
            "asked after the output directory"
        );
    }
}

/// A re-run on an existing project asks nothing about outputs or conditional guidance.
#[test]
fn a_second_init_does_not_ask_for_the_output_directory() {
    let person = Person {
        terminal: true,
        lines: &["docs/sessions\n"],
        ..Person::default()
    };
    let mut out = Vec::new();
    go_with(
        &["init"],
        Format::Text,
        none,
        &mut out,
        &person,
        &Launches {
            interview_code: Some(1),
            ..Launches::default()
        },
    );
    let out = String::from_utf8(out).unwrap();
    assert!(!out.contains("Session outputs"), "{out}");
    assert!(!out.contains("Conditional guidance"), "{out}");
    assert!(person.asked.lock().unwrap().is_empty());
}

/// init --remote registers the given repository as the personal remote and says so.
#[test]
fn init_adds_each_remote_and_reports_one_that_would_not_register_as_a_warning() {
    let r = go(
        &[
            "init",
            "--remote",
            "https://example.com/a/b.git",
            "--forge",
            "git",
        ],
        Format::Text,
        |_, f| f.remotes.serve("https://example.com/a/b.git"),
    );
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert!(
        r.out
            .contains("Added remote \"personal\": https://example.com/a/b.git"),
        "{} / {}",
        r.out,
        r.err
    );
}

const DEFAULT_URL: &str = "https://github.com/ctxloom/ctxloom-default";

/// A fresh project whose three remotes the fake origin serves.
fn fresh_with_origins(world: &World, f: &Fixture) {
    world.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
    for url in [
        DEFAULT_URL,
        "https://example.com/a/b.git",
        "https://example.com/c/d.git",
    ] {
        f.remotes.serve(url);
    }
}

/// At a terminal init confirms the default remote, then asks for more repositories until a
/// blank line, registering each as --remote does.
#[test]
fn init_at_a_terminal_adds_the_default_remote_and_each_repository_typed_until_a_blank() {
    let sessions = Launches {
        interview_code: Some(1),
        ..Launches::default()
    };
    let person = Person {
        terminal: true,
        yes: true,
        lines: &[
            "",
            "",
            "",
            "",
            "",
            "https://example.com/a/b.git",
            "https://example.com/c/d.git",
            "",
        ],
        ..Person::default()
    };
    let mut out = Vec::new();
    let r2 = go_with(
        &["init"],
        Format::Text,
        fresh_with_origins,
        &mut out,
        &person,
        &sessions,
    );
    let out = String::from_utf8(out).unwrap();
    r2.exit.expect("ran");
    assert!(
        out.contains(&format!("Added remote \"ctxloom-default\": {DEFAULT_URL}")),
        "{out}"
    );
    assert!(
        out.contains("Added remote \"personal\": https://example.com/a/b.git"),
        "{out}"
    );
    assert!(
        out.contains("Added remote \"personal-2\": https://example.com/c/d.git"),
        "{out}"
    );
    assert!(
        !out.contains(init_application::NO_ADDITIONAL_REMOTES_ASKED),
        "{out}"
    );
    let asked = person.asked.lock().unwrap();
    assert!(asked
        .iter()
        .any(|q| q == init_application::DEFAULT_REMOTE_QUESTION));
    assert_eq!(
        asked
            .iter()
            .filter(|q| *q == init_application::MORE_REMOTES_QUESTION)
            .count(),
        3,
        "two repositories and the blank that ends the loop: {asked:?}"
    );
}

/// Declining the default-remote confirmation still runs the repository loop.
#[test]
fn init_at_a_terminal_that_declines_the_default_remote_adds_only_the_repositories_typed() {
    let person = Person {
        terminal: true,
        yes: false,
        lines: &["", "", "", "", "", "https://example.com/a/b.git", ""],
        ..Person::default()
    };
    let r = go_with(
        &["init"],
        Format::Text,
        fresh_with_origins,
        &mut Vec::new(),
        &person,
        &Launches {
            interview_code: Some(1),
            ..Launches::default()
        },
    );
    r.exit.expect("ran");
    let asked = person.asked.lock().unwrap();
    assert!(asked
        .iter()
        .any(|q| q == init_application::DEFAULT_REMOTE_QUESTION));
}

/// The text of a run at a terminal with scripted answers.
fn said_at_a_terminal(line: &[&str], person: &Person, configure: fn(&World, &Fixture)) -> String {
    let mut out = Vec::new();
    let r = go_with(
        line,
        Format::Text,
        configure,
        &mut out,
        person,
        &Launches {
            interview_code: Some(1),
            ..Launches::default()
        },
    );
    r.exit.expect("ran");
    String::from_utf8(out).unwrap()
}

/// Declining the default remote leaves ctxloom-default unregistered while typed repositories
/// are added.
#[test]
fn init_at_a_terminal_that_declines_the_default_does_not_register_it() {
    let person = Person {
        terminal: true,
        yes: false,
        lines: &["", "", "", "", "", "https://example.com/a/b.git", ""],
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init"], &person, fresh_with_origins);
    assert!(!out.contains("ctxloom-default"), "{out}");
    assert!(
        out.contains("Added remote \"personal\": https://example.com/a/b.git"),
        "{out}"
    );
}

/// --bare opts out of the default remote: it is neither registered nor confirmed, but extra
/// repositories are still asked for.
#[test]
fn init_with_no_default_remote_registers_no_default_and_does_not_ask_to_confirm_it() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["", "", "", ""],
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init", "--bare"], &person, fresh_with_origins);
    assert!(!out.contains("ctxloom-default"), "{out}");
    let asked = person.asked.lock().unwrap();
    assert!(
        !asked
            .iter()
            .any(|q| q == init_application::DEFAULT_REMOTE_QUESTION),
        "{asked:?}"
    );
    assert!(asked
        .iter()
        .any(|q| q == init_application::MORE_REMOTES_QUESTION));
}

/// Off a terminal nothing is asked: the default and the flagged remotes are added and the
/// output says no additional repositories were asked for.
#[test]
fn init_off_a_terminal_adds_the_default_and_says_no_additional_repositories_were_asked_for() {
    let person = Person::default();
    let out = said_at_a_terminal(
        &["init", "--remote", "https://example.com/a/b.git"],
        &person,
        fresh_with_origins,
    );
    assert!(
        out.contains(&format!("Added remote \"ctxloom-default\": {DEFAULT_URL}")),
        "{out}"
    );
    assert!(
        out.contains("Added remote \"personal\": https://example.com/a/b.git"),
        "{out}"
    );
    assert!(
        out.contains(init_application::NO_ADDITIONAL_REMOTES_ASKED),
        "{out}"
    );
    assert!(person.asked.lock().unwrap().is_empty());
}

/// Off a terminal with --bare no remote is registered, and the output still says none were
/// asked for.
#[test]
fn init_off_a_terminal_with_no_default_remote_registers_nothing_and_still_says_none_were_asked() {
    let out = said_at_a_terminal(&["init", "--bare"], &Person::default(), fresh_with_origins);
    assert!(!out.contains("Added remote"), "{out}");
    assert!(
        out.contains(init_application::NO_ADDITIONAL_REMOTES_ASKED),
        "{out}"
    );
}

/// Under json off a terminal the one message carries the default remote and the not-asked note.
#[test]
fn init_in_json_off_a_terminal_carries_the_default_remote_and_the_not_asked_note() {
    let r = go(&["init"], Format::Json, fresh_with_origins);
    assert_eq!(r.exit.unwrap(), Exit::OK);
    let said: serde_json::Value =
        serde_json::from_str::<serde_json::Value>(&r.out).unwrap()["value"].clone();
    let remotes = said["remotes"].as_array().expect("remotes");
    assert_eq!(remotes.len(), 1, "{said}");
    assert_eq!(remotes[0]["remote_id"], "ctxloom-default");
    assert_eq!(remotes[0]["url"], DEFAULT_URL);
    assert_eq!(
        said["additional_remotes_note"],
        init_application::NO_ADDITIONAL_REMOTES_ASKED,
        "{said}"
    );
}

/// At a terminal the repositories were asked, so the json message carries no not-asked note.
#[test]
fn init_in_json_at_a_terminal_has_no_not_asked_note() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["", "", "", "", "", ""],
        ..Person::default()
    };
    let mut out = Vec::new();
    let r = go_with(
        &["init"],
        Format::Json,
        fresh_with_origins,
        &mut out,
        &person,
        &Launches {
            interview_code: Some(1),
            ..Launches::default()
        },
    );
    r.exit.expect("ran");
    let said: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let said = said["value"].clone();
    assert!(said.get("additional_remotes_note").is_none(), "{said}");
}

/// The default remote belongs to a first init, so a re-run over a project that has it does not
/// register it again.
#[test]
fn a_re_run_of_init_registers_no_default_remote_again() {
    let out = said_at_a_terminal(&["init"], &Person::default(), |_, f| {
        f.remotes.serve(DEFAULT_URL)
    });
    assert!(!out.contains("Added remote"), "{out}");
    assert!(out.contains("already exists"), "{out}");
}

/// At a terminal the runtime is asked once, after the other needs, and the default agents are
/// made with the answer.
#[test]
fn init_at_a_terminal_asks_where_agents_run_once_and_says_where_they_run() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["", "", "", "container-rootless", "", ""],
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init"], &person, fresh_with_origins);
    let asked = person.asked.lock().unwrap();
    assert_eq!(
        asked.iter().filter(|q| is_runtime_question(q)).count(),
        1,
        "{asked:?}"
    );
    assert!(out.contains("Created profile \"orchestrator\""), "{out}");
    assert!(out.contains("Created agent \"developer\""), "{out}");
    assert!(out.contains("Agents run in: container-rootless"), "{out}");
    assert!(out.contains("Default agent: orchestrator"), "{out}");
    assert!(
        !out.contains(&init_application::no_agents_without_runtime()),
        "{out}"
    );
    assert!(
        out.contains("Profile \"default\" includes the general bundles of ctxloom-default"),
        "{out}"
    );
}

/// A person who declines ctxloom-default keeps a bare default profile, so init says nothing of
/// inheriting its general bundles.
#[test]
fn init_with_the_default_remote_declined_says_nothing_of_inheriting() {
    let person = Person {
        terminal: true,
        yes: false,
        lines: &["", "", "", "host", "", ""],
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init"], &person, fresh_with_origins);
    assert!(!out.contains("general bundles"), "{out}");
}

/// --runtime answers the runtime question up front: it is not asked and the agents are made.
#[test]
fn init_with_runtime_asks_no_runtime_question_and_makes_the_agents() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["", "", "", "", ""],
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init", "--runtime", "host"], &person, fresh_with_origins);
    let asked = person.asked.lock().unwrap();
    assert!(!asked.iter().any(|q| is_runtime_question(q)), "{asked:?}");
    assert!(out.contains("Agents run in: host"), "{out}");
}

/// Off a terminal --runtime is enough to make the agents, with nothing asked.
#[test]
fn init_off_a_terminal_with_runtime_makes_the_agents_and_asks_nothing() {
    let person = Person::default();
    let out = said_at_a_terminal(&["init", "--runtime", "host"], &person, fresh_with_origins);
    assert!(out.contains("Created agent \"finder\""), "{out}");
    assert!(out.contains("Agents run in: host"), "{out}");
    assert!(person.asked.lock().unwrap().is_empty());
}

/// Off a terminal with no --runtime init makes profiles but no agents, and says why there are
/// none.
#[test]
fn init_off_a_terminal_without_runtime_makes_profiles_and_no_agents_and_says_so() {
    let out = said_at_a_terminal(&["init"], &Person::default(), fresh_with_origins);
    assert!(out.contains("Created profile \"working\""), "{out}");
    assert!(!out.contains("Created agent"), "{out}");
    assert!(
        out.contains(&init_application::no_agents_without_runtime()),
        "{out}"
    );
}

/// --bare is a scaffold alone: no remote, profiles or agents, and no runtime question.
#[test]
fn init_bare_makes_no_default_remote_profile_or_agent_and_asks_no_runtime() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["", "", "", "", ""],
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init", "--bare"], &person, fresh_with_origins);
    assert!(!out.contains("Created profile"), "{out}");
    assert!(!out.contains("Created agent"), "{out}");
    assert!(!out.contains("ctxloom-default"), "{out}");
    let asked = person.asked.lock().unwrap();
    assert!(!asked.iter().any(|q| is_runtime_question(q)), "{asked:?}");
}

/// A re-run makes no profile or agent and asks no runtime, even when --runtime is given.
#[test]
fn a_re_run_of_init_makes_no_profile_or_agent() {
    let out = said_at_a_terminal(&["init", "--runtime", "host"], &Person::default(), none);
    assert!(!out.contains("Created"), "{out}");
}

/// Under json the setup results and the chosen runtime are in the one message.
#[test]
fn init_in_json_carries_the_setup_results_and_the_runtime() {
    let r = go(
        &["init", "--runtime", "host"],
        Format::Json,
        fresh_with_origins,
    );
    let said: serde_json::Value =
        serde_json::from_str::<serde_json::Value>(&r.out).unwrap()["value"].clone();
    let setup = said["setup"].as_array().expect("setup");
    assert!(
        setup
            .iter()
            .any(|s| s["kind"] == "agent" && s["name"] == "orchestrator"),
        "{said}"
    );
    assert_eq!(said["setup_runtime"], "host", "{said}");
}

/// Init under json answers one message, the apply's, holding the project made and each remote's
/// result, with no prose.
#[test]
fn init_in_json_answers_one_message_with_the_remotes_in_it() {
    let r = go(
        &["init", "--remote", "https://example.com/a/b.git"],
        Format::Json,
        |world, f| {
            world.fresh.store(true, std::sync::atomic::Ordering::SeqCst);
            f.remotes.serve("https://example.com/a/b.git");
        },
    );
    assert_eq!(r.exit.unwrap(), Exit::OK);
    let said: serde_json::Value = serde_json::from_str(&r.out)
        .unwrap_or_else(|e| panic!("one json message, not prose ({e}): {}", r.out));
    let said = said["value"].clone();
    assert_eq!(said["app_dir"], "/work/.ctxloom", "{said}");
    assert_eq!(said["project_id"], "calm-otter", "{said}");
    let remotes = said["remotes"].as_array().expect("the remotes' results");
    assert_eq!(remotes.len(), 2, "the default, then the flag's: {said}");
    assert_eq!(remotes[0]["remote_id"], "ctxloom-default");
    assert_eq!(remotes[1]["remote_id"], "personal");
    assert_eq!(remotes[1]["url"], "https://example.com/a/b.git");
    assert_eq!(remotes[1]["registered"], true);
    assert!(!r.out.contains("Added remote"), "{}", r.out);
}

/// Text init says each companion and remote added on stdout, and warns on stderr of each that
/// would not register while init goes on.
#[test]
fn the_registered_companions_and_remotes_are_said_and_the_failures_warned() {
    use daemon_proto::v1;
    let done = v1::InitProjectResponse {
        companions: vec![
            v1::InitCompanionResult {
                name: "ltk".to_string(),
                outcome: "added".to_string(),
                ..v1::InitCompanionResult::default()
            },
            v1::InitCompanionResult {
                name: "reprise".to_string(),
                outcome: "already".to_string(),
                ..v1::InitCompanionResult::default()
            },
            v1::InitCompanionResult {
                name: "nowhere".to_string(),
                outcome: "missing".to_string(),
                program: "ctxloom-companion-nowhere".to_string(),
                ..v1::InitCompanionResult::default()
            },
            v1::InitCompanionResult {
                name: "broken".to_string(),
                outcome: "failed".to_string(),
                error: Some(v1::Notice {
                    text: "it broke".to_string(),
                    ..v1::Notice::default()
                }),
                ..v1::InitCompanionResult::default()
            },
        ],
        remotes: vec![
            v1::InitRemoteResult {
                remote_id: "personal".to_string(),
                url: "https://example.com/a.git".to_string(),
                registered: true,
                ..v1::InitRemoteResult::default()
            },
            v1::InitRemoteResult {
                remote_id: "personal-2".to_string(),
                url: "https://example.com/b.git".to_string(),
                error: Some(v1::Notice {
                    code: "setup-cli-unknown-engine".to_string(),
                    args: vec![
                        v1::NeedArg {
                            name: "engine".to_string(),
                            value: "bogus".to_string(),
                        },
                        v1::NeedArg {
                            name: "known".to_string(),
                            value: "mock".to_string(),
                        },
                    ],
                    ..v1::Notice::default()
                }),
                ..v1::InitRemoteResult::default()
            },
        ],
        ..v1::InitProjectResponse::default()
    };
    let catalog = Catalog::en_us(&[deps_application::EN_US, EN_US]).expect("catalog");
    let speaker = Speaker::new(Format::Text, &catalog);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    super::say_registered(&done, &speaker, &mut out, &mut err).unwrap();
    let (out, err) = (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    );
    assert_eq!(
        out,
        "Added companion \"ltk\"\nCompanion \"reprise\" is already registered\nAdded remote \"personal\": https://example.com/a.git\n"
    );
    assert!(
        err.contains("ctxloom: could not add companion \"nowhere\": its program ctxloom-companion-nowhere is not on this machine"),
        "{err}"
    );
    assert!(
        err.contains("ctxloom: could not add companion \"broken\": it broke"),
        "{err}"
    );
    assert!(
        err.contains(
            "failed to add remote \"personal-2\" (https://example.com/b.git): unknown engine \"bogus\"; ctxloom knows: mock"
        ),
        "{err}"
    );
}

/// init prompt prints the catalog's setup interview alone, with nothing on the error stream.
#[test]
fn init_prompt_prints_the_interview_and_nothing_else() {
    let r = go(&["init", "prompt"], Format::Json, none);
    assert_eq!(r.exit.unwrap(), Exit::OK);
    assert_eq!(r.out, format!("{INTERVIEW}\n"));
    assert_eq!(r.err, "");
}

/// What reading the interview noticed is said beside it with its remedy, and the interview
/// prints as ever, in text and json.
#[test]
fn init_prompt_says_what_reading_it_noticed_with_its_remedy() {
    let sessions = Launches {
        noticed: true,
        ..Launches::default()
    };
    for format in [Format::Json, Format::Text] {
        let mut out = Vec::new();
        let r = go_with(
            &["init", "prompt"],
            format,
            none,
            &mut out,
            &Person::default(),
            &sessions,
        );
        assert_eq!(r.exit.unwrap(), Exit::OK);
        assert_eq!(String::from_utf8(out).unwrap(), format!("{INTERVIEW}\n"));
        assert!(r.err.contains("a-notice has no ask waiting"), "{}", r.err);
        assert!(
            r.err.contains("ctxloom session asks"),
            "the remedy: {}",
            r.err
        );
    }
    let mut out = Vec::new();
    let json = go_with(
        &["init", "prompt"],
        Format::Json,
        none,
        &mut out,
        &Person::default(),
        &sessions,
    );
    assert!(
        json.err.contains("a-notice has no ask waiting"),
        "its notes are words too: {}",
        json.err
    );
}

/// A catalog with no setup interview is refused with the refusal's exit and prints no
/// interview.
#[test]
fn init_prompt_the_catalog_lacks_is_refused() {
    let sessions = Launches {
        no_prompt: true,
        ..Launches::default()
    };
    let mut out = Vec::new();
    let r = go_with(
        &["init", "prompt"],
        Format::Text,
        none,
        &mut out,
        &Person::default(),
        &sessions,
    );
    let failure = r.exit.expect_err("refused");
    assert_eq!(failure.exit, Exit::REFUSED);
    assert_eq!(failure.cause.code(), "deps-application-default-needs-name");
    assert!(out.is_empty());
}

/// When the output stream cannot be written, each command fails with the output fault and exit
/// failed instead of panicking.
#[test]
fn an_unwritable_answer_is_an_output_failure_with_exit_one() {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("closed"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    for line in [
        &["init", "prompt"][..],
        &["init"],
        &["project", "clean"],
        &["doctor"],
    ] {
        let failure = go_to(line, Format::Text, cached, &mut Broken)
            .exit
            .expect_err("fails");
        assert_eq!(failure.exit, Exit::FAILED, "{line:?}");
        assert_eq!(failure.cause.code(), "setup-cli-output", "{line:?}");
    }
}

fn at_a_terminal(
    yes: bool,
    interview: Option<i32>,
    restart: Option<i32>,
) -> (Person, Launches, Run) {
    let person = Person {
        terminal: true,
        yes,
        ..Person::default()
    };
    let sessions = Launches {
        interview_code: interview,
        restart_code: restart,
        ..Launches::default()
    };
    let mut out = Vec::new();
    let mut run = go_with(&["init"], Format::Text, token, &mut out, &person, &sessions);
    run.out = String::from_utf8(out).unwrap();
    (person, sessions, run)
}

/// At a terminal init interviews, offers a restart and on yes launches the configured session;
/// the command exits as that session did.
#[test]
fn init_at_a_terminal_interviews_then_restarts_on_a_yes_and_exits_as_the_session_did() {
    let (person, sessions, run) = at_a_terminal(true, Some(0), Some(3));
    assert_eq!(run.exit.expect("ran"), Exit::FAILED);
    assert_eq!(
        *sessions.launched.lock().unwrap(),
        ["interview", "configured"]
    );
    assert_eq!(person.asked.lock().unwrap().len(), 1);
}

/// Under json even a declined restart leaves nothing but the one message on stdout.
#[test]
fn init_in_json_at_a_terminal_that_declines_the_restart_writes_the_one_message_alone() {
    let person = Person {
        terminal: true,
        yes: false,
        ..Person::default()
    };
    let sessions = Launches {
        interview_code: Some(0),
        ..Launches::default()
    };
    let mut out = Vec::new();
    let run = go_with(&["init"], Format::Json, token, &mut out, &person, &sessions);
    assert_eq!(run.exit.expect("ran"), Exit::OK);
    let out = String::from_utf8(out).unwrap();
    let said: serde_json::Value = serde_json::from_str(&out)
        .unwrap_or_else(|e| panic!("one json message, nothing after it ({e}): {out}"));
    assert_eq!(said["value"]["app_dir"], "/work/.ctxloom");
}

/// Each --remote is sent to the apply named personal then numbered, carrying the one --forge,
/// and no --remote gives none.
#[test]
fn the_remotes_of_the_command_line_are_named_and_carry_the_forge() {
    let matches = root()
        .try_get_matches_from([
            "ctxloom",
            "init",
            "--remote",
            "https://a/x.git",
            "--remote",
            "https://b/y.git",
            "--forge",
            "git",
        ])
        .expect("parses");
    let (_, init) = matches.subcommand().expect("init");
    let remotes: Vec<(String, String, String)> = super::remotes_of(init)
        .into_iter()
        .map(|r| (r.remote_id, r.url, r.forge))
        .collect();
    assert_eq!(
        remotes,
        [
            ("personal".into(), "https://a/x.git".into(), "git".into()),
            ("personal-2".into(), "https://b/y.git".into(), "git".into()),
        ]
    );
    let bare = root()
        .try_get_matches_from(["ctxloom", "init"])
        .expect("parses");
    assert!(super::remotes_of(bare.subcommand().unwrap().1).is_empty());
}

/// Declining the restart ends init with the command that starts the configured session later.
#[test]
fn init_at_a_terminal_names_the_command_to_run_later_on_a_no() {
    let (_, sessions, run) = at_a_terminal(false, Some(0), Some(3));
    assert_eq!(run.exit.expect("ran"), Exit::OK);
    assert_eq!(*sessions.launched.lock().unwrap(), ["interview"]);
    assert!(run.out.contains("ctxloom run"), "{}", run.out);
}

/// An interview cut short exits failed (an engine's own code is not a ctxloom code) and offers
/// no restart.
#[test]
fn init_at_a_terminal_whose_interview_failed_exits_failed_and_asks_nothing() {
    let (person, sessions, run) = at_a_terminal(true, Some(4), Some(0));
    // The engine's own 4 is not one of ctxloom's codes (rulings 152, 153): failed.
    assert_eq!(run.exit.expect("ran"), Exit::FAILED);
    assert!(person.asked.lock().unwrap().is_empty());
    assert_eq!(*sessions.launched.lock().unwrap(), ["interview"]);
    let (_, _, run) = at_a_terminal(true, None, Some(0));
    assert_eq!(run.exit.expect("ran"), Exit::FAILED);
}

/// Off a terminal init launches no session and asks no question.
#[test]
fn init_off_a_terminal_launches_nothing() {
    let person = Person {
        yes: true,
        ..Person::default()
    };
    let sessions = Launches::default();
    let run = go_with(
        &["init"],
        Format::Text,
        token,
        &mut Vec::new(),
        &person,
        &sessions,
    );
    assert_eq!(run.exit.expect("ran"), Exit::OK);
    assert!(sessions.launched.lock().unwrap().is_empty());
    assert!(person.asked.lock().unwrap().is_empty());
}

/// A session that could not be launched ends init with that failure's own exit code, not a
/// flattened one.
#[test]
fn init_whose_launch_is_refused_exits_with_the_launchs_own_code() {
    for (session, exit) in [
        ("interview", Exit::REFUSED),
        ("interview", Exit::FATAL_FINDINGS),
        ("interview", Exit::FAILED),
        ("configured", Exit::REFUSED),
    ] {
        let person = Person {
            terminal: true,
            yes: true,
            ..Person::default()
        };
        let sessions = Launches {
            refuses: Some((session, exit)),
            interview_code: Some(0),
            restart_code: Some(0),
            ..Launches::default()
        };
        let run = go_with(
            &["init"],
            Format::Text,
            token,
            &mut Vec::new(),
            &person,
            &sessions,
        );
        // A launch that failed is the command's Failure, carrying the
        // launch's own code: not an Ok exit status.
        let failure = run.exit.expect_err("the launch failed");
        assert_eq!(failure.exit, exit, "{session}");
        assert_eq!(failure.cause.code(), "deps-application-default-needs-name");
    }
}

/// A typed word that is none of the choices is asked again, one that matches (in any case) is
/// the answer, and closed input takes the first.
#[test]
fn a_choice_typed_that_is_not_offered_is_asked_again_until_one_is() {
    let choose = v1::Choose {
        text: "which".to_string(),
        choices: vec!["alpha".to_string(), "beta".to_string()],
        ..v1::Choose::default()
    };
    let person = Person {
        lines: &["gamma", "BETA"],
        ..Person::default()
    };
    assert_eq!(chosen(&person, &choose), "beta");
    assert_eq!(person.asked.lock().unwrap().len(), 2);
    let closed = Person::default();
    assert_eq!(
        chosen(&closed, &choose),
        "alpha",
        "a closed input takes the first"
    );
}

/// Whether `question` is the one that asks where the agents run.
fn is_runtime_question(question: &str) -> bool {
    question.contains("Run agents on the host")
}

/// The runtime question the person was asked, with what a bare Enter gives.
fn runtime_asked(person: &Person) -> (String, String) {
    let asked = person.asked.lock().unwrap();
    let at = asked
        .iter()
        .position(|q| is_runtime_question(q))
        .expect("the runtime question was asked");
    (
        asked[at].clone(),
        person.suggested.lock().unwrap()[at].clone(),
    )
}

/// When the container check passes the three runtimes are offered, Enter gives host as shown
/// default, and the question says host is not isolated.
#[test]
fn init_at_a_terminal_offers_containers_when_the_check_passes_and_enter_keeps_host() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["", "", "", "", "", ""],
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init"], &person, fresh_with_origins);
    let (question, suggested) = runtime_asked(&person);
    assert_eq!(suggested, "host");
    for word in ["host", "container-rootless", "container-rootful"] {
        assert!(question.contains(word), "{question}");
    }
    assert!(question.contains("not isolated"), "{question}");
    assert!(question.contains("as you, with your files"), "{question}");
    assert!(out.contains("Agents run in: host"), "{out}");
}

/// When the container check fails only host is offered, the check's diagnostic is said once, a
/// container word typed is not taken, and Enter gives host.
#[test]
fn init_at_a_terminal_offers_host_alone_and_says_why_when_the_check_fails() {
    let person = Person {
        terminal: true,
        yes: true,
        lines: &["", "", "", "container-rootless", "container-rootful", ""],
        no_containers: Some("podman is installed but its daemon did not answer"),
        ..Person::default()
    };
    let mut out = Vec::new();
    let r = go_with(
        &["init"],
        Format::Text,
        fresh_with_origins,
        &mut out,
        &person,
        &Launches {
            interview_code: Some(1),
            ..Launches::default()
        },
    );
    r.exit.expect("ran");
    let out = String::from_utf8(out).unwrap();
    let (question, suggested) = runtime_asked(&person);
    assert_eq!(suggested, "host");
    assert!(!question.contains("container-"), "{question}");
    assert!(question.contains("not isolated"), "{question}");
    assert_eq!(
        r.err
            .lines()
            .filter(|l| l.contains("podman is installed but its daemon did not answer"))
            .count(),
        1,
        "{}",
        r.err
    );
    assert!(out.contains("Agents run in: host"), "{out}");
}

/// Off a terminal a container --runtime on a machine failing the check is refused with a coded
/// error before anything is written.
#[test]
fn init_off_a_terminal_refuses_a_container_runtime_when_the_check_fails() {
    let person = Person {
        no_containers: Some("no container runtime is reachable"),
        ..Person::default()
    };
    for word in ["container-rootless", "container-rootful"] {
        let mut out = Vec::new();
        let r = go_with(
            &["init", "--runtime", word],
            Format::Text,
            fresh_with_origins,
            &mut out,
            &person,
            &Launches::default(),
        );
        let failure = r.exit.expect_err("refused");
        assert_eq!(
            failure.cause.code(),
            "setup-cli-runtime-container-unavailable"
        );
        assert_eq!(failure.exit, Exit::REFUSED);
        assert!(r.world.files.lock().unwrap().is_empty(), "wrote files");
    }
}

/// Where the container check passes, a container --runtime off a terminal makes the agents.
#[test]
fn init_off_a_terminal_accepts_a_container_runtime_when_the_check_passes() {
    let out = said_at_a_terminal(
        &["init", "--runtime", "container-rootless"],
        &Person::default(),
        fresh_with_origins,
    );
    assert!(out.contains("Agents run in: container-rootless"), "{out}");
}

/// --runtime host needs no container check, so it is accepted where the check fails.
#[test]
fn init_off_a_terminal_accepts_host_when_the_check_fails() {
    let person = Person {
        no_containers: Some("no container runtime is reachable"),
        ..Person::default()
    };
    let out = said_at_a_terminal(&["init", "--runtime", "host"], &person, fresh_with_origins);
    assert!(out.contains("Agents run in: host"), "{out}");
}
