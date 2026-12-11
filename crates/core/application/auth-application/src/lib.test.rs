//! Which credentials are exported, and what is said of each. Ported from Go's
//! `doctor --check credentials` (internal/adapters/cli/auth.go, release/0.7) and
//! auth.feature; the doctor's rules are Go's `ConfiguredCredentialChecks`.

use std::sync::{Arc, Mutex};

use ctxloom_ports::ExportedVars;
use serde_json::json;

use super::*;

/// An environment that exports exactly the names it is given, and records
/// every name asked: the only thing ever asked of it.
struct Env {
    exported: Vec<&'static str>,
    asked: Mutex<Vec<String>>,
}

impl ExportedVars for Env {
    fn is_exported(&self, name: &str) -> bool {
        self.asked.lock().unwrap().push(name.to_string());
        self.exported.contains(&name)
    }
}

/// The engine block that shares the human's own login in place.
fn login() -> String {
    "schema_version: 10\nengines:\n  claude-code:\n    auth: login\n".to_string()
}

/// One layer, written as generation 10 wrote it (the upcaster reads it).
fn layer(text: &str) -> Vec<String> {
    vec![format!("schema_version: 10\n{text}")]
}

/// What the shipped engines' adapters declare.
fn declared() -> library::config::declared::Declared {
    use library::config::declared::{Declared, DeclaredEngine};
    Declared {
        engines: vec![
            DeclaredEngine::new("claude-code", &["subscription", "api-key", "login", "none"]),
            DeclaredEngine::new("opencode", &["provider-keys", "login", "none"]),
            DeclaredEngine::new("mock", &["login", "none"]),
        ],
    }
}

fn auth(exported: &[&'static str]) -> Auth {
    Auth::new(
        Arc::new(Env {
            exported: exported.to_vec(),
            asked: Mutex::new(Vec::new()),
        }),
        declared(),
    )
}

/// An exported claude token is reported present, naming the variable it is read from and never
/// its value.
#[test]
fn an_exported_claude_token_is_reported_present_by_the_variable_it_is_read_from() {
    let rows = auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).status(&[]);
    assert_eq!(rows[0].engine, "claude-code");
    assert_eq!(rows[0].mode, "token");
    assert_eq!(rows[0].present, Some(true));
    assert_eq!(rows[0].vars, ["CLAUDE_CODE_OAUTH_TOKEN"]);
    assert_eq!(rows[0].remedy, "");
}

/// With nothing exported, status says the token is missing and how to mint and export it.
#[test]
fn a_missing_claude_token_is_reported_missing_with_how_to_mint_and_export_it() {
    let rows = auth(&[]).status(&[]);
    assert_eq!(rows[0].engine, "claude-code");
    assert_eq!(rows[0].present, Some(false));
    assert!(rows[0].vars.is_empty());
    assert_eq!(
        rows[0].remedy,
        "run `claude setup-token` and export CLAUDE_CODE_OAUTH_TOKEN (or store it in your secret manager)"
    );
}

/// opencode's keys are optional: one exported is a present row named by that key, and none
/// exported is still a row, saying none is needed because opencode runs keyless.
#[test]
fn opencodes_optional_key_is_a_row_whether_or_not_it_is_exported() {
    let rows = auth(&["CLAUDE_CODE_OAUTH_TOKEN", "OPENAI_API_KEY"]).status(&[]);
    let names: Vec<&str> = rows.iter().map(|r| r.engine.as_str()).collect();
    assert_eq!(names, ["claude-code", "opencode"]);
    assert_eq!(rows[1].present, Some(true));
    assert_eq!(rows[1].vars, ["OPENAI_API_KEY"]);
    for exported in [&[][..], &["CTXLOOM_OPENCODE_API_KEY"]] {
        let rows = auth(exported).status(&[]);
        let row = rows
            .iter()
            .find(|r| r.engine == "opencode")
            .unwrap_or_else(|| panic!("{exported:?}: {rows:?}"));
        assert_eq!(row.mode, "token");
        assert_eq!(row.present, Some(false), "none is exported");
        assert!(row.vars.is_empty() && row.via.is_empty(), "{row:?}");
        assert_eq!(row.remedy, "", "nothing to fix: {row:?}");
        assert_eq!(row.message, KEYLESS_OPENCODE, "{row:?}");
    }
}

/// What is said of opencode with none of its optional keys exported.
const KEYLESS_OPENCODE: &str = "not needed: none of ANTHROPIC_API_KEY, OPENAI_API_KEY is exported, so opencode runs keyless on its free models; export one for a provider's models";

/// A status row serializes with engine, mode and present always, and with vars and remedy only
/// when there are some.
#[test]
fn a_row_serializes_to_gos_shape() {
    let rows = auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).status(&[]);
    assert_eq!(
        serde_json::to_value(&rows[..1]).unwrap(),
        json!([{
            "engine": "claude-code",
            "mode": "token",
            "present": true,
            "vars": ["CLAUDE_CODE_OAUTH_TOKEN"],
            "via": "CLAUDE_CODE_OAUTH_TOKEN",
        }])
    );
    let rows = auth(&[]).status(&[]);
    let doc = serde_json::to_value(&rows).unwrap();
    assert_eq!(doc[0]["present"], false);
    assert!(doc[0].get("vars").is_none());
    assert!(doc[0]["remedy"]
        .as_str()
        .unwrap()
        .contains("claude setup-token"));
}

/// Status asks the environment only whether each credential variable (and its carrier) is
/// exported, never for a value, so no secret can leak.
#[test]
fn only_the_credential_variables_are_asked_about_and_only_whether_they_are_exported() {
    let env = Arc::new(Env {
        exported: vec!["CLAUDE_CODE_OAUTH_TOKEN"],
        asked: Mutex::new(Vec::new()),
    });
    let _ = Auth::new(env.clone(), declared()).status(&[]);
    let mut asked = env.asked.lock().unwrap().clone();
    asked.sort();
    // opencode's built-in source is its provider keys (rulings 69, 79),
    // none exported, so each is asked, then as its carrier.
    assert_eq!(
        asked,
        [
            "ANTHROPIC_API_KEY",
            "CTXLOOM_CHILD_ANTHROPIC_API_KEY",
            "CTXLOOM_CHILD_OPENAI_API_KEY",
            "OPENAI_API_KEY",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ]
        .into_iter()
        .map(String::from)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
    );
}

/// A token that arrives only as its carrier variable counts as present in status, needed and
/// the guide, with via naming the carrier.
#[test]
fn a_token_held_only_as_its_carrier_is_present_and_via_names_the_carrier() {
    let carrier = "CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN";
    let rows = auth(&[carrier]).status(&[]);
    assert_eq!(rows[0].present, Some(true));
    assert_eq!(rows[0].vars, [carrier]);
    assert_eq!(rows[0].via, carrier);
    assert_eq!(rows[0].remedy, "");
    let verdicts = auth(&[carrier]).needed(&["claude-code".to_string()], &[]);
    assert!(verdicts[0].ready);
    assert!(auth(&[carrier]).agent_token_exported(&[]));
}

/// When both a token and its carrier are exported, the token's own name is the one reported.
#[test]
fn the_name_wins_over_its_carrier() {
    let both = [
        "CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ];
    assert_eq!(auth(&both).status(&[])[0].via, "CLAUDE_CODE_OAUTH_TOKEN");
}

/// A configured claude with no token exported is not ready, and the verdict carries the claude
/// setup-token fix.
#[test]
fn a_configured_claude_without_its_token_is_not_ready_and_says_the_fix() {
    let verdicts = auth(&[]).needed(&["claude-code".to_string()], &[]);
    assert_eq!(verdicts.len(), 1);
    let v = &verdicts[0];
    assert_eq!(
        (v.engine.as_str(), v.mode, v.vars.as_slice()),
        (
            "claude-code",
            "token",
            ["CLAUDE_CODE_OAUTH_TOKEN".to_string()].as_slice()
        )
    );
    assert!(!v.ready);
    assert!(v.remedy.contains("claude setup-token"));
}

/// A configured claude with its token exported is ready.
#[test]
fn a_configured_claude_with_its_token_is_ready() {
    let verdicts = auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).needed(&["claude-code".to_string()], &[]);
    assert_eq!(verdicts.len(), 1);
    assert!(verdicts[0].ready);
}

/// opencode without its optional key is ready but keyless, in the words doctor uses, and not a
/// refusal.
#[test]
fn opencode_is_ready_without_its_optional_key() {
    let verdicts = auth(&[]).needed(&["opencode".to_string()], &[]);
    assert_eq!(verdicts.len(), 1);
    assert!(verdicts[0].ready);
    assert_eq!(verdicts[0].engine, "opencode");
    // hand-test 2026-11-10: ready, but on no key, and the verdict says so in
    // the words `doctor --check credentials` uses.
    assert!(verdicts[0].keyless);
    assert_eq!(verdicts[0].message, KEYLESS_OPENCODE);
    let keyed = auth(&["OPENAI_API_KEY"]).needed(&["opencode".to_string()], &[]);
    assert!(keyed[0].ready && !keyed[0].keyless, "{keyed:?}");
    assert_eq!(keyed[0].message, "");
    let claude = auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).needed(&["claude-code".to_string()], &[]);
    assert!(!claude[0].keyless, "{claude:?}");
}

/// A login shared in place reads nothing from the environment, so claude has no row or verdict.
#[test]
fn login_mode_needs_nothing_from_the_environment() {
    assert!(auth(&[])
        .needed(&["claude-code".to_string()], &[login()])
        .is_empty());
    assert!(auth(&[])
        .status(&[login()])
        .iter()
        .all(|r| r.engine != "claude-code"));
}

/// An engine with no credential rule gets no verdict.
#[test]
fn an_engine_with_no_credential_rule_is_not_asked_about() {
    assert!(auth(&[]).needed(&["mock".to_string()], &[]).is_empty());
}

/// An engine listed twice is reported once.
#[test]
fn each_engine_is_reported_once_whatever_its_labels() {
    let engines = ["claude-code".to_string(), "claude-code".to_string()];
    assert_eq!(auth(&[]).needed(&engines, &[]).len(), 1);
}

/// The default credential type is the subscription token: an API key alone is reported missing
/// until use: api-key is set, with no hint.
#[test]
fn the_default_credential_type_is_the_subscription_token_and_nothing_else_is() {
    assert!(auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).agent_token_exported(&[]));
    // owner ruling 2026-12-06: an API-key-only user is reported missing until
    // `use: api-key`, and no hint is given
    assert!(!auth(&["ANTHROPIC_API_KEY"]).agent_token_exported(&[]));
    assert!(!auth(&["ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY"]).agent_token_exported(&[]));
    assert!(!auth(&[]).agent_token_exported(&[]));
}

/// The agent token is judged by the configured source, not the built-in variables, so init's
/// guide asks the right ones.
#[test]
fn a_configured_source_is_what_the_agent_token_is() {
    let acme = layer("engines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {ACME_TOKEN: \"${env:ACME_TOKEN}\"}\n");
    assert!(auth(&["ACME_TOKEN"]).agent_token_exported(&acme));
    assert!(!auth(&["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]).agent_token_exported(&acme));
}

// A configured entry is resolved as a run resolves it: the variable a child is
// given is what its template yields, not what the starter happens to export
// under the variable's own name. A token read from a file, or under another
// name, reaches the child with nothing exported as the credential's name.
const FILE_TOKEN: &str = "engines:\n  claude-code:\n    auth:\n      subscription:\n        env: {CLAUDE_CODE_OAUTH_TOKEN: \"${file:~/.config/secrets/claude-oauth-token}\"}\n";

/// A token the config reads from a file reaches the children even with nothing exported under
/// the credential's name.
#[test]
fn a_token_the_config_reads_from_a_file_is_one_the_children_are_given() {
    let layers = layer(FILE_TOKEN);
    assert!(auth(&[]).agent_token_exported(&layers));
    assert!(auth(&[]).needed(&["claude-code".to_string()], &layers)[0].ready);
    let rows = auth(&[]).status(&layers);
    assert_eq!(rows[0].present, Some(true));
    assert_eq!(rows[0].via, "CLAUDE_CODE_OAUTH_TOKEN");
}

/// A renamed token is judged by the variable its template reads; the credential's own name no
/// longer counts.
#[test]
fn a_token_the_config_renames_is_judged_by_the_variable_it_reads() {
    let renamed = layer("engines:\n  claude-code:\n    auth:\n      subscription:\n        env: {CLAUDE_CODE_OAUTH_TOKEN: \"${env:WORK_TOKEN}\"}\n");
    assert!(auth(&["WORK_TOKEN"]).agent_token_exported(&renamed));
    // a run removes the variable when its reference is unset, whatever the
    // starter exports under the variable's own name
    assert!(!auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).agent_token_exported(&renamed));
}

/// A token read from the project .env is not taken as given, because the project .env is not
/// the starter's environment.
#[test]
fn a_token_the_config_reads_from_the_project_dotenv_is_not_taken_as_given() {
    let dotenv = layer("engines:\n  claude-code:\n    auth:\n      subscription:\n        env: {CLAUDE_CODE_OAUTH_TOKEN: \"${dotenv:TOKEN}\"}\n");
    assert!(!auth(&[]).agent_token_exported(&dotenv));
}

/// An engine that reads no variable (none, login, a mock, or opencode's optional key) leaves
/// nothing to guide, so the token counts as exported.
#[test]
fn an_engine_that_reads_no_variable_has_nothing_to_guide() {
    for text in [
        "engines:\n  claude-code:\n    auth: none\n",
        "engines:\n  claude-code:\n    auth: login\n",
        "agents:\n  a:\n    engine: mock\n",
        // opencode's endpoint key is optional
        "agents:\n  a:\n    engine: opencode\n",
    ] {
        assert!(auth(&[]).agent_token_exported(&layer(text)), "{text}");
    }
}

/// The agent token is exported only when every engine in use is satisfied.
#[test]
fn every_engine_in_use_must_be_satisfied() {
    let two = layer("agents:\n  a:\n    engine: claude-code\n  b:\n    engine: claude-code\nengines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {ACME_TOKEN: \"${env:ACME_TOKEN}\"}\n");
    assert!(auth(&["ACME_TOKEN"]).agent_token_exported(&two));
    assert!(!auth(&[]).agent_token_exported(&two));
}

/// Any one variable of the selected source authenticates, so an API key alone is enough once
/// use: api-key selects it, and is missing otherwise.
#[test]
fn an_api_key_alone_authenticates_claude_once_its_type_is_selected() {
    let selected = layer("engines:\n  claude-code:\n    auth: { use: api-key }\n");
    let rows = auth(&["ANTHROPIC_API_KEY"]).status(&selected);
    assert_eq!(rows[0].engine, "claude-code");
    assert_eq!(rows[0].present, Some(true));
    assert_eq!(rows[0].via, "ANTHROPIC_API_KEY");
    let verdicts = auth(&["ANTHROPIC_API_KEY"]).needed(&["claude-code".to_string()], &selected);
    assert!(verdicts[0].ready);
    // not selected, the key alone is missing
    let rows = auth(&["ANTHROPIC_API_KEY"]).status(&[]);
    assert_eq!(rows[0].present, Some(false));
}

/// A configured source replaces the built-in variables, and the fix names the configured ones.
#[test]
fn a_configured_source_replaces_the_built_in_one_and_the_fix_names_it() {
    let layers =
        layer("engines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {TEAM_TOKEN: \"${env:TEAM_TOKEN}\", OTHER_TOKEN: \"${env:OTHER_TOKEN}\"}\n");
    // the built-in variable no longer counts
    let rows = auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).status(&layers);
    assert_eq!(rows[0].present, Some(false));
    assert_eq!(rows[0].remedy, "export TEAM_TOKEN or OTHER_TOKEN");
    let rows = auth(&["OTHER_TOKEN"]).status(&layers);
    assert_eq!(rows[0].present, Some(true));
    assert_eq!(rows[0].via, "OTHER_TOKEN");
    let verdicts = auth(&[]).needed(&["claude-code".to_string()], &layers);
    assert!(!verdicts[0].ready);
    assert_eq!(verdicts[0].vars, ["TEAM_TOKEN", "OTHER_TOKEN"]);
}

/// auth: none gives claude no status row and no verdict.
#[test]
fn auth_none_and_a_file_alone_need_nothing_from_the_environment_of_a_child() {
    let none = layer("engines:\n  claude-code:\n    auth: none\n");
    assert!(auth(&[])
        .status(&none)
        .iter()
        .all(|r| r.engine != "claude-code"));
    assert!(auth(&[])
        .needed(&["claude-code".to_string()], &none)
        .is_empty());
}

/// A source that is a file alone (owner ruling 53).
fn file_only() -> Vec<String> {
    layer("engines:\n  claude-code:\n    auth:\n      file: /h/.claude/.credentials.json\n")
}

/// `runs-file-only-credential` of claude-code, and its fix, as en-US says them.
const FILE_ONLY_MESSAGE: &str = "a child agent run of claude-code needs a credential in the environment (any one of: CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY), and engines.claude-code.auth names only a file, which serves the primary interactive session alone";
const FILE_ONLY_FIX: &str = "name one of those variables in engines.claude-code.auth.<type>.env and export it (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN); the file keeps serving the primary session";

/// A file-only source has its own row, usable by the primary session and not a child, whatever
/// is exported, with the refusal's words and a fix naming the variables to export.
#[test]
fn a_file_only_source_has_a_row_usable_by_the_primary_not_by_children() {
    for exported in [&[][..], &["CLAUDE_CODE_OAUTH_TOKEN"][..]] {
        let rows: Vec<Row> = auth(exported)
            .status(&file_only())
            .into_iter()
            .filter(|r| r.engine == "claude-code")
            .collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        assert_eq!(row.engine, "claude-code");
        assert_eq!(row.mode, "file");
        // Ruling 65: nothing looks at the file, so the row says nothing of
        // whether it is there.
        assert_eq!(row.present, None);
        assert_eq!(row.usable_by, "primary");
        assert_eq!(row.via, "/h/.claude/.credentials.json");
        assert!(row.vars.is_empty());
        // Ruling 81: in the words a child's run of it is refused with.
        assert_eq!(row.message, FILE_ONLY_MESSAGE);
        assert_eq!(row.remedy, FILE_ONLY_FIX);
    }
    let doc = serde_json::to_value(auth(&[]).status(&file_only())).unwrap();
    assert_eq!(doc[0]["usable_by"], "primary");
    assert!(doc[0].get("present").is_none(), "{doc}");
    assert_eq!(doc[0]["message"], FILE_ONLY_MESSAGE);
    // a token row says nothing of who may use it, and has no message
    let doc = serde_json::to_value(auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).status(&[])).unwrap();
    assert!(doc[0].get("usable_by").is_none());
    assert!(doc[0].get("message").is_none());
}

/// Doctor's verdict for a file-only source is ready for the primary session only; a variable
/// source is not primary-only.
#[test]
fn a_file_only_source_is_a_verdict_for_the_primary_only() {
    let verdicts = auth(&[]).needed(&["claude-code".to_string()], &file_only());
    assert_eq!(verdicts.len(), 1, "{verdicts:?}");
    let v = &verdicts[0];
    assert_eq!(v.mode, "file");
    assert!(v.primary_only);
    assert!(v.ready, "the primary may run on it");
    assert_eq!(v.message, FILE_ONLY_MESSAGE);
    assert_eq!(v.remedy, FILE_ONLY_FIX);
    // a variable source is no primary-only one
    let verdicts = auth(&[]).needed(&["claude-code".to_string()], &[]);
    assert!(!verdicts[0].primary_only);
}

/// auth: token is claude-code's subscription type, so it means the built-in variables.
#[test]
fn token_spelled_out_is_the_built_in_variables() {
    let layers = layer("engines:\n  claude-code:\n    auth: token\n");
    // the frozen table: `token` of claude-code is its `subscription` type
    let rows = auth(&["CLAUDE_CODE_OAUTH_TOKEN"]).status(&layers);
    assert_eq!(rows[0].via, "CLAUDE_CODE_OAUTH_TOKEN");
}

/// A source the schema refuses is the loader's to report: the refused entry is dropped, so
/// exporting the name it carried makes no credential present, the environment is never asked
/// for it, and no row repeats it. The `use: api-key` beside it still stands.
#[test]
fn a_refused_source_is_skipped_and_never_repeated() {
    const REFUSED_NAME: &str = "fixture-NOT-A-REAL-KEY";
    let layers = layer(&format!(
        "engines:\n  claude-code:\n    auth:\n      use: api-key\n      api-key:\n        env: {{{REFUSED_NAME}: \"${{env:{REFUSED_NAME}}}\"}}\n"
    ));
    let env = Arc::new(Env {
        exported: vec![REFUSED_NAME],
        asked: Mutex::new(Vec::new()),
    });
    let rows = Auth::new(env.clone(), declared()).status(&layers);
    let claude = rows.iter().find(|r| r.engine == "claude-code").unwrap();
    assert_eq!(
        claude.present,
        Some(false),
        "the refused name is no credential"
    );
    assert!(
        claude.vars.is_empty() && claude.via.is_empty(),
        "{claude:?}"
    );
    assert!(
        claude.remedy.contains("ANTHROPIC_API_KEY"),
        "the api-key source still names its own variable: {claude:?}"
    );
    assert!(
        !env.asked.lock().unwrap().iter().any(|n| n == REFUSED_NAME),
        "the environment was asked for the refused name"
    );
    assert!(
        !format!("{rows:?}").contains(REFUSED_NAME),
        "the refused source is repeated: {rows:?}"
    );
}

/// A file-only source of an engine with no built-in variables is told to name one, in the
/// refusal's words.
#[test]
fn a_file_only_source_of_an_engine_with_no_builtin_variable_is_told_to_name_one() {
    let file = layer("engines:\n  mock:\n    auth:\n      file: /h/creds\n");
    let verdicts = auth(&[]).needed(&["mock".to_string()], &file);
    assert_eq!(
        verdicts[0].remedy,
        "name one of those variables in engines.mock.auth.<type>.env and export it (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN); the file keeps serving the primary session"
    );
}

/// Any one of opencode's provider keys exported is a present row, named by that key.
#[test]
fn an_opencode_provider_key_is_its_credential_by_name() {
    for key in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"] {
        let rows = auth(&[key]).status(&[]);
        let row = rows
            .iter()
            .find(|r| r.engine == "opencode")
            .unwrap_or_else(|| panic!("{key}: {rows:?}"));
        assert_eq!(row.present, Some(true));
        assert_eq!(row.via, key);
    }
}

/// The agents' engine is `engine`, whose source is a file alone.
fn file_only_in_use(engine: &str) -> Vec<String> {
    layer(&format!(
        "agents:\n  a:\n    engine: {engine}\nengines:\n  {engine}:\n    auth:\n      file: /h/login.json\n"
    ))
}

/// An engine in use whose source is a file alone is warned of in the words a child's run is
/// refused with, naming its built-in variables, whatever is exported.
#[test]
fn an_engine_in_use_on_a_file_alone_is_warned_of_as_its_children_are_refused() {
    for exported in [&[][..], &["CLAUDE_CODE_OAUTH_TOKEN"][..]] {
        let warned = auth(exported).file_only(&file_only_in_use("claude-code"));
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert_eq!(warned[0].code(), "runs-file-only-credential");
        let args: Vec<(String, String)> = warned[0]
            .args()
            .into_iter()
            .map(|(name, arg)| (name.to_string(), format!("{arg:?}")))
            .collect();
        assert_eq!(args.len(), 2);
        assert_eq!(args[0].0, "engine");
        assert!(args[0].1.contains("claude-code"), "{args:?}");
        assert_eq!(args[1].0, "variables");
        assert!(
            args[1]
                .1
                .contains("CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY"),
            "{args:?}"
        );
    }
    let opencode = auth(&[]).file_only(&file_only_in_use("opencode"));
    assert_eq!(opencode.len(), 1, "{opencode:?}");
    assert!(
        format!("{:?}", opencode[0].args()).contains("ANTHROPIC_API_KEY, OPENAI_API_KEY\""),
        "{opencode:?}"
    );
}

/// No file-only warning is given for an engine nobody uses, a variable source, the built-in
/// source, login or none.
#[test]
fn only_an_engine_in_use_on_a_file_alone_is_warned_of() {
    let unused = layer("agents:\n  a:\n    engine: opencode\nengines:\n  claude-code:\n    auth:\n      file: /h/login.json\n");
    assert!(auth(&[]).file_only(&unused).is_empty());
    for source in [
        "auth:\n      use: api-key\n      api-key:\n        env: {TEAM_TOKEN: \"${env:TEAM_TOKEN}\"}",
        "auth: login",
        "auth: none",
        "auth: token",
    ] {
        let text = layer(&format!(
            "agents:\n  a:\n    engine: claude-code\nengines:\n  claude-code:\n    {source}\n"
        ));
        assert!(auth(&[]).file_only(&text).is_empty(), "{source}");
    }
    assert!(auth(&[]).file_only(&[]).is_empty());
}

/// A file-only warning displays exactly as the refusal it stands for: its code and args.
#[test]
fn a_file_only_warning_displays_as_the_refusal_a_childs_run_meets() {
    let warned = auth(&[]).file_only(&file_only_in_use("claude-code"));
    let refusal = runs::RunRejection::FileOnlyCredential {
        engine: "claude-code".to_string(),
        variables: "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY".to_string(),
    };
    assert_eq!(warned[0].to_string(), refusal.to_string());
    assert_eq!(
        warned[0].to_string(),
        r#"runs-file-only-credential engine=claude-code variables="CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY""#
    );
}

/// A warning's fix displays as its own -fix code carrying the warning's args.
#[test]
fn a_fix_displays_as_its_own_code_with_the_warnings_args() {
    let warned = super::file_only("claude-code");
    let fix = FixOf(&warned, "runs-file-only-credential-fix".to_string());
    assert_eq!(
        fix.to_string(),
        r#"runs-file-only-credential-fix engine=claude-code variables="CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY""#
    );
}
