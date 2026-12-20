//! The tools as an engine lists them, and their arguments as read.

use coded_diagnostic::Arg;
use serde_json::json;

use super::{json_text, text, texts, tools, ToolArgs, TOOL_NAMES};

fn args(value: serde_json::Value) -> rmcp::model::JsonObject {
    match value {
        serde_json::Value::Object(map) => map,
        _ => panic!("an object"),
    }
}

/// The offered tools are exactly the built ones, each with a described object schema whose required arguments are declared properties, and key tools (launch, send, assemble, repurpose, approval prompt) require the right arguments.
#[test]
fn the_tools_offered_are_the_built_ones_each_with_an_object_schema() {
    let offered = tools();
    let names: Vec<&str> = offered.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(names, TOOL_NAMES);
    assert_eq!(names.last(), Some(&"approval_prompt"));
    for tool in &offered {
        let schema = tool.input_schema.as_ref();
        assert_eq!(schema["type"], "object", "{}", tool.name);
        assert!(tool.description.is_some(), "{}", tool.name);
        for required in schema["required"].as_array().unwrap() {
            let name = required.as_str().unwrap();
            assert!(
                schema["properties"].get(name).is_some(),
                "{}: {name}",
                tool.name
            );
        }
    }
    let launch = offered.iter().find(|t| t.name == "child_launch").unwrap();
    assert_eq!(
        launch.input_schema["required"],
        json!(["agent", "runtime", "workspace"])
    );
    // One messaging system: the delivery defaults to wake, so only the
    // addressee and the text are required; a reply names the message it
    // answers.
    let send = offered.iter().find(|t| t.name == "message_send").unwrap();
    assert_eq!(send.input_schema["required"], json!(["to", "text"]));
    assert_eq!(
        send.input_schema["properties"]["delivery"]["enum"],
        json!(["wake", "steer", "urgent", "interrupt"])
    );
    assert!(send.input_schema["properties"].get("in_reply_to").is_some());
    assert!(!names.contains(&"child_send") && !names.contains(&"session_send"));
    let assemble = offered
        .iter()
        .find(|t| t.name == "context_assemble")
        .unwrap();
    assert_eq!(assemble.input_schema["required"], json!(["bundles"]));
    let repurpose = offered
        .iter()
        .find(|t| t.name == "child_repurpose")
        .unwrap();
    assert_eq!(
        repurpose.input_schema["required"],
        json!(["child", "title", "task"])
    );
    // P0 Q2: claude calls it with exactly these three.
    let prompt = offered
        .iter()
        .find(|t| t.name == "approval_prompt")
        .unwrap();
    assert_eq!(
        prompt.input_schema["required"],
        json!(["tool_name", "input", "tool_use_id"])
    );
    assert_eq!(prompt.input_schema["properties"]["input"]["type"], "object");
}

/// Only `message_send` is marked always-loaded, so a child that never searched for tools still reaches its owner while the other tools stay deferred.
#[test]
fn message_send_alone_is_always_loaded_not_deferred() {
    let loaded: Vec<String> = tools()
        .into_iter()
        .filter(|tool| {
            tool.meta
                .as_ref()
                .and_then(|meta| meta.get("anthropic/alwaysLoad"))
                == Some(&json!(true))
        })
        .map(|tool| tool.name.to_string())
        .collect();
    assert_eq!(loaded, ["message_send"]);
    let listed =
        serde_json::to_value(tools().into_iter().find(|t| t.name == "message_send")).unwrap();
    assert_eq!(listed["_meta"]["anthropic/alwaysLoad"], json!(true));
}

/// A text argument is read when it is a string and reported missing when absent or not a string.
#[test]
fn a_text_argument_is_read_or_said_missing() {
    let given = args(json!({"child": "brisk-copper-moth", "n": 3}));
    assert_eq!(
        text("child_close", &given, "child"),
        Ok("brisk-copper-moth")
    );
    assert_eq!(
        text("child_close", &given, "n"),
        Err(ToolArgs::Missing {
            tool: "child_close".to_string(),
            argument: "n".to_string()
        })
    );
    assert!(text("child_close", &given, "absent").is_err());
}

/// A list argument yields its strings; an absent one is empty only where optional, and a non-array or non-string element is an error.
#[test]
fn a_list_argument_is_its_texts_and_absent_only_where_optional() {
    let given = args(json!({"bundles": ["a", "b"], "bad": ["a", 1], "one": "a"}));
    assert_eq!(
        texts("t", &given, "bundles", true),
        Ok(vec!["a".to_string(), "b".to_string()])
    );
    assert_eq!(texts("t", &given, "tags", false), Ok(Vec::new()));
    assert!(texts("t", &given, "tags", true).is_err());
    assert!(texts("t", &given, "bad", false).is_err());
    assert!(texts("t", &given, "one", false).is_err());
}

/// Each argument error's display is its code and named args.
#[test]
fn each_argument_error_reports_its_args() {
    use coded_diagnostic::Diagnostic;
    let missing = ToolArgs::Missing {
        tool: "message_send".to_string(),
        argument: "text".to_string(),
    };
    assert_eq!(
        missing.to_string(),
        "mcp-server-argument-missing tool=message_send argument=text"
    );
    assert_eq!(
        ToolArgs::Unknown {
            tool: "x".to_string()
        }
        .args()
        .len(),
        1
    );
    assert_eq!(
        ToolArgs::Delivery {
            given: "shout".to_string()
        }
        .to_string(),
        "mcp-server-delivery-invalid given=shout"
    );
}

/// Every offered tool's description is the owner-approved text byte for byte, so an edit to a description file shows up here.
#[test]
fn every_tool_offered_is_described_in_the_approved_words() {
    let approved = [
        ("session_list", "List sessions: this project's, or with `all` every project's. Each has its name, title, state, agent, engine and owner; give a full name to session_show or message_send to reach a session of another project."),
        ("session_show", "Show one session as the daemon has it: its state, owner, children and pending messages. Its tags come only when `tags` is true."),
        ("transcript_show", "Show a session's transcript, its lines as its hooks have delivered them so far."),
        ("context_assemble", "Load the fragments you chose from this project's premise index, by the names it lists."),
        ("child_launch", "Launch a child of yours: a session of its own, run by the user's daemon, that takes its task as its first turn and stays open between tasks until you close it. Give it its task when you launch it, or send it one after: a child with no task sits idle. To have it work in another ctxloom project, give that project's directory as `project` (relative to your own project's root); it runs there on that project's own config, and only once the user has trusted that project. Prefer children launched this way to your engine's own subagents; each is a recorded, resumable session of its own that the user can see and steer. A child has neither its engine's own subagents nor its engine's own message tool: it delegates by launching children of its own, and reaches you, as you reach it, with message_send. Give it a `title` saying in a few words what it is for; without one, the titler names it from its task. Give it an `agent`, chosen by its purpose from the project's agent list; a launch that names none is refused, and the refusal names the agents."),
        ("message_send", "Send a message to a session: one of your children, your owner (`to` is `parent`), or any session in any project by its full name (as session_list gives it). `delivery` says how it reaches the session: wake (the default: start a turn if it is idle, else wait for its turn to end, then start one), steer (join the turn in flight without cutting it, read once its running tools finish), urgent (end the turn in flight at its next point, without an error, then start a turn on it; an engine without it takes it as a steer, or a wake) or interrupt (cut the turn in flight now, killing its running tools, then start a turn on it). steer, urgent and interrupt are for your own children and from the user; any other sender is refused. A child's wake to its owner is held until the child's turn ends and arrives in one message with how the turn ended; send urgent when the owner must read it at once. A delivery the session's engine cannot honour exactly is lowered to the nearest less urgent kind it can (never raised), and the answer names the kind delivered (`lowered` says what was asked and what it became). To answer a message, send back with its id as `in_reply_to`. A child has no way to ask the human a question itself (its engine's own AskUserQuestion is denied and nothing would answer it): send the question to your parent with this tool, and your coordinator puts it to the human."),
        ("child_close", "Close one of your children: its engine is ended, and it takes no more messages."),
        ("child_clear", "Clear one of your children's conversation, as its engine's own /clear does."),
        ("child_repurpose", "Turn one of your children to a new task in one call: its conversation is cleared, as child_clear does, its title is set to say what it now does, and the task is sent to it as a wake. The child keeps its name and its agent and stays open; use this to reuse a child that has finished instead of launching another."),
        ("child_retitle", "Have the titler write one of your children's titles again from its first prompt, replacing the one it has now unless you or the user set another first. Use it when a child's title no longer says what it does; to give a title yourself, use child_repurpose."),
        // texts.md §1 (step 8 U4, D14), accepted verbatim (owner,
        // 2026-11-16; reviewed before release).
        ("approval_prompt", "Ask the user whether a tool call may run. Your engine calls this itself, as its permission prompt, when its permissions say to ask; you never need to call it. The call waits while the user decides from their own terminal, and answers with their choice: run it this once, run it for the rest of this session, always run it, or do not. If nobody answers in time, it is denied. A denial carries a message: read it, do not retry the same call unasked, and tell the user what you wanted to run and why."),
    ];
    let offered = tools();
    assert_eq!(offered.len(), approved.len());
    for tool in &offered {
        let said = tool.description.as_deref().unwrap_or_default();
        assert!(!said.trim().is_empty(), "{} is described", tool.name);
        assert_eq!(
            said,
            said.trim(),
            "{}: no surrounding whitespace",
            tool.name
        );
        let words = approved
            .iter()
            .find(|(name, _)| *name == tool.name)
            .map(|(_, words)| *words);
        assert_eq!(Some(said), words, "{}", tool.name);
    }
}

/// A description drops its file's closing newline (either convention) and nothing else.
#[test]
fn a_description_is_its_file_without_the_closing_newline() {
    assert_eq!(super::describe("Words.\n"), "Words.");
    assert_eq!(super::describe("Words.\r\n"), "Words.");
    assert_eq!(super::describe("Words."), "Words.");
    assert_eq!(super::describe(" Words. \n"), " Words. ");
}

/// `session_show`'s session argument is a string described as a harp or a full name.
#[test]
fn a_session_argument_is_a_string_naming_a_harp_or_a_full_name() {
    let offered = tools();
    let show = offered.iter().find(|t| t.name == "session_show").unwrap();
    let session = &show.input_schema["properties"]["session"];
    assert_eq!(session["type"], "string", "{session}");
    let description = session["description"].as_str().unwrap();
    assert!(
        description.starts_with("The session: a session's harp in this project"),
        "{description}"
    );
}

/// A message's text is its JSON, which parses back to the same value.
#[test]
fn a_messages_text_is_its_json() {
    let message = json!({"name": "x", "n": 1});
    let text = json_text(&message);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).ok(),
        Some(message),
        "{text}"
    );
}

/// A daemon that answers a launch: what it was asked, in order.
#[derive(Clone, Default)]
struct Launching(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl daemon_api_client::Daemons for Launching {
    type Api = Launching;

    async fn serving(&self) -> Result<Option<Launching>, daemon_api_client::Unreached> {
        Ok(Some(self.clone()))
    }

    async fn reach(&self) -> Result<Launching, daemon_api_client::Unreached> {
        Ok(self.clone())
    }
}

impl daemon_api_client::DaemonApi for Launching {
    async fn get_daemon(
        &self,
        _: daemon_proto::v1::GetDaemonRequest,
    ) -> Result<daemon_proto::v1::Daemon, daemon_api_client::Called> {
        unreachable!()
    }
    async fn stop_daemon(
        &self,
        _: daemon_proto::v1::StopDaemonRequest,
    ) -> Result<daemon_proto::v1::Daemon, daemon_api_client::Called> {
        unreachable!()
    }
    async fn resolve_project(
        &self,
        r: daemon_proto::v1::ResolveProjectRequest,
    ) -> Result<daemon_proto::v1::Project, daemon_api_client::Called> {
        self.0.lock().unwrap().push(format!("resolve {}", r.root));
        Ok(daemon_proto::v1::Project {
            name: "projects/bold-api-pine".to_string(),
            uid: r.project_id,
            root: r.root,
            ..daemon_proto::v1::Project::default()
        })
    }
    async fn get_trust(
        &self,
        r: daemon_proto::v1::GetTrustRequest,
    ) -> Result<daemon_proto::v1::Trust, daemon_api_client::Called> {
        Ok(daemon_proto::v1::Trust {
            name: r.name,
            trusted: true,
            ..daemon_proto::v1::Trust::default()
        })
    }
    async fn get_project(
        &self,
        r: daemon_proto::v1::GetProjectRequest,
    ) -> Result<daemon_proto::v1::Project, daemon_api_client::Called> {
        Ok(daemon_proto::v1::Project {
            name: r.name,
            uid: "calm-otter".to_string(),
            ..daemon_proto::v1::Project::default()
        })
    }
    async fn get_session(
        &self,
        r: daemon_proto::v1::GetSessionRequest,
    ) -> Result<daemon_proto::v1::Session, daemon_api_client::Called> {
        // D16: `tall-oak-crow` holds a child of its own.
        let children = match r.name.ends_with("/sessions/tall-oak-crow") {
            true => vec!["projects/calm-quiet-heron/sessions/olive-quiet-finch".to_string()],
            false => Vec::new(),
        };
        // `brisk-copper-moth` is a hosted child of the caller: it takes a wake.
        let hosted = r.name.ends_with("/sessions/brisk-copper-moth");
        // `cut-child`'s last turn was cut by the user: the engine's words
        // ride only a request that asks for the detail, as the daemon does.
        let last_interruption = r.name.ends_with("/sessions/cut-child").then(|| {
            daemon_proto::v1::SessionInterruption {
                by: "the user".to_string(),
                cause: "interrupted".to_string(),
                output: if r.detail {
                    "STOP what you are doing".to_string()
                } else {
                    String::new()
                },
            }
        });
        Ok(daemon_proto::v1::Session {
            tags: vec!["a-tag".to_string()],
            profiles: vec!["a-profile".to_string()],
            uid: "a-uid".to_string(),
            title: "a title".to_string(),
            last_interruption,
            owner: if hosted {
                "projects/calm-quiet-heron/sessions/amber-quiet-heron".to_string()
            } else {
                String::new()
            },
            engine: if hosted {
                "claude-code".to_string()
            } else {
                String::new()
            },
            name: r.name,
            children,
            ..daemon_proto::v1::Session::default()
        })
    }
    async fn list_sessions(
        &self,
        r: daemon_proto::v1::ListSessionsRequest,
    ) -> Result<daemon_proto::v1::ListSessionsResponse, daemon_api_client::Called> {
        self.0
            .lock()
            .unwrap()
            .push(format!("list {} ended={}", r.parent, r.ended));
        Ok(daemon_proto::v1::ListSessionsResponse {
            sessions: vec![daemon_proto::v1::Session {
                name: "projects/calm-quiet-heron/sessions/old-one".to_string(),
                title: "t".to_string(),
                agent: "coder".to_string(),
                uid: "a-uid".to_string(),
                profiles: vec!["a-profile".to_string()],
                project_root: "/r".to_string(),
                ..daemon_proto::v1::Session::default()
            }],
            ..daemon_proto::v1::ListSessionsResponse::default()
        })
    }
    async fn search_sessions(
        &self,
        _: daemon_proto::v1::SearchSessionsRequest,
    ) -> Result<daemon_proto::v1::ListSessionsResponse, daemon_api_client::Called> {
        unreachable!()
    }
    async fn list_agents(
        &self,
        r: daemon_proto::v1::ListAgentsRequest,
    ) -> Result<
        daemon_api_client::Read<daemon_proto::v1::ListAgentsResponse>,
        daemon_api_client::Called,
    > {
        self.0.lock().unwrap().push(format!("agents {}", r.parent));
        let agent = |name: &str, description: &str| daemon_proto::v1::Agent {
            name: format!("{}/agents/{name}", r.parent),
            description: description.to_string(),
            ..<daemon_proto::v1::Agent as Default>::default()
        };
        Ok(daemon_api_client::Read {
            answer: daemon_proto::v1::ListAgentsResponse {
                agents: vec![
                    agent("developer", "Implements Rust changes test-first"),
                    agent("worker", ""),
                ],
                ..daemon_proto::v1::ListAgentsResponse::default()
            },
            notices: Vec::new(),
        })
    }
    async fn delete_session(
        &self,
        r: daemon_proto::v1::DeleteSessionRequest,
    ) -> Result<daemon_proto::v1::DeleteSessionResponse, daemon_api_client::Called> {
        let presentable = r.caller.as_ref().and_then(|c| c.presentable.as_ref());
        self.0.lock().unwrap().push(format!(
            "delete {} validate={} etag={} answers={} ask={:?} launch={:?}",
            r.name,
            r.validate_only,
            r.etag,
            r.answers.len(),
            presentable.map(|p| p.can_ask),
            presentable.map(|p| p.can_launch),
        ));
        Ok(daemon_proto::v1::DeleteSessionResponse {
            etag: "7".to_string(),
            needs: vec![a_confirm()],
            ..daemon_proto::v1::DeleteSessionResponse::default()
        })
    }
    async fn create_fragment(
        &self,
        r: daemon_proto::v1::CreateFragmentRequest,
    ) -> Result<daemon_proto::v1::CreateFragmentResponse, daemon_api_client::Called> {
        let presentable = r.caller.as_ref().and_then(|c| c.presentable.as_ref());
        self.0.lock().unwrap().push(format!(
            "create {} {} validate={} answers={} given={} ask={:?} launch={:?}",
            r.parent,
            r.fragment_id,
            r.validate_only,
            r.answers.len(),
            r.fragment.is_some(),
            presentable.map(|p| p.can_ask),
            presentable.map(|p| p.can_launch),
        ));
        Ok(daemon_proto::v1::CreateFragmentResponse {
            needs: vec![a_confirm()],
            ..daemon_proto::v1::CreateFragmentResponse::default()
        })
    }
    async fn send_message(
        &self,
        r: daemon_proto::v1::SendMessageRequest,
    ) -> Result<daemon_proto::v1::SendMessageResponse, daemon_api_client::Called> {
        self.0.lock().unwrap().push("write".to_string());
        Ok(daemon_proto::v1::SendMessageResponse {
            message_id: r.request_id,
            applied: Some(true),
            delivered: Some(r.delivery),
        })
    }
    async fn close_session(
        &self,
        _: daemon_proto::v1::CloseSessionRequest,
    ) -> Result<daemon_proto::v1::CloseSessionResponse, daemon_api_client::Called> {
        self.0.lock().unwrap().push("write".to_string());
        Ok(daemon_proto::v1::CloseSessionResponse {
            applied: Some(true),
            ..daemon_proto::v1::CloseSessionResponse::default()
        })
    }
    async fn watch_top(
        &self,
        _: daemon_proto::v1::WatchTopRequest,
    ) -> Result<Box<dyn daemon_api_client::TopEvents>, daemon_api_client::Called> {
        // Every child a test launches is live: named, or minted, in its
        // owner's project, or in the one a launch names.
        let live = [
            "projects/calm-quiet-heron/sessions/brisk-copper-moth",
            "projects/calm-quiet-heron/sessions/minted-child-name",
            "projects/bold-api-pine/sessions/brisk-copper-moth",
        ];
        let snapshot = daemon_proto::v1::TopEvent {
            event: Some(daemon_proto::v1::top_event::Event::Snapshot(
                daemon_proto::v1::TopSnapshot {
                    sessions: live
                        .iter()
                        .map(|name| daemon_proto::v1::Session {
                            name: name.to_string(),
                            state: daemon_proto::v1::session::State::Live as i32,
                            ..daemon_proto::v1::Session::default()
                        })
                        .collect(),
                    approvals: Vec::new(),
                },
            )),
        };
        Ok(Box::new(Told(Some(snapshot))))
    }
    async fn handle_sync(
        &self,
        _: daemon_api_client::CommandBook,
        _: Vec<String>,
    ) -> Result<daemon_api_client::Synced, daemon_api_client::Called> {
        self.0.lock().unwrap().push("write".to_string());
        Ok(daemon_api_client::Synced {
            applied: true,
            projections: Vec::new(),
        })
    }
}

/// A watch that tells one event and ends.
struct Told(Option<daemon_proto::v1::TopEvent>);

impl daemon_api_client::TopEvents for Told {
    fn next(&mut self) -> daemon_api_client::NextTopEvent<'_> {
        let next = self.0.take().map(Ok);
        Box::pin(async move { next })
    }
}

/// `child_launch` launches the calling session's own child, named as asked or minted, planned for the agent asked, and answers with the child's session.
#[tokio::test]
async fn child_launch_launches_the_sessions_own_child() {
    let daemons = Launching::default();
    let caller = daemon_api_client::Caller::new(
        daemons.clone(),
        "projects/calm-quiet-heron/sessions/amber-quiet-heron",
        daemon_proto::v1::Caller::default(),
        Box::new(|| "id-1".to_string()),
    )
    .unwrap_or_else(|_| panic!("a name"))
    .naming(Box::new(|| "minted-child-name".to_string()));
    let answered = super::dispatch(
        &caller,
        &Engine::default(),
        "child_launch",
        &args(json!({"name": "brisk-copper-moth", "agent": "reviewer", "task": "t", "runtime": "host", "workspace": "none"})),
    )
    .await
    .unwrap_or_else(|_| panic!("launched"));
    let session: serde_json::Value = serde_json::from_str(&answered[0]).unwrap();
    assert_eq!(
        session["name"],
        "projects/calm-quiet-heron/sessions/brisk-copper-moth"
    );
    // ONE write: no hand-off first.
    assert_eq!(*daemons.0.lock().unwrap(), ["write".to_string()]);
    let minted = super::dispatch(
        &caller,
        &Engine::default(),
        "child_launch",
        &args(json!({"agent": "reviewer", "runtime": "host", "workspace": "none"})),
    )
    .await
    .unwrap_or_else(|_| panic!("launched"));
    let session: serde_json::Value = serde_json::from_str(&minted[0]).unwrap();
    assert_eq!(
        session["name"],
        "projects/calm-quiet-heron/sessions/minted-child-name"
    );
}

/// A launch naming no agent (absent or empty) is refused with the project's agents and what each is for, and launches nothing, since the default agent is the user's to take.
#[tokio::test]
async fn child_launch_without_an_agent_is_refused_naming_the_agents() {
    for given in [json!({"task": "t"}), json!({"agent": "", "task": "t"})] {
        let daemons = Launching::default();
        let caller = daemon_api_client::Caller::new(
            daemons.clone(),
            "projects/calm-quiet-heron/sessions/amber-quiet-heron",
            daemon_proto::v1::Caller::default(),
            Box::new(|| "id-1".to_string()),
        )
        .unwrap_or_else(|_| panic!("a name"));
        let refused = super::dispatch(&caller, &Engine::default(), "child_launch", &args(given))
            .await
            .expect_err("refused");
        assert_eq!(refused.code(), "mcp-server-agent-required");
        let args = refused.args();
        let (_, agents) = args
            .iter()
            .find(|(name, _)| *name == "agents")
            .expect("the agents are an argument");
        let agents = format!("{agents:?}");
        assert!(
            agents.contains("developer: Implements Rust changes test-first")
                && agents.contains("worker"),
            "{agents}"
        );
        assert_eq!(
            *daemons.0.lock().unwrap(),
            ["agents projects/calm-quiet-heron".to_string()],
            "nothing was launched"
        );
    }
}

/// A call with an argument the tool does not declare (such as `prompt` for `task`) is refused and reaches no daemon.
#[tokio::test]
async fn child_launch_with_an_undeclared_argument_is_refused_and_launches_nothing() {
    let daemons = Launching::default();
    let caller = daemon_api_client::Caller::new(
        daemons.clone(),
        "projects/calm-quiet-heron/sessions/amber-quiet-heron",
        daemon_proto::v1::Caller::default(),
        Box::new(|| "id-1".to_string()),
    )
    .unwrap_or_else(|_| panic!("a name"))
    .naming(Box::new(|| "minted-child-name".to_string()));
    let refused = super::dispatch(
        &caller,
        &Engine::default(),
        "child_launch",
        &args(json!({"agent": "reviewer", "prompt": "x"})),
    )
    .await
    .expect_err("refused");
    assert_eq!(refused.code(), "mcp-server-unknown-argument");
    assert_eq!(
        format!("{:?}", refused.args()),
        format!(
            "{:?}",
            vec![
                ("tool", Arg::from("child_launch")),
                ("argument", Arg::from("prompt"))
            ]
        )
    );
    assert!(
        daemons.0.lock().unwrap().is_empty(),
        "nothing reached the daemon"
    );
}

/// An argument of the wrong type is refused naming the type the tool's schema declares, and runs nothing.
#[tokio::test]
async fn an_argument_of_the_wrong_type_is_refused_and_runs_nothing() {
    for (tool, given, argument, expected) in [
        (
            "child_launch",
            json!({"agent": "reviewer", "task": 7}),
            "task",
            "string",
        ),
        ("session_list", json!({"all": "yes"}), "all", "boolean"),
        (
            "context_assemble",
            json!({"bundles": "one"}),
            "bundles",
            "array",
        ),
        (
            "context_assemble",
            json!({"bundles": [1]}),
            "bundles",
            "array",
        ),
    ] {
        let daemons = Launching::default();
        let caller = daemon_api_client::Caller::new(
            daemons.clone(),
            "projects/calm-quiet-heron/sessions/amber-quiet-heron",
            daemon_proto::v1::Caller::default(),
            Box::new(|| "id-1".to_string()),
        )
        .unwrap_or_else(|_| panic!("a name"))
        .naming(Box::new(|| "minted-child-name".to_string()));
        let refused = super::dispatch(&caller, &Engine::default(), tool, &args(given))
            .await
            .expect_err("refused");
        assert_eq!(refused.code(), "mcp-server-argument-type", "{tool}");
        assert_eq!(
            format!("{:?}", refused.args()),
            format!(
                "{:?}",
                vec![
                    ("tool", Arg::from(tool)),
                    ("argument", Arg::from(argument)),
                    ("expected", Arg::from(expected))
                ]
            ),
            "{tool}"
        );
        assert!(daemons.0.lock().unwrap().is_empty(), "{tool}");
    }
}

/// The argument check reads each tool's own schema, so every offered tool refuses an undeclared key.
#[test]
fn every_tool_refuses_a_key_its_schema_does_not_declare() {
    for tool in tools() {
        let given = args(json!({"no_such_argument": 1}));
        let refused = super::check_arguments(tool.name.as_ref(), &given).expect_err("refused");
        assert_eq!(
            refused,
            ToolArgs::UnknownArgument {
                tool: tool.name.to_string(),
                argument: "no_such_argument".to_string()
            },
            "{}",
            tool.name
        );
    }
}

/// `child_launch` with a `project` resolves that directory as the caller would and launches the child in that project.
#[tokio::test]
async fn child_launch_with_a_project_launches_the_child_there() {
    let daemons = Launching::default();
    let resolved = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&resolved);
    let caller = daemon_api_client::Caller::new(
        daemons.clone(),
        "projects/calm-quiet-heron/sessions/amber-quiet-heron",
        daemon_proto::v1::Caller::default(),
        Box::new(|| "id-1".to_string()),
    )
    .unwrap_or_else(|_| panic!("a name"))
    .resolving(std::sync::Arc::new(move |dir: &str| {
        seen.lock().unwrap().push(dir.to_string());
        Ok(daemon_proto::v1::ResolveProjectRequest {
            project_id: "api-otter".to_string(),
            root: "/work/api".to_string(),
            ..daemon_proto::v1::ResolveProjectRequest::default()
        })
    }));
    let answered = super::dispatch(
        &caller,
        &Engine::default(),
        "child_launch",
        &args(json!({"name": "brisk-copper-moth", "agent": "reviewer", "project": "../api", "task": "t", "runtime": "host", "workspace": "none"})),
    )
    .await
    .unwrap_or_else(|_| panic!("launched"));
    assert_eq!(*resolved.lock().unwrap(), ["../api"]);
    let session: serde_json::Value = serde_json::from_str(&answered[0]).unwrap();
    assert_eq!(
        session["name"],
        "projects/bold-api-pine/sessions/brisk-copper-moth"
    );
    let log = daemons.0.lock().unwrap().clone();
    assert_eq!(log[0], "resolve /work/api");
    assert!(
        log.iter().all(|call| !call.starts_with("hand-off")),
        "no hand-off: {log:?}"
    );
}

/// The engine, as a test stands it in (step 10c U11): whether it can be
/// asked, its answer to each confirmation, and each question it was put.
#[derive(Default)]
struct Engine {
    can: bool,
    yes: bool,
    asked: std::sync::Mutex<Vec<serde_json::Value>>,
}

impl Engine {
    fn answering(yes: bool) -> Engine {
        Engine {
            can: true,
            yes,
            ..Engine::default()
        }
    }

    fn asked(&self) -> Vec<serde_json::Value> {
        self.asked.lock().unwrap().clone()
    }
}

impl super::Elicit for Engine {
    fn can(&self) -> bool {
        self.can
    }

    async fn ask(&self, params: serde_json::Value) -> Option<(String, Option<serde_json::Value>)> {
        self.asked.lock().unwrap().push(params);
        let action = if self.yes { "accept" } else { "decline" };
        Some((action.to_string(), Some(json!({"confirmed": true}))))
    }
}

fn a_confirm() -> daemon_proto::v1::Need {
    daemon_proto::v1::Need {
        id: "confirm".to_string(),
        optional: false,
        kind: Some(daemon_proto::v1::need::Kind::Confirm(
            daemon_proto::v1::Confirm {
                text: "Go on?".to_string(),
                ..daemon_proto::v1::Confirm::default()
            },
        )),
    }
}

fn session_caller(daemons: &Launching) -> daemon_api_client::Caller<Launching> {
    daemon_api_client::Caller::new(
        daemons.clone(),
        "projects/calm-quiet-heron/sessions/amber-quiet-heron",
        daemon_proto::v1::Caller::default(),
        Box::new(|| "id-1".to_string()),
    )
    .unwrap_or_else(|_| panic!("a name"))
}

/// `session_list` leaves ended sessions out unless `ended` is set, and `all` lists every project's.
#[tokio::test]
async fn session_list_asks_for_the_ended_sessions_only_with_the_flag() {
    let daemons = Launching::default();
    for given in [json!({}), json!({"ended": true}), json!({"all": true})] {
        super::dispatch(
            &session_caller(&daemons),
            &Engine::default(),
            "session_list",
            &args(given),
        )
        .await
        .unwrap_or_else(|_| panic!("listed"));
    }
    assert_eq!(
        *daemons.0.lock().unwrap(),
        [
            "list projects/calm-quiet-heron ended=false",
            "list projects/calm-quiet-heron ended=true",
            "list projects/- ended=false"
        ]
    );
}

/// `session_list`'s schema offers `ended` as a boolean.
#[test]
fn session_list_offers_the_ended_flag() {
    let listed = super::tools();
    let tool = listed.iter().find(|t| t.name == "session_list").unwrap();
    assert_eq!(tool.input_schema["properties"]["ended"]["type"], "boolean");
}

/// One `child_repurpose` call writes ONE command (the clear, the title and the task together), and answers with the repurpose id.
#[tokio::test]
async fn child_repurpose_is_one_command_in_one_call() {
    let daemons = Launching::default();
    let answered = super::dispatch(
        &session_caller(&daemons),
        &Engine::default(),
        "child_repurpose",
        &args(json!({"child": "brisk-copper-moth", "title": "t", "task": "do it"})),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"));
    let writes = daemons
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|a| *a == "write")
        .count();
    assert_eq!(writes, 1);
    assert!(
        answered.iter().any(|a| a.contains("\"repurpose_id\"")),
        "{answered:?}"
    );
}

/// `child_retitle` needs its child and then asks the daemon through the shared retitle.
#[tokio::test]
async fn child_retitle_needs_its_child_and_goes_through_the_shared_retitle() {
    let refused = super::dispatch(
        &session_caller(&Launching::default()),
        &Engine::default(),
        "child_retitle",
        &args(json!({})),
    )
    .await;
    assert!(refused.is_err(), "no child");
    let asked = super::dispatch(
        &session_caller(&Launching::default()),
        &Engine::default(),
        "child_retitle",
        &args(json!({"child": "brisk-copper-moth"})),
    )
    .await;
    assert!(asked.is_ok(), "{asked:?}");
}

/// `child_repurpose` is refused when any of child, title or task is missing.
#[tokio::test]
async fn child_repurpose_needs_its_child_title_and_task() {
    for missing in ["child", "title", "task"] {
        let mut given = args(json!({"child": "c", "title": "t", "task": "x"}));
        given.remove(missing);
        let refused = super::dispatch(
            &session_caller(&Launching::default()),
            &Engine::default(),
            "child_repurpose",
            &given,
        )
        .await;
        assert!(refused.is_err(), "{missing}");
    }
}

/// Closing a child that holds children of its own asks the engine to confirm the cascade, naming them; yes closes it, no closes nothing and says so.
#[tokio::test]
async fn child_close_of_a_child_with_children_asks_to_confirm_first() {
    for yes in [true, false] {
        let daemons = Launching::default();
        let engine = Engine::answering(yes);
        let answered = super::dispatch(
            &session_caller(&daemons),
            &engine,
            "child_close",
            &args(json!({"child": "tall-oak-crow"})),
        )
        .await
        .unwrap_or_else(|_| panic!("answered"));
        let asked = engine.asked();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(
            asked[0]["message"],
            "Close \"tall-oak-crow\" and, with it, \"olive-quiet-finch\"?"
        );
        let wrote = daemons.0.lock().unwrap().contains(&"write".to_string());
        assert_eq!(wrote, yes, "{answered:?}");
        assert_eq!(answered[0].contains("was not closed"), !yes, "{answered:?}");
    }
}

/// A close that takes no child with it is not asked, and a cascade close on an engine that cannot be asked closes nothing.
#[tokio::test]
async fn child_close_asks_only_for_a_cascade_and_only_an_engine_that_can_answer() {
    let daemons = Launching::default();
    let engine = Engine::answering(true);
    super::dispatch(
        &session_caller(&daemons),
        &engine,
        "child_close",
        &args(json!({"child": "brisk-copper-moth"})),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"));
    assert!(engine.asked().is_empty());
    assert!(daemons.0.lock().unwrap().contains(&"write".to_string()));
    let daemons = Launching::default();
    let mute = Engine::default();
    let answered = super::dispatch(
        &session_caller(&daemons),
        &mute,
        "child_close",
        &args(json!({"child": "tall-oak-crow"})),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"));
    assert!(mute.asked().is_empty());
    assert!(!daemons.0.lock().unwrap().contains(&"write".to_string()));
    assert!(answered[0].contains("was not closed"), "{answered:?}");
}

/// A preview's needs are put to the engine one by one with each answer kept; no needs means nothing asked and nothing declined.
#[tokio::test]
async fn a_previews_needs_are_each_asked_and_answered() {
    let confirm = |id: &str| daemon_proto::v1::Need {
        id: id.to_string(),
        kind: Some(daemon_proto::v1::need::Kind::Confirm(
            daemon_proto::v1::Confirm {
                text: format!("{id}?"),
                ..daemon_proto::v1::Confirm::default()
            },
        )),
        optional: false,
    };
    let engine = Engine::answering(true);
    let answered = super::answers(&engine, &[confirm("a"), confirm("b")])
        .await
        .unwrap();
    let ids: Vec<&str> = answered.iter().map(|a| a.need_id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert_eq!(engine.asked().len(), 2);
    assert_eq!(
        super::answers(&Engine::default(), &[]).await,
        Some(Vec::new())
    );
}

/// The test build's removal previews first, puts the needs to the engine, then applies with the preview's etag and the answers; a declining engine leaves it a preview.
#[tokio::test]
async fn a_test_removal_previews_asks_and_applies_with_the_previews_etag() {
    let daemons = Launching::default();
    let engine = Engine::answering(true);
    let done = super::dispatch(
        &session_caller(&daemons),
        &engine,
        super::TEST_REMOVE_SESSION,
        &args(json!({"session": "brisk-copper-moth"})),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"));
    let name = "projects/calm-quiet-heron/sessions/brisk-copper-moth";
    let calls: Vec<String> = daemons
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.starts_with("delete"))
        .cloned()
        .collect();
    assert_eq!(
        calls,
        [
            format!(
                "delete {name} validate=true etag= answers=0 ask=Some(true) launch=Some(false)"
            ),
            format!(
                "delete {name} validate=false etag=7 answers=1 ask=Some(true) launch=Some(false)"
            ),
        ]
    );
    assert_eq!(engine.asked().len(), 1);
    assert!(done[0].contains("\"etag\":\"7\""), "{done:?}");

    let declining = Launching::default();
    let said = super::dispatch(
        &session_caller(&declining),
        &Engine::answering(false),
        super::TEST_REMOVE_SESSION,
        &args(json!({"session": "brisk-copper-moth"})),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"));
    assert_eq!(said, ["\"brisk-copper-moth\" was not removed"]);
    let applies = declining
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.starts_with("delete") && a.contains("validate=false"))
        .count();
    assert_eq!(applies, 0);
}

/// The test build's fragment create previews, then applies with the engine's answers, carrying the fragment id in both, and a decline creates nothing.
#[tokio::test]
async fn a_test_fragment_create_previews_asks_and_applies() {
    let daemons = Launching::default();
    let done = super::dispatch(
        &session_caller(&daemons),
        &Engine::answering(true),
        super::TEST_CREATE_FRAGMENT,
        &args(json!({"bundle": "demo", "fragment": "golang"})),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"));
    let calls: Vec<String> = daemons
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.starts_with("create"))
        .cloned()
        .collect();
    let parent = calls[0].split(' ').nth(1).unwrap().to_string();
    assert!(parent.ends_with("/bundles/demo"), "{parent}");
    assert_eq!(
        calls,
        [
            format!("create {parent} golang validate=true answers=0 given=true ask=Some(true) launch=Some(false)"),
            format!("create {parent} golang validate=false answers=1 given=true ask=Some(true) launch=Some(false)"),
        ]
    );
    assert!(done[0].contains("needs"), "{done:?}");

    let declining = Launching::default();
    let said = super::dispatch(
        &session_caller(&declining),
        &Engine::answering(false),
        super::TEST_CREATE_FRAGMENT,
        &args(json!({"bundle": "demo", "fragment": "golang"})),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"));
    assert_eq!(said, ["\"golang\" was not created"]);
}

/// A tool the build does not know is refused rather than dispatched.
#[tokio::test]
async fn an_unknown_tool_is_refused_by_name() {
    let daemons = Launching::default();
    let refused = super::dispatch(
        &session_caller(&daemons),
        &Engine::default(),
        "no_such_tool",
        &args(json!({})),
    )
    .await;
    assert!(refused.is_err());
}

/// A launch naming no runtime or no workspace is refused as a missing argument and launches nothing.
#[tokio::test]
async fn child_launch_without_its_axes_is_refused_as_a_missing_argument() {
    for (given, missing) in [
        (json!({"agent": "reviewer"}), "runtime"),
        (json!({"agent": "reviewer", "runtime": "host"}), "workspace"),
    ] {
        let daemons = Launching::default();
        let caller = daemon_api_client::Caller::new(
            daemons.clone(),
            "projects/calm-quiet-heron/sessions/amber-quiet-heron",
            daemon_proto::v1::Caller::default(),
            Box::new(|| "id-1".to_string()),
        )
        .unwrap_or_else(|_| panic!("a name"));
        let refused = super::dispatch(&caller, &Engine::default(), "child_launch", &args(given))
            .await
            .expect_err("refused");
        assert_eq!(refused.code(), "mcp-server-argument-missing");
        assert!(format!("{:?}", refused.args()).contains(missing));
        assert!(daemons.0.lock().unwrap().is_empty());
    }
}

/// `session_show` gives an agent a cut turn as one line (who and why) and never the engine's own words, which are a person's to ask for.
#[tokio::test]
async fn session_show_gives_an_agent_the_interruption_as_one_line_and_never_the_engines_words() {
    let daemons = Launching::default();
    let shown = super::dispatch(
        &session_caller(&daemons),
        &Engine::default(),
        "session_show",
        &args(json!({"session": "cut-child"})),
    )
    .await
    .unwrap_or_else(|_| panic!("shown"));
    let text = format!("{shown:?}");
    assert!(text.contains("interrupted"), "{text}");
    assert!(text.contains("the user"), "{text}");
    assert!(!text.contains("STOP what you are doing"), "{text}");
}

/// `session_show` offers no `detail` argument, so an agent cannot ask for the engine's words.
#[test]
fn session_show_offers_no_detail_argument() {
    let listed = super::tools();
    let tool = listed.iter().find(|t| t.name == "session_show").unwrap();
    assert!(tool.input_schema["properties"].get("detail").is_none());
}

/// A write held for want of a daemon is answered as queued with its key and notice, neither success nor error; a sent write is answered with its id alone.
#[test]
fn a_queued_write_is_answered_queued_with_its_key_and_notice() {
    let sent = daemon_api_client::Written {
        session: daemon_proto::v1::Session::default(),
        id: "id-1".to_string(),
        applied: true,
        delivered: None,
        queued: None,
    };
    assert_eq!(
        super::answered_id("message_id", &sent),
        json!({"message_id": "id-1"}).to_string()
    );
    let queued = daemon_api_client::Written {
        applied: false,
        delivered: None,
        queued: Some(daemon_api_client::Queued {
            key: "id-1".to_string(),
            notice: daemon_proto::v1::Notice {
                code: daemon_api_client::HELD_QUEUED.to_string(),
                args: Vec::new(),
                text: "the message is queued".to_string(),
            },
        }),
        ..sent
    };
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&super::answered_id("message_id", &queued))
            .unwrap(),
        json!({
            "message_id": "id-1",
            "queued": {"key": "id-1"},
            "notice": {"code": daemon_api_client::HELD_QUEUED, "text": "the message is queued"},
        })
    );
}

async fn answered(tool: &str, given: serde_json::Value) -> Vec<serde_json::Value> {
    let daemons = Launching::default();
    super::dispatch(
        &session_caller(&daemons),
        &Engine::default(),
        tool,
        &args(given),
    )
    .await
    .unwrap_or_else(|_| panic!("answered"))
    .iter()
    .map(|part| serde_json::from_str(part).unwrap())
    .collect()
}

/// `session_list` answers compact rows per session and nothing of the full record.
#[tokio::test]
async fn test_session_list_answers_the_compact_rows() {
    let rows = answered("session_list", json!({})).await;
    assert_eq!(
        rows[0],
        json!({"sessions": [{
            "name": "projects/calm-quiet-heron/sessions/old-one",
            "title": "t",
            "agent": "coder"
        }]})
    );
}

/// `session_show` leaves tags out unless asked and keeps the rest of the record.
#[tokio::test]
async fn test_session_show_leaves_tags_out_unless_asked() {
    let plain = answered("session_show", json!({"session": "x"})).await;
    assert!(plain[0].get("tags").is_none(), "{}", plain[0]);
    assert_eq!(plain[0]["uid"], "a-uid");
    let asked = answered("session_show", json!({"session": "x", "tags": true})).await;
    assert_eq!(asked[0]["tags"], json!(["a-tag"]));
}

/// `child_close` answers name, state and closed and nothing else.
#[tokio::test]
async fn test_child_close_answers_name_state_and_closed_only() {
    let done = answered("child_close", json!({"child": "olive-quiet-finch"})).await;
    let keys: Vec<&String> = done[0].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["name", "state", "closed"], "{}", done[0]);
}

/// Clear, retitle and send answer the session's name and state, and nothing more.
#[tokio::test]
async fn test_writes_answer_name_and_state_beside_their_id() {
    for (tool, given) in [
        ("child_clear", json!({"child": "olive-quiet-finch"})),
        ("child_retitle", json!({"child": "olive-quiet-finch"})),
        (
            "message_send",
            json!({"to": "olive-quiet-finch", "text": "hi"}),
        ),
    ] {
        let done = answered(tool, given).await;
        let keys: Vec<&String> = done[0].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["name", "state"], "{tool}: {}", done[0]);
    }
}

/// A session granted no children is never offered `child_launch`, every other tool stays, and a limit of one or none named lists all.
#[test]
fn a_session_granted_no_children_is_not_offered_child_launch() {
    let names = |limit| {
        super::tools_offered(limit)
            .iter()
            .map(|tool| tool.name.to_string())
            .collect::<Vec<_>>()
    };
    let all: Vec<String> = TOOL_NAMES.iter().map(|name| (*name).to_string()).collect();
    assert_eq!(names(None), all);
    assert_eq!(names(Some(1)), all);
    let without: Vec<String> = all
        .iter()
        .filter(|name| *name != "child_launch")
        .cloned()
        .collect();
    assert_eq!(names(Some(0)), without);
    assert!(!super::offers(Some(0), "child_launch"));
    assert!(super::offers(Some(0), "message_send"));
    assert!(super::offers(Some(2), "child_launch"));
    assert!(super::offers(None, "child_launch"));
}

/// A message the target's engine could not honour as asked is answered with what it was lowered
/// to, beside its id; one it honoured is answered with its id alone.
#[test]
fn a_message_answer_says_when_the_delivery_was_lowered() {
    let written = |delivered: &str| daemon_api_client::Written {
        session: daemon_proto::v1::Session::default(),
        id: "m-1".to_string(),
        applied: true,
        delivered: Some(delivered.to_string()),
        queued: None,
    };
    let lowered: serde_json::Value =
        serde_json::from_str(&super::answered_message(&written("steer"), "urgent")).unwrap();
    assert_eq!(
        lowered,
        json!({"message_id": "m-1", "lowered": {"requested": "urgent", "delivered": "steer"}})
    );
    let interrupt: serde_json::Value =
        serde_json::from_str(&super::answered_message(&written("urgent"), "interrupt")).unwrap();
    assert_eq!(
        interrupt,
        json!({"message_id": "m-1", "lowered": {"requested": "interrupt", "delivered": "urgent"}}),
        "a terminal's interrupt is told as lowered to urgent"
    );
    let honoured: serde_json::Value =
        serde_json::from_str(&super::answered_message(&written("urgent"), "urgent")).unwrap();
    assert_eq!(honoured, json!({"message_id": "m-1"}));
}

/// A message id the daemon already had is answered DUPLICATE: the answer says the send recorded
/// nothing new, never a silent success. A message held for want of a daemon is queued, not a
/// duplicate.
#[test]
fn a_message_answer_says_when_it_was_a_duplicate() {
    let written =
        |applied: bool, queued: Option<daemon_api_client::Queued>| daemon_api_client::Written {
            session: daemon_proto::v1::Session::default(),
            id: "m-1".to_string(),
            applied,
            delivered: Some("wake".to_string()),
            queued,
        };
    let again: serde_json::Value =
        serde_json::from_str(&super::answered_message(&written(false, None), "wake")).unwrap();
    assert_eq!(again, json!({"message_id": "m-1", "duplicate": true}));
    let first: serde_json::Value =
        serde_json::from_str(&super::answered_message(&written(true, None), "wake")).unwrap();
    assert_eq!(first, json!({"message_id": "m-1"}));
    let held = daemon_api_client::Queued {
        key: "k".to_string(),
        notice: daemon_proto::v1::Notice::default(),
    };
    let queued: serde_json::Value = serde_json::from_str(&super::answered_message(
        &written(false, Some(held)),
        "wake",
    ))
    .unwrap();
    assert!(queued.get("duplicate").is_none(), "{queued}");
}
