use serde_json::json;

use super::*;

#[test]
fn a_hook_with_args_runs_its_program_with_them_and_one_without_runs_in_a_shell() {
    let payload = json!({});
    let with_args = json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": "/bin/echo", "args": ["hook", "claude-code", "execute", "Stop"]}
    ]}]}});
    let answer = call(&with_args, "Stop", None, &payload);
    assert_eq!(answer.stdout, "hook claude-code execute Stop\n");
    assert_eq!(answer.status, Some(0));
    let shell = json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": "echo one two"}
    ]}]}});
    assert_eq!(call(&shell, "Stop", None, &payload).stdout, "one two\n");
}
