use daemon_proto::v1::{session::State, ListSessionsResponse, Session};
use serde_json::json;

use super::{closed, listed, shown, touched};

fn heavy() -> Session {
    Session {
        name: "projects/p/sessions/amber-quiet-heron".to_string(),
        uid: "uid-1".to_string(),
        title: "A title".to_string(),
        agent: "coder".to_string(),
        engine: "claude-code".to_string(),
        owner: "projects/p/sessions/boss".to_string(),
        state: State::Unknown as i32,
        closed: true,
        project_root: "/root".to_string(),
        output_dir: "/out".to_string(),
        profiles: vec!["default".to_string()],
        tags: vec!["a".to_string(), "b".to_string()],
        children: vec!["projects/p/sessions/kid".to_string()],
        ..Session::default()
    }
}

// A listing row is who, what and where it stands: six fields, no bundle
// lists, profiles, paths or uid.
#[test]
fn test_listed_keeps_only_name_title_state_agent_engine_owner() {
    let all = ListSessionsResponse {
        sessions: vec![heavy()],
        ..ListSessionsResponse::default()
    };
    assert_eq!(
        listed(&all),
        json!({"sessions": [{
            "name": "projects/p/sessions/amber-quiet-heron",
            "title": "A title",
            "state": "UNKNOWN",
            "agent": "coder",
            "engine": "claude-code",
            "owner": "projects/p/sessions/boss"
        }]})
    );
}

// A close is confirmed in a line: name, state and closed, closed even when false.
#[test]
fn test_closed_answers_name_state_and_closed() {
    assert_eq!(
        closed(&heavy()),
        json!({"name": "projects/p/sessions/amber-quiet-heron", "state": "UNKNOWN", "closed": true})
    );
    let open = Session {
        closed: false,
        ..heavy()
    };
    assert_eq!(closed(&open)["closed"], json!(false));
}

// The other writes name the session and its state, and nothing else.
#[test]
fn test_touched_answers_name_and_state_only() {
    assert_eq!(
        touched(&heavy()),
        json!({"name": "projects/p/sessions/amber-quiet-heron", "state": "UNKNOWN"})
    );
}

// session_show is the full record without its tags, unless tags are asked for.
#[test]
fn test_shown_drops_tags_unless_asked() {
    let without = shown(&heavy(), false);
    assert!(without.get("tags").is_none(), "{without}");
    assert_eq!(without["children"], json!(["projects/p/sessions/kid"]));
    assert_eq!(without["project_root"], "/root");
    let with = shown(&heavy(), true);
    assert_eq!(with["tags"], json!(["a", "b"]));
}
