//! One question to the model, which ctxloom asks for itself (a title): the program started once, with no tools, no MCP servers, no
//! permission prompt, no hooks, no guidance and no conversation kept on disk. Used by that run alone; a child or a terminal never
//! gets these words. The request goes in on standard input, never as an argument.

/// The empty settings of a question: nothing in them can name a hook, a tool, a server or a prompt.
const EMPTY_SETTINGS: &str =
    r#"{"hooks":{},"permissions":{"allow":[],"deny":[],"ask":[]},"enabledPlugins":{}}"#;

/// The empty list of MCP servers.
const NO_SERVERS: &str = r#"{"mcpServers":{}}"#;

/// The arguments of the program for one question to `model`: print mode, the answer as a stream of JSON lines (a usage limit is one
/// of them, with its time), no tool of the program's own, no server, no skill or command, no session on disk, and the settings
/// that the program would read from the user, the project and the folder none of.
pub fn question_args(model: &str) -> Vec<String> {
    [
        "-p",
        "--model",
        model,
        "--output-format",
        "stream-json",
        "--verbose",
        "--tools",
        "",
        "--strict-mcp-config",
        "--mcp-config",
        NO_SERVERS,
        "--settings",
        EMPTY_SETTINGS,
        "--setting-sources",
        "",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--permission-mode",
        "default",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

#[cfg(test)]
#[path = "question.test.rs"]
mod tests;
