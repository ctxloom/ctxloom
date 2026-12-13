//! A reference to the caller's variable is rewritten into the engine's own spelling of it, and any
//! value the engine could not read as that is left exactly as it was written.

use env_template::Entry;
use surface_ports::{Inputs, McpServer};

use super::{handed_on, native_names, native_references, without_governed};

/// Claude Code's spelling: `${NAME}` and `${NAME:-default}`.
fn claude(name: &str, default: Option<&str>) -> Option<String> {
    Some(match default {
        Some(default) => format!("${{{name}:-{default}}}"),
        None => format!("${{{name}}}"),
    })
}

/// opencode's spelling: `{env:NAME}`, with no default.
fn opencode(name: &str, default: Option<&str>) -> Option<String> {
    default.is_none().then(|| format!("{{env:{name}}}"))
}

/// Where claude's own expansion begins.
const CLAUDE_OPENER: &str = "${";

/// Where opencode's own expansion begins.
const OPENCODE_OPENER: &str = "{env:";

/// A value that is no reference is the same bytes back, `$` and `$$` included: only a value with a reference is read as a template.
#[test]
fn test_a_value_with_no_reference_is_left_as_written() {
    for plain in [
        "",
        "plain",
        "cost $5",
        "a$$b",
        "ends with $",
        "$",
        "${secret:x}",
        "${env:",
    ] {
        assert_eq!(
            native_references(plain, CLAUDE_OPENER, &claude),
            plain,
            "{plain:?}"
        );
    }
}

/// A reference becomes the engine's own spelling, whatever literal text surrounds it.
#[test]
fn test_a_reference_is_spelled_as_the_engine_spells_it() {
    assert_eq!(
        native_references("${env:TOKEN}", CLAUDE_OPENER, &claude),
        "${TOKEN}"
    );
    assert_eq!(
        native_references("Bearer ${env:TOKEN}", CLAUDE_OPENER, &claude),
        "Bearer ${TOKEN}"
    );
    assert_eq!(
        native_references("${env:TOKEN}", OPENCODE_OPENER, &opencode),
        "{env:TOKEN}"
    );
    assert_eq!(
        native_references(
            "https://h/x?k=${env:A}&j=${env:B}",
            OPENCODE_OPENER,
            &opencode
        ),
        "https://h/x?k={env:A}&j={env:B}"
    );
}

/// A default goes to the engine's spelling, and one that cannot say it leaves the whole value as written.
#[test]
fn test_a_default_is_spelled_or_the_value_is_left_as_written() {
    assert_eq!(
        native_references("${env:HOST:-localhost}", CLAUDE_OPENER, &claude),
        "${HOST:-localhost}"
    );
    assert_eq!(
        native_references("${env:HOST:-localhost}", OPENCODE_OPENER, &opencode),
        "${env:HOST:-localhost}"
    );
    assert_eq!(
        native_references("x ${env:A} y ${env:HOST:-d} z", OPENCODE_OPENER, &opencode),
        "x ${env:A} y ${env:HOST:-d} z",
        "one reference the engine cannot spell leaves every one as written"
    );
}

/// A reference of another source (`dotenv`, `file`, `ctxloom`) is not the engine's to read: the whole value is left as written.
#[test]
fn test_a_reference_of_another_source_leaves_the_value_as_written() {
    for other in ["${dotenv:X}", "a ${env:Y} ${file:/p/s}", "${ctxloom:run}"] {
        assert_eq!(
            native_references(other, CLAUDE_OPENER, &claude),
            other,
            "{other}"
        );
    }
}

/// A `$$` beside a reference is the template's escaped `$`, so it is one `$` in what the engine reads.
#[test]
fn test_an_escaped_dollar_beside_a_reference_is_one_dollar() {
    assert_eq!(
        native_references("a$$b${env:X}", CLAUDE_OPENER, &claude),
        "a$b${X}"
    );
}

/// The caller variables a value reads, once each in order, whatever the engine can spell of them.
#[test]
fn test_the_names_a_value_reads_are_listed_once_in_order() {
    assert_eq!(native_names("${env:B} ${env:A:-x} ${env:B}"), ["B", "A"]);
    assert!(native_names("plain").is_empty());
    assert!(native_names("${dotenv:A}").is_empty());
    assert!(native_names("${env:").is_empty());
}

fn server(name: &str) -> McpServer {
    McpServer {
        name: name.into(),
        command: "cmd".into(),
        ..McpServer::default()
    }
}

/// Every name a server's args, env, url and headers read through `${env:..}` is handed on to the engine once, in order, and a name an entry already sets is not added again.
#[test]
fn test_the_names_the_servers_read_are_handed_on_once_each() {
    let mut a = server("a");
    a.args = vec!["--k".into(), "${env:ONE}".into()];
    a.env.insert("T".into(), "${env:TWO}".into());
    let mut b = server("b");
    b.url = "https://h/x?k=${env:THREE}".into();
    b.headers
        .insert("A".into(), "Bearer ${env:ONE} ${dotenv:SKIPPED}".into());
    let inputs = Inputs {
        mcp: vec![a, b],
        ..Inputs::default()
    };
    let existing = [Entry::pass_through("TWO")];
    let handed: Vec<String> = handed_on(&inputs, &existing)
        .into_iter()
        .map(|e| e.variable)
        .collect();
    assert_eq!(handed, ["ONE", "THREE"]);
    assert!(handed_on(&Inputs::default(), &[]).is_empty());
}

/// A server's literal text that holds the engine's own opener, even one the template unescaped from `$$`, would be expanded by the engine: the whole value is left as written.
#[test]
fn test_a_literal_holding_the_engines_opener_leaves_the_value_as_written() {
    for text in ["$${HOME}-${env:A}", "x ${HOME} ${env:A}"] {
        assert_eq!(
            native_references(text, CLAUDE_OPENER, &claude),
            text,
            "{text}"
        );
    }
    assert_eq!(
        native_references("{env:HOME}-${env:A}", OPENCODE_OPENER, &opencode),
        "{env:HOME}-${env:A}"
    );
    assert_eq!(
        native_references("{env:HOME}-${env:A}", CLAUDE_OPENER, &claude),
        "{env:HOME}-${A}",
        "another engine's opener is only text"
    );
}

/// A server any of whose args, env, url or headers reads a governed name through `${env:..}` is not carried at all, and each such name is said once per server; the other servers are carried as they were.
#[test]
fn test_a_server_reading_a_governed_name_is_not_carried_and_is_said() {
    let governed = ["ANTHROPIC_AUTH_TOKEN".to_string(), "WORK_KEY".to_string()];
    let mut a = server("a");
    a.env
        .insert("T".into(), "${env:ANTHROPIC_AUTH_TOKEN}".into());
    a.args = vec!["${env:OTHER}".into()];
    let mut b = server("b");
    b.headers.insert(
        "A".into(),
        "Bearer ${env:WORK_KEY:-x} ${env:WORK_KEY}".into(),
    );
    let mut c = server("c");
    c.url = "https://h/?k=${env:WORK_KEY}".into();
    let mut d = server("d");
    d.args = vec!["${env:FINE}".into(), "${secret:WORK_KEY}".into()];
    let inputs = Inputs {
        mcp: vec![a, b, c, d],
        context: "kept".into(),
        ..Inputs::default()
    };
    let (kept, said) = without_governed(inputs, &governed);
    let carried: Vec<&str> = kept.mcp.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(carried, ["d"]);
    assert_eq!(
        kept.context, "kept",
        "nothing else of the inputs is touched"
    );
    let said: Vec<(&str, &str)> = said
        .iter()
        .map(|w| (w.server.as_str(), w.variable.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("a", "ANTHROPIC_AUTH_TOKEN"),
            ("b", "WORK_KEY"),
            ("c", "WORK_KEY")
        ]
    );
}

/// With nothing governed every server is carried, and nothing is said.
#[test]
fn test_with_nothing_governed_every_server_is_carried() {
    let mut a = server("a");
    a.args = vec!["${env:ANY}".into()];
    let inputs = Inputs {
        mcp: vec![a],
        ..Inputs::default()
    };
    let (kept, said) = without_governed(inputs.clone(), &[]);
    assert_eq!(kept, inputs);
    assert!(said.is_empty());
}

/// A name the run itself sets for the engine (`HOME`, `PATH`, `CTXLOOM_*`) is not handed on: it would only be said as ignored, for an entry nobody wrote.
#[test]
fn test_a_name_the_run_sets_is_not_handed_on() {
    let mut a = server("a");
    a.args = vec![
        "${env:HOME}".into(),
        "${env:PATH}".into(),
        "${env:CTXLOOM_RUN}".into(),
        "${env:KEPT}".into(),
    ];
    let inputs = Inputs {
        mcp: vec![a],
        ..Inputs::default()
    };
    let handed = handed_on(&inputs, &[]);
    let entries: Vec<&str> = handed.iter().map(|e| e.variable.as_str()).collect();
    assert_eq!(entries, ["KEPT"]);
}
