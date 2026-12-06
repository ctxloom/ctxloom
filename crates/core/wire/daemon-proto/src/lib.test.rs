//! The resource messages carry the names a projection's `Any` is read by.

use super::{accepts_text, v1, v2, SchemaName};
use prost::Name;

#[test]
fn test_a_session_is_named_by_its_full_name() {
    assert_eq!(v1::Session::type_url(), "/ctxloom.v1.Session");
}

// Slice 2 step 5 (S11): a refusal's status is the one its proto declares,
// generated, never spelled in Rust.
#[test]
fn test_each_refusal_declares_the_status_its_proto_says() {
    use crate::Refusal;
    assert_eq!(<v1::DaemonHosting as Refusal>::REFUSAL_STATUS, 9);
    assert_eq!(<v1::SessionNotFound as Refusal>::REFUSAL_STATUS, 5);
    assert_eq!(<v1::ProjectNotFound as Refusal>::REFUSAL_STATUS, 5);
    assert_eq!(<v1::NameInvalid as Refusal>::REFUSAL_STATUS, 3);
    // OQ-10: stale is ABORTED (gRPC 10), declared since angzarr b1445adf.
    assert_eq!(<v1::PlanStale as Refusal>::REFUSAL_STATUS, 10);
}

fn json<T: serde::Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("serializes")
}

// OQ-7: a default is left out, but a yes/no fact with presence prints
// false; a count is a JSON number (OQ-12).
#[test]
fn test_a_fact_with_presence_prints_false_and_a_default_is_left_out() {
    let preview = v1::DeleteBundleResponse {
        bundle: Some(v1::Bundle {
            name: "projects/calm-otter/bundles/demo".to_string(),
            origin: v1::bundle::Origin::Project as i32,
            fragment_count: 2,
            held: None,
            ..v1::Bundle::default()
        }),
        applied: Some(false),
        apply_command: "ctxloom bundle remove demo --yes".to_string(),
        ..v1::DeleteBundleResponse::default()
    };
    assert_eq!(
        json(&preview),
        serde_json::json!({
            "bundle": {
                "name": "projects/calm-otter/bundles/demo",
                "origin": "PROJECT",
                "fragment_count": 2,
            },
            "applied": false,
            "apply_command": "ctxloom bundle remove demo --yes",
        })
    );
    assert_eq!(
        json(&v1::ListBundlesResponse::default()),
        serde_json::json!({"bundles": []}),
        "a list response writes its list, empty"
    );
    // Every other message leaves what is empty out.
    assert_eq!(
        json(&v1::DeleteBundleResponse::default()),
        serde_json::json!({})
    );
}

// OQ-11: a free-form document is the JSON value itself (a Value, owner
// ruling 2026-11-13), so an object's paths keep their shape and what is no
// object is printed as written; OQ-12: a byte size is a decimal string.
#[test]
fn test_a_document_is_the_value_itself_and_bytes_a_decimal_string() {
    use crate::google::protobuf::{value::Kind, ListValue, Struct, Value};
    let word = |text: &str| Value {
        kind: Some(Kind::StringValue(text.to_string())),
    };
    let document = Value {
        kind: Some(Kind::StructValue(Struct {
            fields: [("defaultMode".to_string(), word("acceptEdits"))]
                .into_iter()
                .collect(),
        })),
    };
    let agent = |value: Value| v1::EngineAgent {
        agent: "plain".to_string(),
        permissions: Some(v1::SourcedDocument {
            value: Some(value),
            source: "default".to_string(),
        }),
        ..v1::EngineAgent::default()
    };
    assert_eq!(
        json(&agent(document)),
        serde_json::json!({
            "agent": "plain",
            "permissions": {"value": {"defaultMode": "acceptEdits"}, "source": "default"},
        })
    );
    let listed = Value {
        kind: Some(Kind::ListValue(ListValue {
            values: vec![word("Bash")],
        })),
    };
    assert_eq!(
        json(&agent(listed))["permissions"]["value"],
        serde_json::json!(["Bash"])
    );
    assert_eq!(
        json(&agent(word("plan")))["permissions"]["value"],
        serde_json::json!("plan")
    );
    let exported = v1::ExportSkillResponse {
        bytes: 4096,
        ..v1::ExportSkillResponse::default()
    };
    assert_eq!(json(&exported), serde_json::json!({"bytes": "4096"}));
}

// Review 4: the client's whole environment may hold a credential, so the
// Debug of a variable, of the list and of a `Caller` carrying it names each
// variable and shows no value (the convention of `run_ports::RedactedEnv`).
#[test]
fn test_a_callers_debug_names_its_variables_and_shows_no_value() {
    let var = |name: &str, value: &str| v1::EnvVar {
        name: name.to_string(),
        value: value.to_string(),
    };
    let secret = v1::EnvVar {
        name: "ANTHROPIC_API_KEY".to_string(),
        value: "sk-not-shown".to_string(), // gitleaks:allow
    };
    let caller = v1::Caller {
        cwd: "/work/demo".to_string(),
        env: Some(v1::EnvVars {
            vars: vec![secret.clone(), var("PATH", "/secret/bin")],
        }),
        ..v1::Caller::default()
    };
    for shown in [
        format!("{secret:?}"),
        format!("{:?}", caller.env),
        format!("{caller:?}"),
        format!("{caller:#?}"),
    ] {
        assert!(shown.contains("ANTHROPIC_API_KEY"), "{shown}");
        assert!(!shown.contains("sk-not-shown"), "{shown}");
        assert!(!shown.contains("/secret/bin"), "{shown}");
    }
    assert!(format!("{caller:?}").contains("/work/demo"));
}

// The approval's `agent` (field 17) is dropped: an approval stored or served
// with it still decodes, the rest intact, and the field is no longer carried.
#[test]
fn an_approval_with_the_dropped_agent_field_still_decodes_without_it() {
    use prost::Message;
    let current = v1::Approval {
        name: "projects/p/approvals/a".to_string(),
        timeout_seconds: 30,
        ..v1::Approval::default()
    };
    let mut old = current.encode_to_vec();
    prost::encoding::string::encode(17, &"reviewer".to_string(), &mut old);
    let read = v1::Approval::decode(old.as_slice()).expect("an old approval decodes");
    assert_eq!(read, current);
    assert_eq!(read.encode_to_vec(), current.encode_to_vec());
}

// A daemon RPC the daemon never serves advertises a capability it lacks, so
// the service declares none of these (deleted: nothing served them and
// nothing called them).
const DELETED_RPCS: &[&str] = &["WatchTranscript", "DraftFragmentPremise", "ScaffoldConfig"];

#[test]
fn test_the_service_declares_no_rpc_that_was_deleted_unserved() {
    let set = crate::descriptors().expect("the descriptor set decodes");
    let declared: Vec<String> = set
        .file
        .iter()
        .filter(|file| file.package() == "ctxloom.v1")
        .flat_map(|file| &file.service)
        .filter(|service| service.name() == "Ctxloom")
        .flat_map(|service| &service.method)
        .map(|method| method.name().to_string())
        .collect();
    assert!(declared.len() > 100, "read only {} RPCs", declared.len());
    let still: Vec<&&str> = DELETED_RPCS
        .iter()
        .filter(|name| declared.iter().any(|d| d == **name))
        .collect();
    assert!(still.is_empty(), "these RPCs are still declared: {still:?}");
}

// The held command is the one ctxloom message that carries an `Any`: its
// proto3 JSON (which pbjson generates over the hand `Any` mapping) must read
// back what it wrote, and its protobuf encoding must too.
#[test]
fn test_a_held_command_with_a_request_any_round_trips_through_json_and_the_wire() {
    use prost::Message;
    let command = v1::HeldCommand {
        offer: String::new(),
        stamp: "v0.2.0-abcdef0".to_string(),
        session: "projects/p/sessions/brisk-copper-moth".to_string(),
        key: "msg:one".to_string(),
        held_at: None,
        command: Some(v1::held_command::Command::Request(
            crate::google::protobuf::Any {
                type_url: "type.googleapis.com/ctxloom.v1.SendMessageRequest".to_string(),
                value: vec![9, 8, 7],
            },
        )),
    };
    let text = serde_json::to_string(&command).expect("serializes");
    let read: v1::HeldCommand = serde_json::from_str(&text).expect("reads");
    assert_eq!(read, command, "{text}");
    let wire = v1::HeldCommand::decode(command.encode_to_vec().as_slice()).expect("decodes");
    assert_eq!(wire, command);
}

// The ranges a refusal says it accepts are `family=floor-current` text.
#[test]
fn the_accepted_ranges_are_rendered_as_family_floor_current_text() {
    let ranges = vec![
        v1::PackageRange {
            family: "ctxloom".to_string(),
            floor: 1,
            current: 3,
        },
        v1::PackageRange {
            family: "ctxloom.sessions".to_string(),
            floor: 2,
            current: 2,
        },
    ];
    assert_eq!(accepts_text(&ranges), "ctxloom=1-3,ctxloom.sessions=2-2");
    assert_eq!(accepts_text(&[]), "");
}

// The second package is a client's JSON too: its enum values print by their
// prefixed names, an empty list is `[]`, and it names itself `ctxloom.v2`.
#[test]
fn test_the_second_package_prints_its_prefixed_enum_names_and_names_itself() {
    let row = v2::PullResult {
        reference: "r".into(),
        state: v2::pull_result::State::Installed as i32,
        ..v2::PullResult::default()
    };
    assert_eq!(json(&row)["state"], "STATE_INSTALLED");
    assert_eq!(
        json(&v2::ListRemotesResponse::default())["remotes"],
        serde_json::json!([])
    );
    assert_eq!(
        v2::ListRemotesResponse::FULL_NAME,
        "ctxloom.v2.ListRemotesResponse"
    );
    assert_eq!(
        v1::ListRemotesResponse::FULL_NAME,
        "ctxloom.v1.ListRemotesResponse"
    );
}
