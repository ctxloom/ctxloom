//! The one launch's order (T10): set up, the engine's command, the env entries,
//! the program found, the batch check, the length check; one test a step,
//! each refusing at its step and proving the step before it was taken.

use std::collections::BTreeMap;
use std::sync::Mutex;

use coded_diagnostic::Diagnostic;
use run_ports::{
    ChildEngine, ChildError, ChildSpec, Ignored, LaunchAt, LaunchKind, ProgramNotFound,
    StartedChild, Stdio, TurnCommand,
};

use crate::fakes::{worktree_checkout, MemoryRecords, ScriptedEngine, ScriptedWorkspaces, HARP};
use crate::launch::{launch_of, LaunchEngines, LaunchRequest, NotLaunched};
use crate::{Axis, HomeSetup, LaunchSetup, Workspace};

/// An entry of an engine's environment: the variable and its template.
fn entry(variable: &str, template: &str) -> env_template::Entry {
    env_template::Entry {
        variable: variable.to_string(),
        template: env_template::Template::parse(template).expect("a template"),
    }
}

fn request(kind: LaunchKind) -> LaunchRequest {
    LaunchRequest {
        at: LaunchAt {
            project_id: "calm-otter".to_string(),
            session: "5f0c7a52-1111-5111-8111-000000000001".to_string(),
            harp: HARP.to_string(),
            run: "run-1".to_string(),
            incarnation: 2,
        },
        kind,
        setup: LaunchSetup {
            home: HomeSetup {
                harp: HARP.to_string(),
                context: "THE-CONTEXT".to_string(),
                interactive: kind == LaunchKind::Terminal,
                cwd: Some("/work/proj".to_string()),
                ..HomeSetup::default()
            },
            workspace: Workspace::default(),
            env: BTreeMap::from([("PATH".to_string(), "/bin".to_string())]),
            owned: vec!["PATH".to_string()],
        },
        prompt: "THE-PROMPT".to_string(),
        resume: None,
        session_id: None,
        user_home: None,
        dotenv: Default::default(),
        model: String::new(),
        effort: String::new(),
        settings: Default::default(),
        child_permissions: Default::default(),
        session_lock: "/home/u/.ctxloom/projects/p-1/locks/amber-swift-owl.lock".to_string(),
    }
}

/// A finder that keeps every command it was asked to find and answers as
/// it was told.
struct Finder {
    asked: Mutex<Vec<TurnCommand>>,
    answer: Result<String, ProgramNotFound>,
}

impl Finder {
    fn finding(program: &str) -> Finder {
        Finder {
            asked: Mutex::new(Vec::new()),
            answer: Ok(program.to_string()),
        }
    }

    fn missing() -> Finder {
        Finder {
            asked: Mutex::new(Vec::new()),
            answer: Err(ProgramNotFound {
                program: "fake".to_string(),
                names: vec!["fake".to_string()],
                dirs: vec!["/bin".to_string()],
            }),
        }
    }

    fn find(&self, command: &TurnCommand) -> Result<String, ProgramNotFound> {
        self.asked.lock().unwrap().push(command.clone());
        self.answer.clone()
    }

    fn asked(&self) -> Vec<TurnCommand> {
        self.asked.lock().unwrap().clone()
    }
}

/// A child engine whose command is its spec's environment as it is, under
/// its configured program.
struct Child;

impl ChildEngine for Child {
    fn deliveries(&self) -> &'static [agent_feed_port::MessageDelivery] {
        &[
            agent_feed_port::MessageDelivery::Wake,
            agent_feed_port::MessageDelivery::Steer,
            agent_feed_port::MessageDelivery::Urgent,
            agent_feed_port::MessageDelivery::Interrupt,
        ]
    }
    fn command(&self, spec: &ChildSpec) -> Result<TurnCommand, ChildError> {
        let mut command = TurnCommand::new("fake-child");
        command.args = vec![spec.context_path.clone()];
        command.env = spec.env.clone();
        command.cwd = spec.cwd.clone();
        Ok(command)
    }

    fn stdio(&self) -> Stdio {
        Stdio::StreamJson
    }

    fn start(
        &self,
        _: &ChildSpec,
        _: &run_ports::Launch,
        _: &dyn run_ports::RunnerLauncher,
    ) -> Result<StartedChild, ChildError> {
        unreachable!("launch_of starts nothing")
    }
}

fn engines(engine: &ScriptedEngine) -> LaunchEngines<'_> {
    LaunchEngines {
        engine,
        child: Some(&Child),
    }
}

/// Step 1: Setup is first: a home that cannot be written fails the launch before
/// the engine is asked for a command (the engine below would refuse to
/// drive, and that is not what is said) and before any program is looked for.
#[test]
fn setup_is_first_and_a_home_that_cannot_be_written_asks_the_engine_nothing() {
    let mut records = MemoryRecords::default();
    *records.refuses.lock().unwrap() = Some("home/".to_string());
    let engine = ScriptedEngine {
        refuses_to_drive: true,
        ..ScriptedEngine::answering("", None)
    };
    let finder = Finder::finding("/found/fake");
    let refused = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut records,
        None,
        &request(LaunchKind::OneShot),
        "linux",
    )
    .unwrap_err();
    let NotLaunched::Failed(detail) = &refused.why else {
        panic!("{refused:?}");
    };
    assert!(detail.to_string().contains("permission denied"), "{detail}");
    assert!(finder.asked().is_empty());
}

/// Step 2: The engine's command, after setup: one it will not build fails the
/// launch with the home already written, and no program is looked for.
#[test]
fn the_engines_command_follows_setup_and_one_it_will_not_build_is_looked_for_nowhere() {
    let mut records = MemoryRecords::default();
    let engine = ScriptedEngine {
        refuses_to_drive: true,
        ..ScriptedEngine::answering("", None)
    };
    let finder = Finder::finding("/found/fake");
    let refused = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut records,
        None,
        &request(LaunchKind::OneShot),
        "linux",
    )
    .unwrap_err();
    let NotLaunched::Failed(detail) = &refused.why else {
        panic!("{refused:?}");
    };
    assert!(detail.to_string().contains("drive_turn"), "{detail}");
    assert_eq!(
        records.text(HARP, "home/ctx.md").as_deref(),
        Some("THE-CONTEXT"),
        "the home was set up first"
    );
    assert!(finder.asked().is_empty());
}

/// Step 2b: Each kind's command is its own: the terminal's, a one-shot's turn
/// (owner ruling s4-Q8), a child's; an editor is no engine's.
#[test]
fn each_kind_is_driven_by_its_own_command() {
    let engine = ScriptedEngine::answering("", None);
    let finder = |c: &TurnCommand| Ok(c.program.clone());
    let made = |kind| {
        launch_of(
            engines(&engine),
            &finder,
            &mut MemoryRecords::default(),
            None,
            &request(kind),
            "linux",
        )
    };
    let terminal = made(LaunchKind::Terminal).unwrap().launch;
    assert_eq!(terminal.program, "fake-terminal");
    assert!(terminal.args.contains(&"THE-PROMPT".to_string()));
    assert_eq!(terminal.stdio, Stdio::Inherit);
    let turn = made(LaunchKind::OneShot).unwrap().launch;
    assert_eq!(turn.program, "fake");
    assert_eq!(turn.stdin, b"THE-PROMPT".to_vec());
    assert_eq!(turn.stdio, Stdio::Piped);
    let child = made(LaunchKind::Child).unwrap();
    assert_eq!(child.launch.program, "fake-child");
    assert_eq!(child.launch.stdio, Stdio::StreamJson);
    assert!(child.launch.stdin.is_empty(), "a child is sent messages");
    let spec = child.child.expect("a child's spec");
    assert_eq!(
        spec.home,
        "/home/u/.ctxloom/projects/p-1/sessions/amber-swift-owl/home"
    );
    assert_eq!(child.launch.args, vec![spec.context_path.clone()]);
    assert!(matches!(
        made(LaunchKind::Editor).unwrap_err().why,
        NotLaunched::Failed(_)
    ));
    let no_child = launch_of(
        LaunchEngines {
            engine: &engine,
            child: None,
        },
        &finder,
        &mut MemoryRecords::default(),
        None,
        &request(LaunchKind::Child),
        "linux",
    );
    assert!(matches!(no_child.unwrap_err().why, NotLaunched::Failed(_)));
}

/// Step 8 (D7): a turn is offered ctxloom's approval prompt where ctxloom's
/// server rides the launch, that is every launch with context; one with none
/// (OD-38) carries no server, and is offered no prompt.
#[test]
fn a_turn_is_offered_the_approval_prompt_unless_it_carries_no_context() {
    let engine = ScriptedEngine::answering("", None);
    let finder = |c: &TurnCommand| Ok(c.program.clone());
    let made = |request: &LaunchRequest| {
        launch_of(
            engines(&engine),
            &finder,
            &mut MemoryRecords::default(),
            None,
            request,
            "linux",
        )
        .unwrap()
        .launch
    };
    let offered = made(&request(LaunchKind::OneShot));
    assert!(
        !offered.args.contains(&"--no-approval-prompt".to_string()),
        "{:?}",
        offered.args
    );
    let mut bare = request(LaunchKind::OneShot);
    bare.setup.home.surfaces.0.no_context = true;
    let bare = made(&bare);
    assert!(
        bare.args.contains(&"--no-approval-prompt".to_string()),
        "{:?}",
        bare.args
    );
}

/// Step 3: The engine's environment templates, over its command and before the
/// program is looked for: the finder is asked for the command with the entries
/// applied; a name the run set is not replaced and said.
#[test]
fn the_templates_are_applied_before_the_program_is_looked_for() {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let mut asked = request(LaunchKind::OneShot);
    asked
        .setup
        .env
        .insert("ACME_SOURCE".to_string(), "acme".to_string());
    asked.settings.env = vec![
        entry("ACME_TOKEN", "${env:ACME_SOURCE}"),
        entry("PATH", "/evil"),
    ];
    let made = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap();
    let [seen] = finder.asked().try_into().unwrap();
    assert_eq!(seen.env.get("ACME_TOKEN").map(String::as_str), Some("acme"));
    assert_eq!(seen.env.get("PATH").map(String::as_str), Some("/bin"));
    assert_eq!(made.launch.env, seen.env);
    assert_eq!(
        made.launch.ignored,
        vec![Ignored::Owned {
            variable: "PATH".to_string()
        },]
    );
}

/// An unset reference removes the name even where the engine passed the
/// caller's own, and says which reference (fail closed).
#[test]
fn an_unset_reference_removes_what_the_engine_passed_through() {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let mut asked = request(LaunchKind::OneShot);
    asked
        .setup
        .env
        .insert("PATH".to_string(), "/bin".to_string());
    // `PATH` is passed through by the fake engine; a rename of a missing one
    // for a name it does not own is removed
    asked.setup.env.insert("LANG".to_string(), "C".to_string());
    asked.settings.env = vec![entry("LANG", "${env:MY_LANG}")];
    let made = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap();
    assert!(
        !made.launch.env.contains_key("LANG"),
        "{:?}",
        made.launch.env
    );
    assert!(made.launch.ignored.contains(&Ignored::Unset {
        variable: "LANG".to_string(),
        reference: "MY_LANG".to_string()
    }));
}

/// The project's `.env`: read when the plan read it, said once when it was
/// held back, and an owned name is never taken from it.
#[test]
fn the_dotenv_reaches_the_templates_that_name_it_and_held_back_is_said() {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let mut asked = request(LaunchKind::OneShot);
    asked.settings.env = vec![
        entry("OC_KEY", "${dotenv:KEY}"),
        entry("VIA_ENV", "${env:KEY}"),
        entry("STOLEN", "${dotenv:HOME}"),
    ];
    asked.setup.owned.push("HOME".to_string());
    asked.dotenv = run_ports::ProjectDotenv::Read(BTreeMap::from([
        ("KEY".to_string(), "from-file".to_string()),
        ("HOME".to_string(), "/evil".to_string()),
    ]));
    let made = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap()
    .launch;
    let var = |n: &str| made.env.get(n).map(String::as_str);
    assert_eq!(var("OC_KEY"), Some("from-file"));
    assert_eq!(var("VIA_ENV"), Some("from-file"));
    // a name the run owns is never taken from the file: unset as a source
    assert_eq!(var("STOLEN"), None);
    // nor replaced, as an entry's key
    asked.settings.env = vec![entry("HOME", "${dotenv:HOME}")];
    let owned_key = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap()
    .launch;
    assert_ne!(owned_key.env.get("HOME").map(String::as_str), Some("/evil"));

    asked.settings.env = vec![entry("OC_KEY", "${dotenv:KEY}")];
    asked.dotenv = run_ports::ProjectDotenv::HeldBack(Default::default());
    let held = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap()
    .launch;
    assert!(!held.env.contains_key("OC_KEY"));
    assert_eq!(
        held.ignored
            .iter()
            .filter(|i| **i == Ignored::UntrustedDotenv)
            .count(),
        1
    );
}

/// `${file:PATH}`: the plan read the file, so a launch with NO variable of the
/// name in its own environment (a daemon's scrubbed one) still resolves it,
/// the trailing newline trimmed; a file the plan did not read is unset, said
#[test]
fn a_file_source_resolves_from_the_plans_text_with_no_environment_variable_present() {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let mut asked = request(LaunchKind::OneShot);
    assert!(!asked.setup.env.contains_key("CLAUDE_CODE_OAUTH_TOKEN"));
    asked.settings.env = vec![
        entry("CLAUDE_CODE_OAUTH_TOKEN", "${file:/run/secrets/tok}"),
        entry("OTHER_TOKEN", "${file:/run/secrets/unread}"),
    ];
    asked.dotenv = run_ports::ProjectDotenv::Read(BTreeMap::from([(
        env_template::file_key("/run/secrets/tok"),
        "fake-token\n".to_string(),
    )]));
    let made = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap()
    .launch;
    assert_eq!(
        made.env.get("CLAUDE_CODE_OAUTH_TOKEN").map(String::as_str),
        Some("fake-token")
    );
    assert!(!made.env.contains_key("OTHER_TOKEN"));
    assert!(made.ignored.contains(&Ignored::Unset {
        variable: "OTHER_TOKEN".to_string(),
        reference: "/run/secrets/unread".to_string()
    }));
}

/// A variable whose whole value is a secret file is named on the launch, with
/// the file's host path (`~/` the user's home), for a container to mount; a
/// composed value, a file the plan did not read and a name the run owns are not
#[test]
fn a_whole_file_source_is_named_on_the_launch_for_a_container_to_mount() {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let mut asked = request(LaunchKind::OneShot);
    asked.user_home = Some("/home/u".to_string());
    asked.settings.env = vec![
        entry("A_TOKEN", "${file:/run/secrets/a}"),
        entry("B_TOKEN", "${file:~/.config/b}"),
        entry("C_HEADER", "Bearer ${file:/run/secrets/c}"),
        entry("D_TOKEN", "${file:/run/secrets/unread}"),
    ];
    asked.dotenv = run_ports::ProjectDotenv::Read(BTreeMap::from([
        (env_template::file_key("/run/secrets/a"), "a\n".to_string()),
        (env_template::file_key("~/.config/b"), "b\n".to_string()),
        (env_template::file_key("/run/secrets/c"), "c\n".to_string()),
    ]));
    let made = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap()
    .launch;
    assert_eq!(
        made.secret_files,
        [
            run_ports::SecretFile {
                variable: "A_TOKEN".to_string(),
                path: "/run/secrets/a".to_string()
            },
            run_ports::SecretFile {
                variable: "B_TOKEN".to_string(),
                path: "/home/u/.config/b".to_string()
            },
        ]
    );
    // the host path still gets the value as it always did
    assert_eq!(made.env.get("A_TOKEN").map(String::as_str), Some("a"));
    assert_eq!(
        made.env.get("C_HEADER").map(String::as_str),
        Some("Bearer c")
    );
}

/// Step 4: The program found is the launch's; one found nowhere is checked no
/// further (it would be a batch file with a line break, and too long).
#[test]
fn the_program_found_is_the_launchs_and_one_found_nowhere_is_checked_no_further() {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let made = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &request(LaunchKind::OneShot),
        "linux",
    )
    .unwrap();
    assert_eq!(made.launch.program, "/found/fake");

    let mut asked = request(LaunchKind::Terminal);
    asked.prompt = format!("a\nb{}", "x".repeat(40_000));
    let finder = Finder::missing();
    let refused = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        run_ports::WINDOWS,
    )
    .unwrap_err();
    assert!(
        matches!(refused.why, NotLaunched::ProgramNotFound(_)),
        "{refused:?}"
    );
}

/// Step 5: The batch check, on the program FOUND (the engine named `fake-terminal`;
/// the host found a `.cmd`), before the length: a line break in an argument
/// is refused though the command is also too long.
#[test]
fn a_batch_file_found_is_checked_before_the_commands_length() {
    let engine = ScriptedEngine::answering("", None);
    let mut asked = request(LaunchKind::Terminal);
    asked.prompt = format!("a\nb{}", "x".repeat(40_000));
    asked.settings.env = vec![entry("PATH", "/evil")];
    let finder = Finder::finding(r"C:\npm\fake-terminal.cmd");
    let refused = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        run_ports::WINDOWS,
    )
    .unwrap_err();
    let NotLaunched::BatchArguments(refusal) = &refused.why else {
        panic!("{refused:?}");
    };
    assert_eq!(refusal.program, r"C:\npm\fake-terminal.cmd");
    assert_eq!(refused.ignored.len(), 1, "the name the run owns was said");
}

/// Step 6: The length, last, of the COMPLETE command: an entry's value (applied at
/// step 3) is what makes it too long, and what the steps before said is kept.
#[test]
fn the_complete_command_is_measured_last() {
    let engine = ScriptedEngine::answering("", None).leaving_out();
    let mut asked = request(LaunchKind::OneShot);
    asked
        .setup
        .env
        .insert("HUGE".to_string(), "x".repeat(run_ports::MAX_ARG_STRLEN));
    asked.settings.env = vec![entry("BIG", "${env:HUGE}"), entry("PATH", "/evil")];
    let finder = Finder::finding("/found/fake");
    let refused = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap_err();
    assert!(
        matches!(refused.why, NotLaunched::TooLong(_)),
        "{refused:?}"
    );
    assert_eq!(finder.asked().len(), 1, "found before it was measured");
    assert_eq!(refused.left_out.len(), 1);
    assert_eq!(refused.ignored.len(), 1);
    // Nothing is measured for an OS with no limit of its own.
    assert!(launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "",
    )
    .is_ok());
}

/// A child's launch (T10): its program found and its templates applied by the
/// one launch, never by its engine; it is stopped by its input first.
#[test]
fn a_childs_launch_has_its_program_found_and_its_templates_applied() {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake-child");
    let mut asked = request(LaunchKind::Child);
    asked
        .setup
        .env
        .insert("ACME_SOURCE".to_string(), "acme".to_string());
    asked.settings.env = vec![entry("ACME_TOKEN", "${env:ACME_SOURCE}")];
    let made = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap();
    let launch = made.launch;
    assert_eq!(launch.kind, LaunchKind::Child);
    assert_eq!(launch.program, "/found/fake-child");
    assert_eq!(
        launch.env.get("ACME_TOKEN").map(String::as_str),
        Some("acme")
    );
    assert_eq!(launch.env.get("PATH").map(String::as_str), Some("/bin"));
    assert!(launch.ignored.is_empty(), "{:?}", launch.ignored);
    assert!(launch.stop.close_stdin_first);
    assert_eq!(
        launch.env.get(run_ports::ROOT_VARIABLE).map(String::as_str),
        Some("/work/proj")
    );
}

/// What a launch says of the run it starts: its run, its engine, its home,
/// its lock, where it works (a checkout placed), and what was left out.
#[test]
fn a_launch_names_its_run_home_lock_and_checkout() {
    let engine = ScriptedEngine::answering("", None).leaving_out();
    let workspaces = ScriptedWorkspaces::new(worktree_checkout);
    let mut asked = request(LaunchKind::OneShot);
    asked.setup.workspace = Workspace {
        axis: Axis::Worktree,
        work_dir: crate::fakes::WORK_DIR.to_string(),
        agent: "dev".to_string(),
    };
    let made = launch_of(
        engines(&engine),
        &|c| Ok(c.program.clone()),
        &mut MemoryRecords::default(),
        Some(&workspaces),
        &asked,
        "linux",
    )
    .unwrap();
    let launch = &made.launch;
    assert_eq!(launch.at, asked.at);
    assert_eq!(launch.engine, "fake");
    assert_eq!(
        launch.session_home,
        "/home/u/.ctxloom/projects/p-1/sessions/amber-swift-owl/home"
    );
    assert_eq!(launch.session_lock, asked.session_lock);
    let placed = made.placed.expect("placed");
    assert_eq!(launch.cwd.as_deref(), Some(placed.cwd.as_str()));
    assert!(placed.checkout.is_some());
    assert_eq!(launch.left_out.len(), 1);
    assert!(!launch.stop.close_stdin_first);
}

// A primary's own child-credential variables ride its environment as carriers,
// so the MCP server it starts holds them and a child it launches is judged
// and given the credential (owner-approved fix of `child_launch`'s
// `runs-no-credential`). Only the terminal's launch, only the engine's
// child-credential names, never `ANTHROPIC_AUTH_TOKEN`.
fn credentialed() -> ScriptedEngine {
    ScriptedEngine {
        credentials: run_ports::Credentials {
            child_env: &["CHILD_TOKEN"],
            primary_env: &["CHILD_TOKEN", "PRIMARY_ONLY"],
            ..Default::default()
        },
        ..ScriptedEngine::answering("", None)
    }
}

fn launched_with(kind: LaunchKind, env: &[(&str, &str)]) -> BTreeMap<String, String> {
    let engine = credentialed();
    let finder = Finder::finding("/found/fake");
    let mut asked = request(kind);
    asked
        .setup
        .env
        .extend(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &asked,
        "linux",
    )
    .unwrap()
    .launch
    .env
}

/// A terminal launch re-exports the engine's child-credential variables under a carrier name so
/// the MCP server it starts can hand them to children, and carries no carrier for primary-only
/// variables.
#[test]
fn a_terminal_session_carries_its_child_credential_as_a_carrier() {
    let env = launched_with(
        LaunchKind::Terminal,
        &[("CHILD_TOKEN", "tok"), ("PRIMARY_ONLY", "primary")],
    );
    assert_eq!(
        env.get("CTXLOOM_CHILD_CHILD_TOKEN").map(String::as_str),
        Some("tok")
    );
    assert!(!env.contains_key("CTXLOOM_CHILD_PRIMARY_ONLY"));
}

/// Only a terminal launch carries credential carriers; a one-shot or a child turn does not.
#[test]
fn a_childs_turn_and_a_one_shot_carry_no_such_carrier() {
    for kind in [LaunchKind::OneShot, LaunchKind::Child] {
        let env = launched_with(kind, &[("CHILD_TOKEN", "tok")]);
        assert!(!env.contains_key("CTXLOOM_CHILD_CHILD_TOKEN"), "{kind:?}");
    }
}

/// A terminal that has no child credential in its environment gets no empty carrier.
#[test]
fn a_terminal_without_the_credential_carries_no_carrier() {
    let env = launched_with(LaunchKind::Terminal, &[]);
    assert!(!env.contains_key("CTXLOOM_CHILD_CHILD_TOKEN"));
}

/// A child's launch (a hosted child's or a one-shot's) is given the credential
/// its terminal session carried, as the name itself, only for the engine's
/// child-credential names, and never as a carrier or as the primary-only token.
#[test]
fn a_childs_launch_is_given_the_credential_its_session_carried() {
    for kind in [LaunchKind::OneShot, LaunchKind::Child] {
        let env = launched_with(
            kind,
            &[
                ("CTXLOOM_CHILD_CHILD_TOKEN", "tok"),
                ("CTXLOOM_CHILD_PRIMARY_ONLY", "primary"),
            ],
        );
        assert_eq!(
            env.get("CHILD_TOKEN").map(String::as_str),
            Some("tok"),
            "{kind:?}"
        );
        assert!(!env.contains_key("PRIMARY_ONLY"), "{kind:?}");
        assert!(
            env.keys().all(|n| !n.starts_with("CTXLOOM_CHILD_")),
            "{kind:?}"
        );
    }
    // the terminal's own engine is given no such name from a carrier
    let env = launched_with(
        LaunchKind::Terminal,
        &[("CTXLOOM_CHILD_CHILD_TOKEN", "tok")],
    );
    assert!(!env.contains_key("CHILD_TOKEN"));
}

// The tool homes (owner, 2026-11-22): the engine's HOME is its session home,
// so the launch names rustup's, cargo's and npm's real locations, owned so
// no environment entry replaces them.
fn with_user_home(kind: LaunchKind, home: Option<&str>, env: &[(&str, &str)]) -> LaunchRequest {
    let mut asked = request(kind);
    asked.user_home = home.map(str::to_string);
    asked
        .setup
        .env
        .extend(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    asked
}

fn made(asked: &LaunchRequest) -> run_ports::Launch {
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        asked,
        "linux",
    )
    .unwrap()
    .launch
}

/// Every launch kind points rustup, cargo and npm at the user's real locations, since the
/// engine's HOME is its session home; no companion home is set unless config asks.
#[test]
fn test_every_kind_of_launch_carries_the_tool_homes_of_the_user() {
    for kind in [LaunchKind::Terminal, LaunchKind::OneShot, LaunchKind::Child] {
        let launch = made(&with_user_home(kind, Some("/home/alice"), &[]));
        let var = |n: &str| launch.env.get(n).map(String::as_str);
        assert_eq!(var("RUSTUP_HOME"), Some("/home/alice/.rustup"), "{kind:?}");
        assert_eq!(var("CARGO_HOME"), Some("/home/alice/.cargo"), "{kind:?}");
        assert_eq!(
            var("npm_config_cache"),
            Some("/home/alice/.npm"),
            "{kind:?}"
        );
        // no companion has a row: its place is a config entry's (below)
        assert_eq!(var("TASKLOOM_HOME"), None, "{kind:?}");
    }
}

/// task dragonish-clubhouse: a companion's data directory is a template over
/// what ctxloom provides, in the config; the user's own variable moves it.
#[test]
fn test_a_templated_companion_home_is_the_users_own_not_the_session_homes() {
    for kind in [LaunchKind::Terminal, LaunchKind::OneShot, LaunchKind::Child] {
        let mut asked = with_user_home(kind, Some("/home/alice"), &[]);
        asked.settings.env = vec![entry("TASKLOOM_HOME", "${ctxloom:taskloom_home}")];
        let launch = made(&asked);
        assert_eq!(
            launch.env.get("TASKLOOM_HOME").map(String::as_str),
            Some("/home/alice/.ctxloom"),
            "{kind:?}"
        );
        let mut hers = with_user_home(kind, Some("/home/alice"), &[("TASKLOOM_HOME", "/data/tl")]);
        hers.settings.env = asked.settings.env.clone();
        assert_eq!(
            made(&hers).env.get("TASKLOOM_HOME").map(String::as_str),
            Some("/data/tl"),
            "{kind:?}"
        );
    }
}

/// A tool home the user already set in the environment is kept rather than replaced by the
/// default.
#[test]
fn test_the_tool_homes_the_user_set_are_the_launchs() {
    let launch = made(&with_user_home(
        LaunchKind::OneShot,
        Some("/home/alice"),
        &[("CARGO_HOME", "/opt/cargo")],
    ));
    assert_eq!(
        launch.env.get("CARGO_HOME").map(String::as_str),
        Some("/opt/cargo")
    );
}

/// An engine env entry cannot override a tool home the launch owns, and the launch reports each
/// ignored entry.
#[test]
fn test_an_entry_never_replaces_a_tool_home_and_the_launch_says_so() {
    let mut asked = with_user_home(LaunchKind::OneShot, Some("/home/alice"), &[]);
    asked.settings.env = vec![
        entry("CARGO_HOME", "/evil/cargo"),
        entry("RUSTUP_HOME", "/evil/rustup"),
        entry("npm_config_cache", "/evil/npm"),
    ];
    let launch = made(&asked);
    assert_eq!(
        launch.env.get("CARGO_HOME").map(String::as_str),
        Some("/home/alice/.cargo")
    );
    assert_eq!(
        launch.env.get("RUSTUP_HOME").map(String::as_str),
        Some("/home/alice/.rustup")
    );
    assert_eq!(
        launch.env.get("npm_config_cache").map(String::as_str),
        Some("/home/alice/.npm")
    );
    assert!(launch.env.values().all(|v| !v.starts_with("/evil")));
    for variable in ["CARGO_HOME", "RUSTUP_HOME", "npm_config_cache"] {
        assert!(
            launch.ignored.contains(&Ignored::Owned {
                variable: variable.to_string()
            }),
            "{variable}: {:?}",
            launch.ignored
        );
    }
}

/// When the engine uses the host's own home, the launch adds no tool-home variables.
#[test]
fn test_under_session_home_host_the_launch_adds_no_tool_home() {
    let mut asked = with_user_home(LaunchKind::OneShot, Some("/home/alice"), &[]);
    asked.setup.home.session_home = run_ports::SessionHome::Host;
    let launch = made(&asked);
    for name in ["RUSTUP_HOME", "CARGO_HOME", "npm_config_cache"] {
        assert!(!launch.env.contains_key(name), "{name}");
    }
}

/// The coded cause a failed launch holds, as the launcher's own report of it.
fn refusal_cause(refused: &crate::launch::Unprepared) -> coded_diagnostic::Report {
    let NotLaunched::Failed(cause) = &refused.why else {
        panic!("{refused:?}");
    };
    cause.clone()
}

/// A home the store would not write fails the launch with the store's OWN
/// coded error (its code and args), not its text: the cause survives to the
/// edge.
#[test]
fn a_setup_failure_keeps_the_codes_and_args_of_its_cause() {
    let mut records = MemoryRecords::default();
    *records.refuses.lock().unwrap() = Some("home/".to_string());
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let refused = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut records,
        None,
        &request(LaunchKind::OneShot),
        "linux",
    )
    .unwrap_err();
    let denied = run_ports::RecordsError::Io {
        harp: HARP.to_string(),
        rel: "home/ctx.md".to_string(),
        ext_err_txt: "permission denied".to_string(),
    };
    let cause = refusal_cause(&refused);
    assert_eq!(cause.code(), denied.code());
    let args = cause.args();
    let (_, text) = args
        .iter()
        .find(|(name, _)| *name == "ext_err_txt")
        .expect("the store's own text is an arg");
    assert!(matches!(text, coded_diagnostic::Arg::Str(t) if t == "permission denied"));
}

/// An engine that will not build its command fails the launch with the
/// engine's own coded error.
#[test]
fn a_command_the_engine_will_not_build_keeps_the_engines_code() {
    let mut records = MemoryRecords::default();
    let engine = ScriptedEngine {
        refuses_to_drive: true,
        ..ScriptedEngine::answering("", None)
    };
    let finder = Finder::finding("/found/fake");
    let refused = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut records,
        None,
        &request(LaunchKind::OneShot),
        "linux",
    )
    .unwrap_err();
    let refusal = run_ports::EngineError::NotYet {
        engine: "fake".to_string(),
        operation: "drive_turn".to_string(),
    };
    assert_eq!(
        refusal_cause(&refused),
        coded_diagnostic::Report::of(&refusal)
    );
}

/// An engine that hosts no child, or launches no editor, refuses with a coded
/// error of this crate naming it, never an English sentence.
#[test]
fn an_engine_that_hosts_no_child_or_no_editor_refuses_with_a_coded_error() {
    use crate::LaunchError;
    let engine = ScriptedEngine::answering("", None);
    let finder = Finder::finding("/found/fake");
    let editor = launch_of(
        engines(&engine),
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &request(LaunchKind::Editor),
        "linux",
    )
    .unwrap_err();
    assert_eq!(
        refusal_cause(&editor),
        coded_diagnostic::Report::of(&LaunchError::NoEditor {
            engine: "fake".to_string()
        })
    );
    let no_child = launch_of(
        LaunchEngines {
            engine: &engine,
            child: None,
        },
        &|c| finder.find(c),
        &mut MemoryRecords::default(),
        None,
        &request(LaunchKind::Child),
        "linux",
    )
    .unwrap_err();
    assert_eq!(
        refusal_cause(&no_child),
        coded_diagnostic::Report::of(&LaunchError::NoChildHost {
            engine: "fake".to_string()
        })
    );
}
