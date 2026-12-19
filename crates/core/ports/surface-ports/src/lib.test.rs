use super::*;

/// Every surface kind is found again by the name it reports; an unknown name
/// finds none.
#[test]
fn test_a_kind_is_found_by_the_name_it_reports() {
    for kind in Kind::ALL {
        assert_eq!(Kind::parse(kind.name()), Some(kind));
    }
    assert_eq!(Kind::parse("nothing"), None);
}

/// The kinds are listed in the order they are delivered, which is their sort
/// order.
#[test]
fn test_the_kinds_are_listed_in_delivery_order() {
    let mut sorted = Kind::ALL;
    sorted.sort();
    assert_eq!(sorted, Kind::ALL);
}

/// A hook is a ctxloom callback only when it runs the bare ctxloom executable
/// with the hook verb; other ctxloom verbs and shell lines are foreign.
#[test]
fn test_a_ctxloom_callback_is_the_bare_executable_running_hook() {
    let callback = Hook {
        command: "ctxloom".into(),
        args: vec!["hook".into(), "skill-mates".into()],
        ..Hook::default()
    };
    assert!(callback.is_callback());
    let other = Hook {
        command: "ctxloom".into(),
        args: vec!["profile".into(), "list".into()],
        ..Hook::default()
    };
    assert!(!other.is_callback());
    let shell = Hook {
        command: "echo hook".into(),
        ..Hook::default()
    };
    assert!(!shell.is_callback());
}

/// Each kind of claim (section, JSON ops, whole file) reports the path of the
/// file it is on.
#[test]
fn test_a_claim_names_the_file_it_is_on() {
    let section = Claim::Section {
        path: "CLAUDE.md".into(),
        text: String::new(),
    };
    let json = Claim::Json {
        path: ".mcp.json".into(),
        ops: Vec::new(),
    };
    let whole = Claim::Whole {
        path: "a/b.md".into(),
        bytes: Vec::new(),
        executable: false,
    };
    assert_eq!(section.path(), "CLAUDE.md");
    assert_eq!(json.path(), ".mcp.json");
    assert_eq!(whole.path(), "a/b.md");
}

struct Named(&'static str, bool);

impl EngineSurfaces for Named {
    fn name(&self) -> &str {
        self.0
    }
    fn carries(&self, _: Kind) -> bool {
        false
    }
    fn context_rides_launch(&self) -> bool {
        self.1
    }
    fn plan(&self, _: Kind, _: &Inputs) -> Result<Planned, SurfaceError> {
        unreachable!()
    }
    fn wiring(&self, _: &dyn SurfaceStore, _: &str) -> Result<Wiring, SurfaceError> {
        unreachable!()
    }
    fn codec(&self) -> &dyn HookCodec {
        unreachable!()
    }
}

struct Plain;

impl EngineSurfaces for Plain {
    fn name(&self) -> &str {
        "plain"
    }
    fn carries(&self, _: Kind) -> bool {
        false
    }
    fn plan(&self, _: Kind, _: &Inputs) -> Result<Planned, SurfaceError> {
        unreachable!()
    }
    fn wiring(&self, _: &dyn SurfaceStore, _: &str) -> Result<Wiring, SurfaceError> {
        unreachable!()
    }
    fn codec(&self) -> &dyn HookCodec {
        unreachable!()
    }
}

/// The registry finds an engine by name, lists names in registration order, and
/// an empty registry lists none.
#[test]
fn test_the_registry_finds_an_engine_by_name_and_lists_them_in_order() {
    let registry = Registry::new(vec![
        Box::new(Named("b", false)),
        Box::new(Named("a", true)),
    ]);
    assert_eq!(registry.names(), vec!["b".to_string(), "a".to_string()]);
    assert_eq!(
        registry.get("a").map(|e| e.name().to_string()),
        Some("a".into())
    );
    assert_eq!(
        registry.get("b").map(|e| e.name().to_string()),
        Some("b".into())
    );
    assert!(registry.get("c").is_none());
    assert!(Registry::default().names().is_empty());
}

/// Context rides a launch only when the engine says so; the default is that it
/// does not.
#[test]
fn test_context_rides_a_launch_only_when_the_engine_says_so() {
    assert!(!Plain.context_rides_launch());
    assert!(Named("x", true).context_rides_launch());
}

/// A hook writes its members shared by every engine (type, command, args,
/// prompt, timeout) in that order and omits the unset ones.
#[test]
fn test_a_hook_spells_its_shared_members_in_order() {
    let hook = Hook {
        command: "ctxloom".into(),
        args: vec!["hook".into(), "stop".into()],
        prompt: "p".into(),
        timeout: 5,
        is_async: true,
        tool: "shell".into(),
        matcher: "m".into(),
        ..Hook::default()
    };
    let members = hook.json_members();
    let keys: Vec<_> = members.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["type", "command", "args", "prompt", "timeout"]);
    assert_eq!(members[0].1, Json::text("command"));
    assert_eq!(members[2].1, Json::strings(["hook", "stop"]));
    assert_eq!(members[4].1, Json::Number("5".into()));
    let bare = Hook::default().json_members();
    assert_eq!(bare, vec![("type", Json::text("command"))]);
}

/// A callback is installed as `hook <engine> execute <native event>`; the
/// authored verb and the `--engine` suffix are gone.
#[test]
fn test_a_callback_executes_the_engines_native_hook() {
    assert_eq!(
        Hook::callback_args("claude-code", "Stop"),
        ["hook", "claude-code", "execute", "Stop"]
    );
    assert_eq!(
        Hook::callback_args("claude-code", "statusline"),
        ["hook", "claude-code", "execute", "statusline"]
    );
}

/// Installing rewrites only a ctxloom callback into the execute form, keeping
/// its other fields; a foreign hook is left as it was.
#[test]
fn test_only_a_callback_is_rewritten_to_the_execute_form_when_installed() {
    let callback = Hook {
        command: "ctxloom".into(),
        args: vec![
            "hook".into(),
            "any-verb".into(),
            "--engine".into(),
            "x".into(),
        ],
        timeout: 15,
        ..Hook::default()
    };
    let installed = callback.installed_as("eng", "Stop", "ctxloom");
    assert_eq!(installed.args, ["hook", "eng", "execute", "Stop"]);
    assert_eq!(installed.timeout, 15);
    let foreign = Hook {
        command: "mine".into(),
        args: vec!["hook".into(), "x".into()],
        ..Hook::default()
    };
    assert_eq!(
        foreign.installed_as("eng", "Stop", "ctxloom-other"),
        foreign
    );
}

/// A callback runs the binary that installed it, by its file name, whatever its
/// author called it (owner ruling 163).
#[test]
fn test_a_callback_is_installed_to_run_the_program_it_is_given() {
    let callback = Hook {
        command: CALLBACK_PROGRAM.into(),
        args: vec!["hook".into(), "session-start".into()],
        ..Hook::default()
    };
    let installed = callback.installed_as("eng", "SessionStart", "ctxloom-other");
    assert_eq!(installed.command, "ctxloom-other");
    assert_eq!(installed.args, ["hook", "eng", "execute", "SessionStart"]);
}

/// An engine loses no unified hook event unless it says so.
#[test]
fn test_an_engine_declares_no_hook_losses_unless_it_says_so() {
    assert!(Plain.hook_losses().is_empty());
}

/// By default only the context rides a launch, and only when the engine says
/// its context does.
#[test]
fn only_the_context_rides_a_launch_by_default() {
    assert!(!Plain.rides_launch(Kind::Context));
    assert!(Named("x", true).rides_launch(Kind::Context));
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Context) {
        assert!(!Named("x", true).rides_launch(kind), "{kind:?}");
    }
}

/// A hosted child's ctxloom MCP server is started with `--no-message-notes`, because the
/// daemon owns delivery to a session it hosts; otherwise it starts the same way
/// as any other.
#[test]
fn test_a_hosted_childs_ctxloom_server_is_started_without_message_notes() {
    assert_eq!(
        hosted_server_args(),
        ["mcp", "serve", "--no-message-notes"],
        "the daemon owns delivery to a session it hosts"
    );
    assert_eq!(hosted_server_args()[..2], ctxloom_server_args()[..]);
}
