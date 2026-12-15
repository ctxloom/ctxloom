//! The doctor over fakes of the ports. Go: `cli/doctor.feature` (release/0.7).

use library::config::declared::{Declared, DeclaredEngine};

/// What the shipped engines' adapters declare.
fn declared() -> Declared {
    Declared {
        engines: vec![
            DeclaredEngine::new("claude-code", &["subscription", "api-key", "login", "none"]),
            DeclaredEngine::new("opencode", &["provider-keys", "login", "none"]),
        ],
    }
}

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;

use auth_application::Auth;
use ctxloom_ports::{
    ConfigFiles, Executables, ExportedVars, Failure, GitIdentity, LayerText, Put, Scope, Source,
    UserFiles,
};

use crate::{Doctor, Status};

#[derive(Default)]
struct Mem {
    files: Mutex<BTreeMap<String, String>>,
    project: bool,
}

impl ConfigFiles for Mem {
    fn source(&self) -> Source {
        if self.project {
            Source::Project
        } else {
            Source::Home
        }
    }
    fn app_dir(&self) -> String {
        "/work/.ctxloom".to_string()
    }
    fn layers(&self) -> Result<Vec<LayerText>, Failure> {
        let files = self.files.lock().unwrap();
        Ok(
            ["/home/u/.ctxloom/config.yaml", "/work/.ctxloom/config.yaml"]
                .iter()
                .filter_map(|path| {
                    Some(LayerText {
                        path: path.to_string(),
                        text: files.get(*path)?.clone(),
                    })
                })
                .collect(),
        )
    }
    fn layer(&self, _: Scope) -> Result<Option<LayerText>, Failure> {
        Ok(self
            .files
            .lock()
            .unwrap()
            .get("/work/.ctxloom/config.yaml")
            .map(|text| LayerText {
                path: "/work/.ctxloom/config.yaml".to_string(),
                text: text.clone(),
            }))
    }
    fn layer_path(&self, _: Scope) -> String {
        "/work/.ctxloom/config.yaml".to_string()
    }
    fn write_layer(&self, _: Scope, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

impl UserFiles for Mem {
    fn exists(&self, path: &str) -> Result<bool, Failure> {
        Ok(self.files.lock().unwrap().contains_key(path))
    }
    fn is_dir(&self, _: &str) -> Result<bool, Failure> {
        Ok(false)
    }
    fn read_file(&self, path: &str) -> Result<Vec<u8>, Failure> {
        Ok(self.files.lock().unwrap()[path].clone().into_bytes())
    }
    fn read_tree(&self, _: &str) -> Result<ctxloom_ports::TreeFiles, Failure> {
        Ok(Default::default())
    }
    fn write_file(&self, path: &str, bytes: &[u8], _: bool) -> Result<bool, Failure> {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_string(), String::from_utf8(bytes.to_vec()).unwrap());
        Ok(true)
    }
    fn write_tree(&self, _: &str, _: &[Put]) -> Result<(), Failure> {
        Ok(())
    }
}

struct Git(bool);

impl Executables for Git {
    fn find(&self, name: &str) -> Option<String> {
        (self.0 && name == "git").then(|| "/usr/bin/git".to_string())
    }
}

/// Git's answer for the identity it commits with, known or not.
struct Identity(bool);

impl GitIdentity for Identity {
    fn is_known(&self) -> bool {
        self.0
    }
}

/// A launch that exports the claude token, or does not.
struct Token(bool);

impl ExportedVars for Token {
    fn is_exported(&self, name: &str) -> bool {
        self.0 && name == "CLAUDE_CODE_OAUTH_TOKEN"
    }
}

fn doctor(mem: &Arc<Mem>, git: bool) -> Doctor {
    doctor_with_token(mem, git, true)
}

fn doctor_with_token(mem: &Arc<Mem>, git: bool, token: bool) -> Doctor {
    doctor_with(mem, git, true, token)
}

fn doctor_with(mem: &Arc<Mem>, git: bool, identity: bool, token: bool) -> Doctor {
    Doctor::new(
        mem.clone(),
        mem.clone(),
        Arc::new(Git(git)),
        Arc::new(Identity(identity)),
        Auth::new(Arc::new(Token(token)), declared()),
        Some("/home/u"),
        "0.1.0",
    )
}

fn project() -> Arc<Mem> {
    let mem = Arc::new(Mem {
        project: true,
        ..Mem::default()
    });
    mem.files.lock().unwrap().insert(
        "/work/.ctxloom/config.yaml".to_string(),
        "schema_version: 8\n".to_string(),
    );
    mem
}

const GO_AND_RUST: &str = r#"{"hooks":{"PostToolUse":[{"matcher":"Edit|Write","hooks":[{"command":"ctxloom hook stamp-plan"}]}],"SessionStart":[{"hooks":[{"command":"ctxloom hook session-bind"},{"command":"ctxloom hook claude-code execute SessionStart"}]}]}}"#;

/// A retired hook entry in the user's settings is reported as a stale hook, naming the event, command and file, and warns without failing; doctor never rewrites the file.
#[test]
fn a_go_era_entry_is_a_stale_hook_and_the_file_is_left_alone() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/home/u/.claude/settings.json".to_string(),
        GO_AND_RUST.to_string(),
    );
    let report = doctor(&mem, true).report(false);
    let row = row(&report, "stale-hooks");
    assert_eq!(row.status, Status::Warn);
    assert!(
        row.detail
            .contains("PostToolUse runs `ctxloom hook stamp-plan` (~/.claude/settings.json)"),
        "{}",
        row.detail
    );
    assert!(row.detail.ends_with("; 2 entries in all"), "{}", row.detail);
    assert!(!report.failed());
    assert_eq!(
        mem.files.lock().unwrap()["/home/u/.claude/settings.json"],
        GO_AND_RUST
    );
}

fn status(report: &crate::Report, check: &str) -> Status {
    report
        .checks
        .iter()
        .find(|c| c.check == check)
        .unwrap_or_else(|| panic!("no {check}"))
        .status
}

/// A plain project's report carries every documented check marker, each with a detail, and does not fail.
#[test]
fn the_report_carries_every_marker_and_none_fails_on_a_plain_project() {
    let report = doctor(&project(), true).report(false);
    for marker in [
        "git-identity",
        "agents-resolve",
        "credentials",
        "version",
        "hooks-registered",
        "project-config",
        "gitignore",
        "stale-hooks",
        "engine-ingestion",
    ] {
        assert!(report.checks.iter().any(|c| c.check == marker), "{marker}");
    }
    assert!(report.checks.iter().all(|c| !c.detail.is_empty()));
    assert!(!report.failed());
}

/// Every row a report makes is a name that `doctor --check` accepts, and that list has no duplicates.
#[test]
fn every_row_a_report_makes_is_a_name_check_takes() {
    let report = doctor(&project(), true).report(false);
    for row in &report.checks {
        assert!(crate::NAMES.contains(&row.check.as_str()), "{}", row.check);
    }
    let mut names = crate::NAMES.to_vec();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), crate::NAMES.len());
}

/// The scoped dependency report keeps only the git-identity capability probe and drops the setup checks.
#[test]
fn deps_narrows_to_the_capability_probes() {
    let report = doctor(&project(), true).report(true);
    assert_eq!(report.checks.len(), 1);
    assert_eq!(report.checks[0].check, "git-identity");
}

/// The stale-hooks row warns about stale entries in both the project's and the user's settings, labelling each file and giving the total.
#[test]
fn the_stale_row_names_the_stale_entries_of_the_project_and_the_user() {
    let mem = project();
    let stale = r#"{"hooks":{"SessionStart":[{"hooks":[{"command":"ctxloom hook inject-context abc"},{"command":"ctxloom hook claude-code execute SessionStart"}]}]}}"#;
    mem.files
        .lock()
        .unwrap()
        .insert("/work/.claude/settings.json".to_string(), stale.to_string());
    mem.files.lock().unwrap().insert(
        "/home/u/.claude/settings.json".to_string(),
        stale.to_string(),
    );
    let report = doctor(&mem, true).report(false);
    let row = row(&report, "stale-hooks");
    assert_eq!(row.status, Status::Warn);
    assert!(
        row.detail.contains("(.claude/settings.json)"),
        "{}",
        row.detail
    );
    assert!(row.detail.ends_with("; 2 entries in all"), "{}", row.detail);
}

/// A doctor told the running binary's name reads that program's hook entries as its own: stale ones are found and live ones satisfy the hooks-registered row.
#[test]
fn a_doctor_calling_another_program_reads_that_programs_entries() {
    let mem = project();
    let settings = r#"{"hooks":{"SessionStart":[{"hooks":[{"command":"ctxloom-other hook inject-context abc"},{"command":"ctxloom-other hook claude-code execute SessionStart"}]}]}}"#;
    mem.files.lock().unwrap().insert(
        "/work/.claude/settings.json".to_string(),
        settings.to_string(),
    );
    let doctor = doctor(&mem, true).calling("ctxloom-other");
    let report = doctor.report(false);
    assert_eq!(status(&report, "stale-hooks"), Status::Warn);
    assert_eq!(status(&report, "hooks-registered"), Status::Ok);
}

/// The git-identity row is git's own answer where ctxloom runs, and a .gitconfig in the doctor's home is never consulted either way.
#[test]
fn the_git_identity_is_gits_answer_and_never_the_homes_gitconfig() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/home/u/.gitconfig".to_string(),
        "[user]\n\tname = A\n\temail = a@b.c\n".to_string(),
    );
    let unknown = doctor_with(&mem, true, false, true).report(true);
    assert_eq!(status(&unknown, "git-identity"), Status::Warn);
    assert!(unknown.checks[0].detail.contains("has no identity"));
    let known = doctor_with(&project(), true, true, true).report(true);
    assert_eq!(status(&known, "git-identity"), Status::Ok);
}

/// With no git on the PATH the identity row says so, whatever an identity would have answered.
#[test]
fn without_git_the_row_says_git_is_missing() {
    let report = doctor_with(&project(), false, true, true).report(true);
    assert!(report.checks[0].detail.contains("not on the PATH"));
}

/// Outside a project the setup marker warns and project files are not read.
#[test]
fn without_a_project_the_marker_warns_and_project_files_are_not_read() {
    let mem = Arc::new(Mem::default());
    let report = doctor(&mem, false).report(false);
    assert_eq!(status(&report, "project-config"), Status::Warn);
    assert_eq!(status(&report, "git-identity"), Status::Warn);
}

/// A report fails only when some row has Fail status; warnings and info rows never fail it.
#[test]
fn a_report_fails_only_when_a_row_fails() {
    let row = |status| crate::Check {
        check: "M".to_string(),
        name: "n".to_string(),
        status,
        detail: String::new(),
        remedy: String::new(),
    };
    let report = |statuses: &[Status]| crate::Report {
        checks: statuses.iter().map(|s| row(*s)).collect(),
    };
    assert!(report(&[Status::Ok, Status::Fail]).failed());
    assert!(!report(&[Status::Ok, Status::Warn, Status::Info]).failed());
}

/// A configured credential that is missing fails the report, while with the built-in source it only warns because the primary can sign in; present credentials are OK.
#[test]
fn a_missing_credential_fails_the_report_only_when_nothing_can_run() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/work/.ctxloom/config.yaml".to_string(),
        "schema_version: 9\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {CLAUDE_CODE_OAUTH_TOKEN: \"${env:CLAUDE_CODE_OAUTH_TOKEN}\"}\n".to_string(),
    );
    let report = doctor_with_token(&mem, true, false).report(false);
    assert_eq!(status(&report, "credentials"), Status::Fail);
    assert!(report.failed());
    let report = doctor_with_token(&mem, true, true).report(false);
    assert_eq!(status(&report, "credentials"), Status::Ok);
    assert!(!report.failed());
    let report = doctor_with_token(&project(), true, false).report(false);
    assert_eq!(status(&report, "credentials"), Status::Warn);
    assert!(!report.failed());
    let report = doctor_with_token(&project(), true, true).report(false);
    assert_eq!(status(&report, "credentials"), Status::Ok);
    assert!(!report.failed());
}

/// The home's config is a layer too, so its login auth mode stands where the project says nothing.
#[test]
fn the_homes_auth_mode_is_read_with_the_projects_config() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/home/u/.ctxloom/config.yaml".to_string(),
        "schema_version: 9\nengines:\n  claude-code:\n    auth: login\n".to_string(),
    );
    let report = doctor_with_token(&mem, true, false).report(false);
    assert_eq!(status(&report, "credentials"), Status::Info);
}

fn row(report: &crate::Report, check: &str) -> crate::Check {
    report
        .checks
        .iter()
        .find(|c| c.check == check)
        .unwrap_or_else(|| panic!("no {check}"))
        .clone()
}

/// A config that every run would refuse, such as an unknown key, fails the setup marker in the run's own words with a remedy, and fails the report.
#[test]
fn a_config_every_run_refuses_fails_the_setup_marker_in_the_runs_words() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/work/.ctxloom/config.yaml".to_string(),
        "schema_version: 9\nsync:\n  auto_sync: true\n".to_string(),
    );
    let report = doctor(&mem, true).report(false);
    let marker = row(&report, "project-config");
    assert_eq!(marker.status, Status::Fail, "{marker:?}");
    assert!(
        marker
            .detail
            .contains("failed to load config: the config breaks its schema")
            && marker.detail.contains("unknown key `sync.auto_sync`")
            && marker.detail.contains("/work/.ctxloom/config.yaml"),
        "{}",
        marker.detail
    );
    assert_eq!(
        marker.remedy,
        "remove or rename the key in config.yaml (ctxloom config edit)"
    );
    assert!(report.failed());
}

/// The home's config layer is validated as a run reads it, and a bad one fails the setup marker naming its path.
#[test]
fn a_home_config_every_run_refuses_fails_the_setup_marker() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/home/u/.ctxloom/config.yaml".to_string(),
        "schema_version: 9\nzzz: 1\n".to_string(),
    );
    let marker = row(&doctor(&mem, true).report(false), "project-config");
    assert_eq!(marker.status, Status::Fail);
    assert!(
        marker.detail.contains("/home/u/.ctxloom/config.yaml"),
        "{}",
        marker.detail
    );
}

/// Private state that git can see warns naming what is exposed and the init remedy; the nested ignore rules init writes silence it.
#[test]
fn private_state_git_can_see_is_a_gitignore_warning() {
    let mem = project();
    let check = row(&doctor(&mem, true).report(false), "gitignore");
    assert_eq!(check.status, Status::Warn, "{check:?}");
    assert!(
        check.detail.contains("/state") && check.detail.contains("/cache"),
        "{}",
        check.detail
    );
    assert_eq!(check.remedy, "ctxloom init");
    // No session home is under the project: the message names what is.
    assert!(!check.detail.contains("session homes"), "{}", check.detail);
    assert!(check.detail.contains("lock"), "{}", check.detail);

    mem.files.lock().unwrap().insert(
        "/work/.ctxloom/.gitignore".to_string(),
        "# ctxloom\n/cache\n/project-id\n/state\n*.lock\n".to_string(),
    );
    let check = row(&doctor(&mem, true).report(false), "gitignore");
    assert_eq!(check.status, Status::Ok, "{check:?}");
}

/// The same private-state rules in the root .gitignore also keep the gitignore row quiet.
#[test]
fn private_state_ignored_from_the_root_gitignore_is_quiet() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/work/.gitignore".to_string(),
        ".ctxloom/cache/\n.ctxloom/project\n.ctxloom/state/\n*.lock\n".to_string(),
    );
    let check = row(&doctor(&mem, true).report(false), "gitignore");
    assert_eq!(check.status, Status::Ok, "{check:?}");
}

/// When only one private-state pattern is missing, the warning names that one alone.
#[test]
fn a_private_state_pattern_left_out_is_named() {
    let mem = project();
    mem.files.lock().unwrap().insert(
        "/work/.ctxloom/.gitignore".to_string(),
        "/cache\n/project-id\n*.lock\n".to_string(),
    );
    let check = row(&doctor(&mem, true).report(false), "gitignore");
    assert_eq!(check.status, Status::Warn);
    assert!(check.detail.contains("/state"), "{}", check.detail);
    assert!(!check.detail.contains("/cache"), "{}", check.detail);
}

/// With no home known none of the user's files is read, with no fallback to another home, which would be the two-homes defect.
#[test]
fn without_her_home_none_of_her_files_is_read() {
    let mem = project();
    let stale =
        r#"{"hooks":{"SessionStart":[{"hooks":[{"command":"ctxloom hook inject-context abc"}]}]}}"#;
    mem.files.lock().unwrap().insert(
        "/home/u/.claude/settings.json".to_string(),
        stale.to_string(),
    );
    let doctor = Doctor::new(
        mem.clone(),
        mem.clone(),
        Arc::new(Git(true)),
        Arc::new(Identity(true)),
        Auth::new(Arc::new(Token(true)), declared()),
        None,
        "0.1.0",
    );
    let report = doctor.report(false);
    assert_eq!(status(&report, "stale-hooks"), Status::Ok);
    assert!(report
        .checks
        .iter()
        .all(|c| !c.detail.contains("~/.claude")));
    assert!(doctor_with(&mem, true, true, true)
        .report(false)
        .checks
        .iter()
        .any(|c| c.check == "stale-hooks" && c.status == Status::Warn));
}

/// A doctor asked to report losses adds a not-carried row that warns naming each agent and what its engine cannot carry.
#[test]
fn a_doctor_reporting_losses_warns_of_each() {
    use library_application::{AgentLosses, NotCarried};
    let report = doctor(&project(), true)
        .reporting_losses(Box::new(|| {
            vec![AgentLosses {
                agent: "dev".to_string(),
                engine: "opencode".to_string(),
                not_carried: vec![NotCarried {
                    engine: "opencode".to_string(),
                    surface: "hooks".to_string(),
                    event: "session_end".to_string(),
                    reason: "no session_end".to_string(),
                }],
            }]
        }))
        .report(false);
    let lost = row(&report, "not-carried");
    assert_eq!(lost.status, Status::Warn);
    assert!(lost.detail.contains("agent dev on opencode cannot carry"));
}

/// A doctor asked to report unresolved agents fails the agents row naming each agent that does not resolve.
#[test]
fn a_doctor_reporting_unresolved_agents_fails_the_agents_row() {
    use library_application::AgentUnresolved;
    let report = doctor(&project(), true)
        .reporting_unresolved(Box::new(|| {
            vec![AgentUnresolved {
                agent: "dev".to_string(),
                problems: vec!["bundle not found: mystd".to_string()],
                fix: String::new(),
            }]
        }))
        .report(false);
    let agents = row(&report, "agents-resolve");
    assert_eq!(agents.status, Status::Fail);
    assert!(
        agents.detail.contains("agent dev does not resolve"),
        "{}",
        agents.detail
    );
}

/// The project's foreign worktrees, as a fake lists them, recording where it
/// was asked.
struct Foreign(Mutex<Vec<String>>);

impl ctxloom_ports::ForeignWorktrees for Foreign {
    fn foreign(&self, project_dir: &str) -> ctxloom_ports::ForeignListing {
        self.0.lock().unwrap().push(project_dir.to_string());
        ctxloom_ports::ForeignListing::Listed(vec![ctxloom_ports::ForeignWorktree {
            path: "/w/proj--stale".to_string(),
            branch: "stale".to_string(),
            merged: Some(false),
            dirty: Some(true),
        }])
    }
}

/// The foreign-worktrees row is asked of the project's root and sits just before the engine-ingestion limit, which stays last; without the port there is no such row.
#[test]
fn the_foreign_worktrees_row_is_asked_of_the_project_and_precedes_the_stated_limit() {
    let mem = project();
    let foreign = Arc::new(Foreign(Mutex::new(Vec::new())));
    let report = doctor(&mem, true)
        .reporting_worktrees(foreign.clone())
        .report(false);
    let markers: Vec<&str> = report.checks.iter().map(|c| c.check.as_str()).collect();
    let n = markers.len();
    assert_eq!(markers[n - 2], "foreign-worktrees", "{markers:?}");
    assert_eq!(markers[n - 1], "engine-ingestion");
    assert_eq!(report.checks[n - 2].status, Status::Warn);
    assert_eq!(*foreign.0.lock().unwrap(), ["/work"]);
    let plain = doctor(&mem, true).report(false);
    assert!(!plain.checks.iter().any(|c| c.check == "foreign-worktrees"));
}

/// Outside a project the foreign-worktrees row is informational and the port is never asked.
#[test]
fn outside_a_project_the_foreign_worktrees_row_asks_nothing() {
    let mem = Arc::new(Mem::default());
    let foreign = Arc::new(Foreign(Mutex::new(Vec::new())));
    let report = doctor(&mem, true)
        .reporting_worktrees(foreign.clone())
        .report(false);
    let row = report
        .checks
        .iter()
        .find(|c| c.check == "foreign-worktrees")
        .expect("the row");
    assert_eq!(row.status, Status::Info);
    assert!(foreign.0.lock().unwrap().is_empty());
}

/// A doctor asked for stale distilled forms adds a warning row naming each before the engine-ingestion limit; one not asked has no such row.
#[test]
fn a_doctor_reporting_stale_distilled_forms_warns_of_each_before_the_stated_limit() {
    let mem = project();
    let report = doctor(&mem, true)
        .reporting_stale_distilled(Box::new(|| vec!["demo#fragments/rules".to_string()]))
        .report(false);
    let markers: Vec<&str> = report.checks.iter().map(|c| c.check.as_str()).collect();
    let n = markers.len();
    assert_eq!(markers[n - 2], "stale-distilled", "{markers:?}");
    assert_eq!(markers[n - 1], "engine-ingestion");
    let stale = row(&report, "stale-distilled");
    assert_eq!(stale.status, Status::Warn);
    assert!(stale.detail.contains("demo#fragments/rules"));
    let plain = doctor(&mem, true).report(false);
    assert!(!plain.checks.iter().any(|c| c.check == "stale-distilled"));
}

/// A doctor asked to report companions puts their row just before the engine-ingestion limit, which stays last.
#[test]
fn the_companions_row_comes_just_before_the_stated_limit() {
    let report = doctor(&project(), true)
        .reporting_companions(Box::new(|| library_application::Outcome {
            result: Ok(Vec::new()),
            notices: Vec::new(),
        }))
        .report(false);
    let markers: Vec<&str> = report.checks.iter().map(|c| c.check.as_str()).collect();
    let n = markers.len();
    assert_eq!(
        markers[n - 2..],
        ["companions", "engine-ingestion"],
        "{markers:?}"
    );
}

/// This home's holds, as the port surveys them (s4-Q14, H4).
struct Held(Vec<run_ports::HoldSummary>);

impl run_ports::HeldFacts for Held {
    fn hold(
        &self,
        _: &uuid::Uuid,
        _: run_ports::HeldFact,
    ) -> Result<run_ports::Held, run_ports::HoldError> {
        unreachable!("doctor holds nothing")
    }

    fn hold_command(
        &self,
        _: &uuid::Uuid,
        _: run_ports::HeldCommand,
    ) -> Result<run_ports::Held, run_ports::HoldError> {
        unreachable!("doctor holds nothing")
    }

    fn count(&self, _: &uuid::Uuid) -> Result<u64, run_ports::HoldError> {
        unreachable!("doctor counts nothing")
    }

    fn holds_command(&self, _: &uuid::Uuid, _: &str) -> Result<bool, run_ports::HoldError> {
        Ok(false)
    }

    fn is_empty(&self, _: &uuid::Uuid) -> Result<bool, run_ports::HoldError> {
        unreachable!("doctor asks no emptiness")
    }

    fn sessions(&self) -> Result<Vec<uuid::Uuid>, run_ports::HoldError> {
        Ok(self.0.iter().map(|s| s.root).collect())
    }

    fn take(&self, _: &uuid::Uuid) -> Result<Option<run_ports::Batch>, run_ports::HoldError> {
        unreachable!("doctor delivers nothing")
    }

    fn discard(&self, _: &uuid::Uuid) -> Result<u64, run_ports::HoldError> {
        unreachable!("doctor discards nothing (owner H-Q7 (a))")
    }

    fn survey(&self) -> Result<Vec<run_ports::HoldSummary>, run_ports::HoldError> {
        Ok(self.0.clone())
    }
}

/// A doctor asked to report held facts adds the holds row judged against the given version stamp, before the engine-ingestion limit; a newer ctxloom's facts warn, advisory only, and without the port there is no row.
#[test]
fn a_doctor_reporting_the_holds_has_their_row_before_the_stated_limit() {
    let mem = project();
    let name = "projects/calm-otter/sessions/brisk-copper-moth";
    let held = Held(vec![run_ports::HoldSummary {
        root: sessions::SessionName::parse(name).unwrap().id(),
        session: Some(name.to_string()),
        facts: 3,
        gaps: 0,
        commands: 0,
        bytes: 10,
        stamps: vec!["v0.5.0-fed4321".to_string()],
        oldest: None,
        set_aside: 0,
        unreadable: false,
        bad_tail: false,
    }]);
    let report = doctor(&mem, true)
        .reporting_holds(Arc::new(held), "v0.4.0-abc1234", 1_794_700_800)
        .report(false);
    let markers: Vec<&str> = report.checks.iter().map(|c| c.check.as_str()).collect();
    let n = markers.len();
    assert_eq!(markers[n - 2], crate::HELD_FACTS_CHECK, "{markers:?}");
    assert_eq!(markers[n - 1], "engine-ingestion");
    assert_eq!(
        report.checks[n - 2].status,
        Status::Warn,
        "a newer ctxloom's"
    );
    assert!(report.checks[n - 2].detail.contains("brisk-copper-moth"));
    let plain = doctor(&mem, true).report(false);
    assert!(!plain
        .checks
        .iter()
        .any(|c| c.check == crate::HELD_FACTS_CHECK));
    // Doctor's json says the row as the others are said.
    assert!(!report.failed(), "a warning is advisory");
}

/// A doctor asked what the supervisor's broker is has the `broker` row, just
/// before the stated limit; one not asked has none.
#[test]
fn a_doctor_reporting_the_broker_has_its_row_before_the_stated_limit() {
    let mem = project();
    let report = doctor(&mem, true)
        .reporting_broker(Box::new(|| crate::BrokerFindings {
            on: true,
            sibling: crate::Sibling::Missing {
                path: "/l/nats-server".to_string(),
            },
        }))
        .report(false);
    let markers: Vec<&str> = report.checks.iter().map(|c| c.check.as_str()).collect();
    let n = markers.len();
    assert_eq!(
        markers[n - 2..],
        ["broker", "engine-ingestion"],
        "{markers:?}"
    );
    assert_eq!(row(&report, "broker").status, Status::Fail);
    assert!(report.failed());
    let plain = doctor(&mem, true).report(false);
    assert!(!plain.checks.iter().any(|c| c.check == "broker"));
}

/// A doctor asked to survey the dead letters has the `dead-letters` row just
/// before the stated limit; one not asked has none.
#[test]
fn a_doctor_reporting_dead_letters_has_its_row_before_the_stated_limit() {
    let mem = project();
    let report = doctor(&mem, true)
        .reporting_dead_letters(Box::new(|| {
            Ok(vec![crate::DeadLetterFinding {
                component: "session-index".to_string(),
                stream: "sessions/0192".to_string(),
                session: Some("brisk-copper-moth".to_string()),
                why: "ANGZARR_REASON_UNHANDLED_HANDLER_ERROR".to_string(),
            }])
        }))
        .report(false);
    let markers: Vec<&str> = report.checks.iter().map(|c| c.check.as_str()).collect();
    let n = markers.len();
    assert_eq!(
        markers[n - 2..],
        [crate::DEAD_LETTERS_CHECK, "engine-ingestion"],
        "{markers:?}"
    );
    assert_eq!(report.checks[n - 2].status, Status::Warn);
    assert!(!report.failed(), "a warning is advisory");
    let plain = doctor(&mem, true).report(false);
    assert!(!plain
        .checks
        .iter()
        .any(|c| c.check == crate::DEAD_LETTERS_CHECK));
}

/// A doctor asked what version the engine binary is has the `engine-version` row just before the stated limit; one not asked has none.
#[test]
fn a_doctor_reporting_the_engine_version_has_its_row_before_the_stated_limit() {
    let mem = project();
    let report = doctor(&mem, true)
        .reporting_engine_version(Box::new(|| crate::EngineVersionFindings {
            engine: "opencode".to_string(),
            pinned: "1.18.4".to_string(),
            found: Ok("1.0.0".to_string()),
        }))
        .report(false);
    let markers: Vec<&str> = report.checks.iter().map(|c| c.check.as_str()).collect();
    let n = markers.len();
    assert_eq!(
        markers[n - 2..],
        ["engine-version", "engine-ingestion"],
        "{markers:?}"
    );
    assert_eq!(row(&report, "engine-version").status, Status::Warn);
    assert!(!report.failed(), "a warning is advisory");
    let plain = doctor(&mem, true).report(false);
    assert!(!plain.checks.iter().any(|c| c.check == "engine-version"));
}
