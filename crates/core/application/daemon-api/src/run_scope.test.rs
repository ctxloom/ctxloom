//! What a container run's bearer may ask of the daemon (design 8.1): a const
//! table, deny by default, driven against every writing client method.

use std::sync::{Arc, Mutex};

use angzarr_coordinator::BodyKind;
use daemon_api_client::Caller;
use daemon_ports::{Called, DaemonApi, Daemons, Synced, Unreached};
use daemon_proto::v1;
use runs_application::run_allowlist;
use sessions::Delivery;

use crate::run_scope::{run_scoped, OutsideRunScope, RUN_SCOPED};

const ME: &str = "projects/calm-quiet-heron/sessions/amber-quiet-heron";
const CHILD: &str = "projects/calm-quiet-heron/sessions/brisk-copper-moth";
const SERVICE: &str = "/ctxloom.v1.Ctxloom/";

// The RPCs of 8.1, and only those: the table is the source, and this is its
// reading. A change to the table is a change to this list.
const ADMITTED: &[&str] = &[
    "GetDaemon",
    "GetSession",
    "GetTranscript",
    "WatchSession",
    "SendMessage",
    "CreateApproval",
    "GetApproval",
    "WaitApproval",
    "DeliverHookContext",
    "AcknowledgeHookDelivery",
    "RedeliverContext",
    "CloseSession",
    "CreateHandOff",
    "GetProject",
    "ResolveProject",
    "GetTrust",
    "GetTreeState",
];

/// The run-scope table holds exactly the RPCs design 8.1 admits to a run's bearer, so any change to the table is also a change to the design list.
#[test]
fn the_table_is_the_rpcs_of_the_design() {
    let mut table = RUN_SCOPED.to_vec();
    let mut design = ADMITTED.to_vec();
    table.sort_unstable();
    design.sort_unstable();
    assert_eq!(table, design);
}

/// Each listed RPC is admitted both by its bare name and by its full gRPC path.
#[test]
fn a_listed_rpc_is_admitted_by_name_and_by_its_grpc_path() {
    for rpc in ADMITTED {
        assert!(run_scoped(rpc), "{rpc}");
        assert!(run_scoped(&format!("{SERVICE}{rpc}")), "{rpc} by path");
    }
}

/// The seal key's verbs are the user's alone: a run's bearer is refused each,
/// whatever else the table holds.
#[test]
fn export_import_and_replace_seal_key_are_not_admitted_to_a_run_token() {
    for rpc in ["ExportSealKey", "ImportSealKey", "ReplaceSealKey"] {
        assert!(!run_scoped(rpc), "{rpc}");
        assert!(!run_scoped(&format!("{SERVICE}{rpc}")), "{rpc} by path");
    }
}

/// A station's status and its takeover are the user's alone: a run's bearer is refused each,
/// and so no run's allowlist carries the takeover (the station holders' own list is the gate's,
/// closed and separate from a run's).
#[test]
fn the_station_status_and_takeover_are_not_admitted_to_a_run_token() {
    for rpc in ["GetSiteStatus", "TakeOverStation"] {
        assert!(!run_scoped(rpc), "{rpc}");
        assert!(!run_scoped(&format!("{SERVICE}{rpc}")), "{rpc} by path");
    }
}

/// Every RPC of the service that is not on the table is refused: deny by
/// default, so an RPC added to the service is refused until the table names
/// it. The destroy, stop, listing and administrative RPCs are among them.
#[test]
fn every_rpc_of_the_service_not_on_the_table_is_refused() {
    let service = service_methods();
    assert!(service.len() > 60, "{} methods", service.len());
    for rpc in &service {
        assert_eq!(run_scoped(rpc), ADMITTED.contains(&rpc.as_str()), "{rpc}");
    }
    for refused in [
        "StopDaemon",
        "StopSession",
        "DeleteSession",
        "SweepSessions",
        "ListSessions",
        "SearchSessions",
        "WatchTop",
        "AnswerApproval",
        "ListApprovals",
        "ListTrusts",
        "CreateRun",
        "UpdateConfig",
        "DeleteBundle",
    ] {
        assert!(service.iter().any(|rpc| rpc == refused), "{refused} exists");
        assert!(!run_scoped(refused), "{refused}");
    }
}

/// An unknown RPC name, an empty one, and paths of other services are refused.
#[test]
fn an_unknown_rpc_and_an_empty_one_are_refused() {
    for rpc in [
        "",
        "NoSuchRpc",
        "/ctxloom.v1.Ctxloom/",
        "/other.Service/GetDaemon/x",
    ] {
        assert!(!run_scoped(rpc), "{rpc:?}");
    }
}

/// A name is matched whole: a prefix or a suffix of a listed name is not it.
#[test]
fn a_name_is_matched_whole() {
    for rpc in ["GetSessionX", "GetSessio", "getsession", "XGetSession"] {
        assert!(!run_scoped(rpc), "{rpc}");
    }
}

fn service_methods() -> Vec<String> {
    let set = daemon_proto::descriptors().expect("the descriptor set decodes");
    set.file
        .iter()
        .flat_map(|file| file.service.iter())
        .filter(|service| service.name() == "Ctxloom")
        .flat_map(|service| service.method.iter().map(|m| m.name().to_string()))
        .collect()
}

/// The outside-run-scope refusal is a diagnostic the daemon-api catalog names, with its code and its rpc arg.
#[test]
fn the_refusal_is_the_diagnostic_the_catalog_names() {
    let refused = OutsideRunScope {
        rpc: "StopDaemon".to_string(),
    };
    assert_eq!(
        refused.to_string(),
        "daemon-api-outside-run-scope rpc=StopDaemon"
    );
    let (name, catalog) = crate::EN_US;
    assert_eq!(name, "daemon-api");
    assert!(catalog.contains("daemon-api-outside-run-scope = "));
}

// ---- driven: every writing client method -------------------------------

/// What a client sent: an RPC by name, or a coordinator command by type URL.
#[derive(Clone, Debug, PartialEq)]
enum Sent {
    Rpc(String),
    Command(String),
}

type Log = Arc<Mutex<Vec<Sent>>>;

struct Recorder(Log);

fn unserved(name: &str) -> Called {
    Called::Unimplemented {
        method: format!("{SERVICE}{name}"),
    }
}

impl Recorder {
    fn rpc(&self, name: &str) -> Called {
        self.0.lock().unwrap().push(Sent::Rpc(name.to_string()));
        unserved(name)
    }
}

impl DaemonApi for Recorder {
    async fn get_daemon(&self, _: v1::GetDaemonRequest) -> Result<v1::Daemon, Called> {
        Err(unserved("GetDaemon"))
    }
    async fn stop_daemon(&self, _: v1::StopDaemonRequest) -> Result<v1::Daemon, Called> {
        Err(self.rpc("StopDaemon"))
    }
    async fn resolve_project(&self, _: v1::ResolveProjectRequest) -> Result<v1::Project, Called> {
        Ok(v1::Project::default())
    }
    async fn get_project(&self, _: v1::GetProjectRequest) -> Result<v1::Project, Called> {
        Ok(v1::Project {
            name: "projects/calm-quiet-heron".to_string(),
            uid: "calm-quiet-heron".to_string(),
            ..v1::Project::default()
        })
    }
    async fn get_session(&self, _: v1::GetSessionRequest) -> Result<v1::Session, Called> {
        // A hosted session: `restart` refuses one with no owner.
        Ok(v1::Session {
            owner: ME.to_string(),
            ..v1::Session::default()
        })
    }
    async fn get_trust(&self, _: v1::GetTrustRequest) -> Result<v1::Trust, Called> {
        Ok(v1::Trust::default())
    }
    async fn list_sessions(
        &self,
        _: v1::ListSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        Err(unserved("ListSessions"))
    }
    async fn search_sessions(
        &self,
        _: v1::SearchSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        Err(unserved("SearchSessions"))
    }
    async fn send_message(
        &self,
        _: v1::SendMessageRequest,
    ) -> Result<v1::SendMessageResponse, Called> {
        Err(self.rpc("SendMessage"))
    }
    async fn close_session(
        &self,
        _: v1::CloseSessionRequest,
    ) -> Result<v1::CloseSessionResponse, Called> {
        Err(self.rpc("CloseSession"))
    }
    async fn stop_session(
        &self,
        _: v1::StopSessionRequest,
    ) -> Result<v1::StopSessionResponse, Called> {
        Err(self.rpc("StopSession"))
    }
    async fn delete_session(
        &self,
        _: v1::DeleteSessionRequest,
    ) -> Result<v1::DeleteSessionResponse, Called> {
        Err(self.rpc("DeleteSession"))
    }
    async fn create_hand_off(&self, _: v1::CreateHandOffRequest) -> Result<v1::HandOff, Called> {
        Err(self.rpc("CreateHandOff"))
    }
    async fn create_approval(&self, _: v1::CreateApprovalRequest) -> Result<v1::Approval, Called> {
        Err(self.rpc("CreateApproval"))
    }
    async fn answer_approval(
        &self,
        _: v1::AnswerApprovalRequest,
    ) -> Result<v1::AnswerApprovalResponse, Called> {
        Err(self.rpc("AnswerApproval"))
    }
    async fn handle_sync(
        &self,
        book: daemon_ports::CommandBook,
        _: Vec<String>,
    ) -> Result<Synced, Called> {
        let Some(angzarr_embedded::v1::command_page::Body::Command(command)) =
            book.page.and_then(|page| page.body)
        else {
            panic!("a command page")
        };
        let url = command.payload.expect("a payload").type_url;
        self.0.lock().unwrap().push(Sent::Command(url));
        Err(unserved("HandleSync"))
    }
}

struct Reached(Log);

impl Daemons for Reached {
    type Api = Recorder;

    async fn serving(&self) -> Result<Option<Recorder>, Unreached> {
        Ok(Some(Recorder(Arc::clone(&self.0))))
    }

    async fn reach(&self) -> Result<Recorder, Unreached> {
        Ok(Recorder(Arc::clone(&self.0)))
    }
}

fn context() -> v1::Caller {
    v1::Caller {
        env: Some(v1::EnvVars::default()),
        client: Some(v1::Client {
            kind: v1::client::Kind::Mcp as i32,
            program: "ctxloom".to_string(),
            program_dir: "/opt/ctxloom".to_string(),
            version: "v1.2.3-abc".to_string(),
        }),
        ..v1::Caller::default()
    }
}

fn caller(log: &Log) -> Caller<Reached> {
    let ids = Arc::new(Mutex::new(0));
    Caller::new(
        Reached(Arc::clone(log)),
        ME,
        context(),
        Box::new(move || {
            let mut n = ids.lock().unwrap();
            *n += 1;
            format!("id-{n}")
        }),
    )
    .unwrap()
}

/// Whether a run's gate and table admit what was sent.
fn admitted(sent: &Sent) -> bool {
    match sent {
        Sent::Rpc(name) => run_scoped(name),
        Sent::Command(url) => run_allowlist().permits_body(BodyKind::Command, url).is_ok(),
    }
}

/// One writing client method, driven once: what it sent first and whether a
/// run is to be admitted to send it.
struct Writer {
    method: &'static str,
    admitted: bool,
}

const fn writer(method: &'static str, admitted: bool) -> Writer {
    Writer { method, admitted }
}

/// Every writing method of the client, and the table's verdict on it. A run
/// may message and close its own children, clear them, launch them, retitle
/// them, ask for approval and take its deliveries; it may not stop, import,
/// delete, wake, keep alive, grant or answer.
fn writers() -> Vec<Writer> {
    vec![
        writer("send", true),
        writer("message", true),
        writer("close", true),
        writer("clear", true),
        writer("title", true),
        writer("retitle", true),
        writer("launch", true),
        writer("create_approval", true),
        // Not on the table until the session aggregate guards it by a
        // requester: `SetKept` carries none, so a run could keep alive any
        // session (design 8.1 rules "own child"; the guard is a wire change).
        writer("keep", false),
        writer("stop", false),
        writer("restart", false),
        writer("delete_session", false),
        writer("issue_wake", false),
        writer("disarm_wake", false),
        writer("answer_approval", false),
        writer("grant_trust", false),
        writer("revoke_trust", false),
    ]
}

async fn drive(method: &str, caller: &Caller<Reached>) {
    match method {
        "send" => drop(caller.send(CHILD, Delivery::Wake, "hi").await),
        "message" => drop(
            caller
                .message(CHILD, Delivery::Wake, "hi", None, None)
                .await,
        ),
        "close" => drop(caller.close(CHILD).await),
        "clear" => drop(caller.clear(CHILD).await),
        "title" => drop(caller.title(CHILD, "t").await),
        "retitle" => drop(caller.retitle(CHILD).await),
        "launch" => drop(
            caller
                .launch(&daemon_api_client::Launch {
                    harp: Some("brisk-copper-moth".to_string()),
                    task: "go".to_string(),
                    ..daemon_api_client::Launch::default()
                })
                .await,
        ),
        "create_approval" => drop(caller.create_approval("Bash", "{}", "req").await),
        "keep" => drop(caller.keep(CHILD, true).await),
        "stop" => drop(caller.stop(CHILD).await),
        "restart" => drop(caller.restart(CHILD, "note").await),
        "delete_session" => drop(
            caller
                .delete_session("brisk-copper-moth", v1::DeleteSessionRequest::default())
                .await,
        ),
        "issue_wake" => drop(caller.issue_wake("n", &[]).await),
        "disarm_wake" => drop(caller.disarm_wake("n").await),
        "answer_approval" => drop(
            caller
                .answer_approval(&v1::Approval::default(), "allow", "")
                .await,
        ),
        "grant_trust" => drop(caller.grant_trust("etag", "user").await),
        "revoke_trust" => drop(caller.revoke_trust("user").await),
        other => panic!("{other} is classified but not driven"),
    }
}

/// design 8.1: every writing client method is driven and what it first sends
/// is on the table exactly when the design admits it. A method that sends
/// nothing is not driven, and the test fails on it.
#[tokio::test]
async fn every_writing_client_method_is_on_the_table_or_refused_by_it() {
    for writer in writers() {
        let log: Log = Arc::default();
        drive(writer.method, &caller(&log)).await;
        let sent = log.lock().unwrap().clone();
        assert!(!sent.is_empty(), "{} sent nothing", writer.method);
        for each in &sent {
            assert_eq!(
                admitted(each),
                writer.admitted,
                "{}: {each:?}",
                writer.method
            );
        }
    }
}

/// The methods of the client's callers that do not write, or whose write is
/// composed of the writers above, or whose RPC is one a run's own session
/// reads (`GetSession`, `GetTranscript`, the hook RPCs).
const NOT_WRITERS: &[&str] = &[
    "parent",
    "list_sessions",
    "agents",
    "agents_of",
    "describe_agent",
    "send_as",
    "get_session",
    "get_transcript",
    "close_needs",
    "assemble",
    "create_fragment",
    "repurpose",
    "watch_own",
    "hook_context",
    "acknowledge_hook_delivery",
    "list_approvals",
    "approval",
    "wait_approval",
    "withdraw_approval",
    "get_trust",
    "list_trusts",
];

/// A client method nobody classified fails here: add it to the writers (and
/// the table's verdict) or to the methods that do not write.
#[test]
fn every_public_async_method_of_the_client_callers_is_classified() {
    let known: Vec<&str> = writers()
        .iter()
        .map(|writer| writer.method)
        .chain(NOT_WRITERS.iter().copied())
        .collect::<Vec<_>>()
        .leak()
        .to_vec();
    let sources = [
        (
            "caller.rs",
            include_str!("../../daemon-api-client/src/caller.rs"),
        ),
        (
            "caller_wake.rs",
            include_str!("../../daemon-api-client/src/caller_wake.rs"),
        ),
        (
            "approvals.rs",
            include_str!("../../daemon-api-client/src/approvals.rs"),
        ),
        (
            "trust.rs",
            include_str!("../../daemon-api-client/src/trust.rs"),
        ),
    ];
    for (file, text) in sources {
        for line in text.lines() {
            let Some(rest) = line.trim_start().strip_prefix("pub async fn ") else {
                continue;
            };
            let name = rest.split(['(', '<']).next().unwrap();
            assert!(known.contains(&name), "{file}: `{name}` is not classified");
        }
    }
}
