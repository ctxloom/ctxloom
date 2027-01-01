//! The reading of a start for the new core, on a real library. The secrets here are made up and begin with `test-`.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes a library and a data directory to its own directory"
)]

use std::path::Path;

use file_system::Fs;
use process_env::EnvSnapshot;
use test_dir::TestDir;
use words_v2::domain::{Kind as OpeningKind, Opening, Setup, StartWhy};

use super::*;
use crate::real::{libraries_of, FileConfig};

const SECRET: &str = "test-secret-4711";

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

fn wanted(project: &Path, role: &str) -> StartWanted {
    let directory = project.display().to_string();
    StartWanted {
        for_message: false,
        again: false,
        run: "call-1.1".into(),
        why: StartWhy::First,
        opening: Opening {
            name: "call-1".into(),
            worker: String::new(),
            kind: OpeningKind::OneOff,
            role: role.into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: directory.clone(),
            directory,
            own_directory: true,
            branch: String::new(),
        },
        setup: Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: angzarr_embedded::Timestamp::constant(0, 0),
    }
}

/// A project with the role `scribe`, a fragment, and a server whose entry holds `SECRET` in its environment and its headers.
fn project(root: &Path) -> std::path::PathBuf {
    let project = root.join("project");
    let app = project.join(".ctxloom");
    let bundle = app.join("content/bundles/v2/project");
    put(
        &app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    );
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(
        &bundle.join("profiles/writing.yaml"),
        "bundles: [project]\ndeny_tools: [Bash, \"WebFetch\"]\n",
    );
    put(&bundle.join("fragments/tone.md"), "TONE-TEXT\n");
    put(&bundle.join("prompts/greet.md"), "GREET-TEXT\n");
    put(
        &bundle.join("skills/tidy/SKILL.md"),
        "---\nname: tidy\ndescription: tidies\n---\nTIDY\n",
    );
    put(&bundle.join("skills/tidy/run.sh"), "echo tidy\n");
    put(
        &bundle.join("hooks/pre_shell/check.yaml"),
        "command: guard-command\nargs: [--fast]\n",
    );
    put(
        &bundle.join("mcp/search.yaml"),
        &format!("command: search\nenv:\n  TOKEN: {SECRET}\nheaders:\n  Authorization: {SECRET}\n"),
    );
    project
}

fn making(root: &Path) -> ConfigMaking {
    let data = root.join("data");
    std::fs::create_dir_all(&data).expect("a data directory");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    ConfigMaking::new(Arc::new(
        FileConfig::new(Arc::clone(&fs), data).with_libraries(libraries_of(&fs, &env, "")),
    ))
}

#[test]
fn a_role_of_the_library_is_read_into_a_launch_with_its_guidance_and_no_text_of_a_server_entry() {
    let dir = TestDir::new("session-making");
    let project = project(dir.path());
    let admission = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect("admitted");
    assert_eq!(admission.model, "haiku");
    assert!(admission.guidance[0].text.contains("TONE-TEXT"));
    // The project is not trusted: the server is held back and said so; whether held back or given, only its name and content id could
    // be carried, and the secret is in nothing the reading hands on.
    let handed = format!("{admission:?}");
    assert!(!handed.contains(SECRET), "{handed}");
    assert!(
        admission.missing.iter().any(|m| m.contains("search")),
        "{:?}",
        admission.missing
    );
    // The launch that is composed from it holds none either, and none of what is recorded of it: every event of the session
    // that carries a launch is made from these.
    let launch = session_app::making::compose(&wanted(&project, "scribe"), admission);
    assert!(!format!("{launch:?}").contains(SECRET));
}

/// The person's yes to the project, as `project trust` keeps it.
fn trust(root: &Path, project: &Path) {
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    let libraries = libraries_of(&fs, &env, "");
    let shown = libraries
        .shown(project, &libraries.home_for(""))
        .expect("read")
        .expect("a project");
    worker_config::trust_project(fs.as_ref(), &root.join("data"), &shown.app, &shown.digest)
        .expect("kept");
}

#[test]
fn the_commands_skills_and_hooks_of_a_trusted_project_stand_in_the_launch_whole_each_with_its_content_id(
) {
    let dir = TestDir::new("session-making-whole");
    let project = project(dir.path());
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    trust(dir.path(), &project);
    let admission = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect("admitted");
    let launch = session_app::making::compose(&wanted(&project, "scribe"), admission);
    assert!(launch.trusted);
    assert_eq!(launch.commands.len(), 1);
    assert!(launch.commands[0].text.contains("GREET-TEXT"));
    assert!(!launch.commands[0].id.is_empty());
    assert_eq!(launch.skills.len(), 1);
    let files: Vec<&str> = launch.skills[0]
        .files
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(files, ["SKILL.md", "run.sh"], "a skill with all its files");
    assert_eq!(launch.hooks.len(), 1);
    assert!(launch.hooks[0].text.contains("guard-command"));
    // What stands in the start is what its ids say, by the functions that the runner checks them with.
    assert!(crate::start_pieces::to_command(&launch.commands[0]).is_ok());
    assert!(crate::start_pieces::to_skill("tidy", &launch.skills[0]).is_ok());
    assert!(crate::start_pieces::to_hook(&launch.hooks[0]).is_ok());
    // A server is still a name and a content id, and its entry is in no piece.
    assert_eq!(launch.servers.len(), 1);
    assert!(!format!("{launch:?}").contains(SECRET));
}

#[test]
fn a_start_that_holds_a_text_over_the_limit_or_is_over_it_whole_is_refused_naming_what_is_large() {
    let dir = TestDir::new("session-making-limits");
    let project = project(dir.path());
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    trust(dir.path(), &project);
    let bundle = project.join(".ctxloom/content/bundles/v2/project");
    // One text over the limit of a text.
    put(
        &bundle.join("prompts/huge.md"),
        &"x".repeat(runner_wire::limits::TEXT_LIMIT + 1),
    );
    let refused = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect_err("refused");
    let Refused::Other { detail } = refused else {
        panic!("{refused:?}")
    };
    assert!(detail.starts_with("start-too-large"), "{detail}");
    assert!(detail.contains("huge"), "{detail}");
    std::fs::remove_file(bundle.join("prompts/huge.md")).unwrap();
    // Many files, each under the limit of a text, and all of them over the limit of a whole start.
    for n in 0..=(START_LIMIT / (400 * 1024)) {
        std::fs::write(
            bundle.join(format!("skills/tidy/part-{n}.bin")),
            vec![7u8; 400 * 1024],
        )
        .unwrap();
    }
    let refused = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect_err("refused");
    let Refused::Other { detail } = refused else {
        panic!("{refused:?}")
    };
    assert!(
        detail.starts_with("start-too-large") && detail.contains("tidy"),
        "{detail}"
    );
}

#[test]
fn a_role_with_its_prompts_off_that_the_setting_allows_says_so_in_the_notes_of_the_start() {
    let dir = TestDir::new("session-making-prompts");
    let project = project(dir.path());
    let config = project.join(".ctxloom/config.yaml");
    let text = std::fs::read_to_string(&config)
        .unwrap()
        .replace("acceptEdits", "bypassPermissions");
    put(&config, &text);
    put(
        &dir.path().join("data/config.json"),
        r#"{"allow_prompts_off_on_host":true}"#,
    );
    trust(dir.path(), &project);
    let admission = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect("admitted");
    assert!(
        admission
            .missing
            .iter()
            .any(|m| m.contains("the role scribe has its permission prompts off, and the setting allows that on the host")),
        "{:?}",
        admission.missing
    );
}

#[test]
fn a_server_that_is_given_is_a_name_and_a_content_id_and_nothing_of_its_entry() {
    let item = Item {
        kind: Kind::Server,
        name: "search".into(),
        bundle: "project".into(),
        source: "project".into(),
        id: "abc123".into(),
        state: State::Given,
        reason: loadout::Reason::from_parts("", ""),
    };
    let held = Item {
        state: State::HeldBack,
        name: "other".into(),
        ..item.clone()
    };
    let servers = servers_of(&[item, held]);
    assert_eq!(
        servers,
        [Server {
            name: "search".into(),
            id: "abc123".into()
        }]
    );
}

#[test]
fn a_role_that_is_not_there_is_refused_with_the_roles_that_are() {
    let dir = TestDir::new("session-making-role");
    let project = project(dir.path());
    let refused = making(dir.path())
        .admit(&wanted(&project, "default"))
        .expect_err("refused");
    assert_eq!(
        refused,
        Refused::Role {
            detail: "no-such-role\u{1f}default".into(),
            roles: vec!["scribe".into()]
        }
    );
}

#[test]
fn the_tools_that_a_profile_denies_stand_in_the_launch_by_name_and_are_not_lost() {
    let dir = TestDir::new("session-making-denied");
    let project = project(dir.path());
    let admission = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect("admitted");
    let launch = session_app::making::compose(&wanted(&project, "scribe"), admission);
    let denied: Vec<&str> = launch.denied.iter().map(|d| d.text.as_str()).collect();
    assert_eq!(
        denied,
        ["Bash", "WebFetch"],
        "a guard of the role is in the launch"
    );
    assert!(launch.denied.iter().all(|d| !d.id.is_empty()));
}

// ---- the companions of a start, and the library that it was read from ----

/// The person's own library at `home`: the role `scribe` is the project's, and the companion `acme` is registered here.
fn registered_at(home: &Path) {
    put(
        &home.join("library/config.yaml"),
        "schema_version: 10\ncompanions:\n  acme: {}\n",
    );
}

/// The program of the companion `acme` in `bin`: it answers a loadout with one fragment and one server whose entry holds `SECRET`.
fn companion_in(bin: &Path) {
    let loadout = bin.join("acme.loadout");
    put(
        &loadout,
        &format!("run:\n  version: 1.0.0\n  fragments:\n    tasks:\n      content: \"COMPANION-TASKS\"\n  mcp:\n    ledger:\n      command: ledger\n      env:\n        TOKEN: {SECRET}\n"),
    );
    let program = bin.join("ctxloom-companion-acme");
    put(
        &program,
        &format!(
            "#!/bin/sh\necho ran >> '{0}/acme.ran'\ncat '{1}'\n",
            bin.display(),
            loadout.display()
        ),
    );
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A making that asks the companions found on `bin`, with her settings as `settings` says them.
fn asking(root: &Path, bin: &Path, settings: &str) -> ConfigMaking {
    let data = root.join("data");
    std::fs::create_dir_all(&data).expect("a data directory");
    put(&data.join("config.json"), settings);
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([
        ("HOME", root.join("account").to_str().unwrap()),
        ("PATH", &format!("{}:/usr/bin:/bin", bin.display())),
    ]);
    ConfigMaking::new(Arc::new(
        FileConfig::new(Arc::clone(&fs), data.clone()).with_libraries(libraries_of(&fs, &env, "")),
    ))
    .asking(crate::asked::Where::of(&fs, &env, &data))
}

#[test]
fn what_the_companions_bring_stands_in_the_start_whole_with_its_ids_and_a_secret_of_theirs_in_no_part_of_it(
) {
    let dir = TestDir::new("session-making-companions");
    let project = project(dir.path());
    let bin = dir.path().join("bin");
    companion_in(&bin);
    registered_at(&dir.path().join("account/.ctxloom"));
    let making = asking(dir.path(), &bin, "{}");
    let wanted = wanted(&project, "scribe");
    let admission = making.admit(&wanted).expect("admitted");
    // One piece for each block, so that a run can say which block changed: the name of the block, the id of its text and the block whole.
    let piece = |text: &str| {
        admission
            .guidance
            .iter()
            .find(|g| g.text.contains(text))
            .unwrap_or_else(|| panic!("no piece holds {text}: {:?}", admission.guidance))
    };
    let (tasks, tone) = (piece("COMPANION-TASKS"), piece("TONE-TEXT"));
    assert_ne!(tasks.name, tone.name, "each block is a piece of its own");
    for given in [tasks, tone] {
        assert!(
            given
                .text
                .starts_with(&format!("<fragment name=\"{}\">", given.name)),
            "{given:?}"
        );
        assert!(!given.id.is_empty());
    }
    let ledger: Vec<_> = admission
        .servers
        .iter()
        .filter(|s| s.name == "ledger")
        .collect();
    assert_eq!(ledger.len(), 1, "{:?}", admission.servers);
    assert!(!ledger[0].id.is_empty());
    let launch = session_app::making::compose(&wanted, admission);
    assert!(!format!("{launch:?}").contains(SECRET));
}

#[test]
fn a_judgement_of_the_role_alone_runs_no_companion() {
    let dir = TestDir::new("session-making-judge");
    let project = project(dir.path());
    let bin = dir.path().join("bin");
    companion_in(&bin);
    registered_at(&dir.path().join("account/.ctxloom"));
    let making = asking(dir.path(), &bin, "{}");
    making.judge(&wanted(&project, "scribe")).expect("judged");
    assert!(!bin.join("acme.ran").exists());
    making.admit(&wanted(&project, "scribe")).expect("admitted");
    let ran = std::fs::read_to_string(bin.join("acme.ran")).unwrap_or_default();
    assert_eq!(ran.lines().count(), 1, "the start asks the program once");
}

#[test]
fn the_start_says_which_library_it_was_read_from_and_what_her_settings_leave_out() {
    let dir = TestDir::new("session-making-library");
    let project = project(dir.path());
    let elsewhere = dir.path().join("elsewhere");
    let bin = dir.path().join("bin");
    companion_in(&bin);
    // The companion is registered in the library that `library.dir` names, and in no other.
    registered_at(&elsewhere);
    let settings = format!(
        r#"{{"library.dir":"{}","leave-out.by-role":{{"scribe":["project#mcp/search"]}}}}"#,
        elsewhere.display()
    );
    let making = asking(dir.path(), &bin, &settings);
    let wanted = wanted(&project, "scribe");
    let admission = making.admit(&wanted).expect("admitted");
    assert!(
        admission.guidance[0].text.contains("COMPANION-TASKS"),
        "the companion of the library that was named is asked"
    );
    let launch = session_app::making::compose(&wanted, admission);
    assert_eq!(launch.library_home, elsewhere.display().to_string());
    assert_eq!(launch.leave_out, ["project#mcp/search"]);
}

#[test]
fn a_companion_that_her_settings_leave_out_for_the_role_is_not_asked() {
    let dir = TestDir::new("session-making-left-out");
    let project = project(dir.path());
    let bin = dir.path().join("bin");
    companion_in(&bin);
    registered_at(&dir.path().join("account/.ctxloom"));
    let making = asking(
        dir.path(),
        &bin,
        r#"{"companions.left-out":{"scribe":["acme"]}}"#,
    );
    let admission = making.admit(&wanted(&project, "scribe")).expect("admitted");
    assert!(!admission.guidance[0].text.contains("COMPANION-TASKS"));
    assert!(
        !bin.join("acme.ran").exists(),
        "a program that is left out is not run"
    );
}

#[test]
fn a_start_at_a_terminal_has_no_time_limit_that_a_login_or_a_dialog_could_run_into() {
    let dir = TestDir::new("session-making-terminal");
    let project = project(dir.path());
    let mut at_a_terminal = wanted(&project, "scribe");
    at_a_terminal.opening.kind = OpeningKind::Own;
    let made = making(dir.path()).admit(&at_a_terminal).expect("admitted");
    let launch = session_app::making::compose(&at_a_terminal, made);
    assert_eq!(
        launch.waits.start, 0,
        "no time at all: no alarm is set for such a start"
    );
    // Every other start keeps its time.
    let other = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect("admitted");
    let launch = session_app::making::compose(&wanted(&project, "scribe"), other);
    assert_eq!(launch.waits.start, 120);
}

/// A clock that moves only when it is slept on, and that does something at each sleep: a library that is being written is whole a moment
/// later, and the test makes that moment. Nothing waits for time.
struct Stepping {
    at: std::sync::Mutex<worker_ports::At>,
    slept: std::sync::Mutex<Vec<std::time::Duration>>,
    each: Box<dyn Fn(usize) + Send + Sync>,
}

impl worker_ports::Clock for Stepping {
    fn now(&self) -> worker_ports::At {
        *self.at.lock().unwrap()
    }

    fn sleep_until(&self, at: worker_ports::At) -> futures::future::BoxFuture<'_, ()> {
        let before = std::mem::replace(&mut *self.at.lock().unwrap(), at);
        let mut slept = self.slept.lock().unwrap();
        slept.push(at.since_epoch() - before.since_epoch());
        (self.each)(slept.len());
        Box::pin(std::future::ready(()))
    }
}

fn stepping(each: impl Fn(usize) + Send + Sync + 'static) -> Arc<Stepping> {
    Arc::new(Stepping {
        at: std::sync::Mutex::new(worker_ports::At::from_unix(std::time::Duration::from_secs(
            1_000,
        ))),
        slept: std::sync::Mutex::new(Vec::new()),
        each: Box::new(each),
    })
}

const GOOD_CONFIG: &str = "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n";

#[test]
fn a_library_that_cannot_be_read_once_is_read_again_a_second_later_and_the_start_goes_on() {
    let dir = TestDir::new("session-making-reread");
    let project = project(dir.path());
    let config = project.join(".ctxloom/config.yaml");
    put(&config, "agents: [unfinished");
    let mended = config.clone();
    let clock = stepping(move |_| put(&mended, GOOD_CONFIG));
    let admission = making(dir.path())
        .with_clock(clock.clone())
        .admit(&wanted(&project, "scribe"))
        .expect("the second try reads it");
    assert_eq!(admission.model, "haiku");
    assert_eq!(
        *clock.slept.lock().unwrap(),
        [std::time::Duration::from_secs(1)]
    );
}

#[test]
fn a_library_that_cannot_be_read_four_times_in_all_refuses_the_start_and_says_why() {
    let dir = TestDir::new("session-making-reread-four");
    let project = project(dir.path());
    put(&project.join(".ctxloom/config.yaml"), "agents: [unfinished");
    let clock = stepping(|_| {});
    let refused = making(dir.path())
        .with_clock(clock.clone())
        .admit(&wanted(&project, "scribe"))
        .expect_err("four tries are made, then it is refused");
    let Refused::Role { detail, .. } = refused else {
        panic!("a refused role: {refused:?}");
    };
    assert!(detail.starts_with("role-invalid"), "{detail}");
    assert_eq!(
        *clock.slept.lock().unwrap(),
        [std::time::Duration::from_secs(1); 3],
        "four tries, a second apart"
    );
}

#[test]
fn a_role_the_library_refuses_for_what_it_says_is_refused_at_once_and_not_read_again() {
    let dir = TestDir::new("session-making-refused-not-reread");
    let project = project(dir.path());
    let config = project.join(".ctxloom/config.yaml");
    let text = std::fs::read_to_string(&config).unwrap();
    // A name of ctxloom's own in the role's `env` is refused by the library's schema: no later read mends that.
    put(
        &config,
        &text.replace(
            "    runtime: host\n",
            "    runtime: host\n    env:\n      CTXLOOM_ELSE: \"${env:OUTSIDE}\"\n",
        ),
    );
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    trust(dir.path(), &project);
    let clock = stepping(|_| {});
    let refused = making(dir.path())
        .with_clock(clock.clone())
        .admit(&wanted(&project, "scribe"))
        .expect_err("refused");
    let Refused::Role { detail, .. } = refused else {
        panic!("a refused role: {refused:?}");
    };
    assert!(detail.starts_with("role-invalid"), "{detail}");
    assert!(detail.contains("CTXLOOM_ELSE"), "{detail}");
    assert!(
        clock.slept.lock().unwrap().is_empty(),
        "a refusal of what the file says is read once: {:?}",
        clock.slept.lock().unwrap()
    );
}

#[test]
fn the_library_and_the_trust_are_read_where_the_person_is_and_not_in_the_directory_the_agent_works_in(
) {
    let dir = TestDir::new("session-making-apart");
    let project = project(dir.path());
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    trust(dir.path(), &project);
    // The worktree of a start in a container: it holds no library at all, and is not trusted.
    let tree = dir.path().join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    let mut apart = wanted(&project, "scribe");
    apart.opening.directory = tree.display().to_string();
    let admission = making(dir.path()).admit(&apart).expect("admitted");
    assert!(admission.trusted, "the trust is the project's");
    assert!(admission.guidance[0].text.contains("TONE-TEXT"));
}

fn project_on_the_host(root: &Path) -> std::path::PathBuf {
    project(root)
}

/// A project whose role `scribe` runs in a container.
fn project_in_a_container(root: &Path) -> std::path::PathBuf {
    let made = project(root);
    let file = made.join(".ctxloom/config.yaml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("runtime: host", "runtime:\n      use: container-rootless"),
    )
    .unwrap();
    made
}

struct Image(Result<Place, String>);

impl Placing for Image {
    fn container(&self, program: &str) -> Result<Place, String> {
        assert_eq!(program, "claude-code");
        self.0.clone()
    }
}

#[test]
fn a_role_in_a_container_is_started_with_its_place_in_the_start_and_the_host_with_none() {
    let dir = TestDir::new("session-making-place");
    let boxed = project_in_a_container(dir.path());
    let place = Place {
        image: "sha256:abc".into(),
        login: "plan-token".into(),
        ..Place::default()
    };
    let admission = making(dir.path())
        .placing(Arc::new(Image(Ok(place.clone()))))
        .admit(&wanted(&boxed, "scribe"))
        .expect("admitted");
    assert_eq!(admission.place, place);
    let launch = session_app::making::compose(&wanted(&boxed, "scribe"), admission);
    assert_eq!(launch.place, place);
    // The same role on the host has no place.
    let on_the_host = project_on_the_host(dir.path());
    let admission = making(dir.path())
        .admit(&wanted(&on_the_host, "scribe"))
        .expect("admitted");
    assert_eq!(admission.place, Place::default());
}

#[test]
fn a_role_in_a_container_whose_image_is_missing_is_refused_saying_what_is_missing() {
    let dir = TestDir::new("session-making-place-missing");
    let project = project_in_a_container(dir.path());
    let refused = making(dir.path())
        .placing(Arc::new(Image(Err("no image of claude-code".into()))))
        .admit(&wanted(&project, "scribe"))
        .expect_err("refused");
    let Refused::Other { detail } = refused else {
        panic!("{refused:?}")
    };
    assert!(detail.starts_with("container-not-ready"), "{detail}");
    assert!(detail.contains("no image of claude-code"), "{detail}");
}

#[test]
fn a_role_in_a_container_where_none_is_available_is_refused_as_before() {
    let dir = TestDir::new("session-making-place-none");
    let project = project_in_a_container(dir.path());
    let refused = making(dir.path())
        .admit(&wanted(&project, "scribe"))
        .expect_err("refused");
    let Refused::Role { detail, .. } = refused else {
        panic!("{refused:?}")
    };
    assert!(detail.starts_with("no-container"), "{detail}");
}

#[test]
fn a_role_in_a_container_is_refused_for_a_worker_of_ones_own_and_for_a_child_before_anything_is_opened(
) {
    let dir = TestDir::new("session-making-place-kinds");
    let boxed = project_in_a_container(dir.path());
    for kind in [OpeningKind::Own, OpeningKind::Child] {
        let mut asked = wanted(&boxed, "scribe");
        asked.opening.kind = kind;
        let making = making(dir.path()).placing(Arc::new(Image(Ok(Place::default()))));
        for refused in [making.admit(&asked), making.judge(&asked)] {
            let Err(Refused::Role { detail, .. }) = refused else {
                panic!("{kind:?} was not refused");
            };
            assert!(detail.starts_with("no-container"), "{detail}");
        }
    }
}
