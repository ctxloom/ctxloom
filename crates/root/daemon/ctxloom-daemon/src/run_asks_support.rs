//! Compiled only in tests, through `#[path]`-free `mod` in `lib.rs`: a run that holds asks, as
//! the tests that drive an ask through the core (its alarm, its answer) build one.

use angzarr_embedded::v1::{CommandBook, Cover, ReferenceBook};
use angzarr_embedded::CommandBookExt as _;
use runs::{
    claude_options, fact_book, run_root, AnswerRunAsk, CredentialEvidence, EnqueueRun,
    RecordRunAsked, Requester, RunCommand, RunMode, RUN_DOMAIN,
};

/// The session whose run holds the asks.
pub(crate) const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";

/// The request id of ask `n`.
pub(crate) fn request_id(n: u8) -> String {
    format!("toolu_{n}")
}

/// The run's stream.
pub(crate) fn run_cover() -> Cover {
    Cover {
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(run_root(SESSION, 1)),
        edition: None,
    }
}

/// The command that enqueues the run: an ask is held only by a run that is live.
pub(crate) fn enqueue_book() -> CommandBook {
    let command: RunCommand = EnqueueRun {
        face: None,
        session: SESSION.to_string(),
        incarnation: 1,
        mode: RunMode::Interactive,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: CredentialEvidence {
            file_only: false,
            builtin_variables: Vec::new(),
            accepted_variables: Vec::new(),
            accepted_set: false,
        },
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: None,
        session_runtime: String::new(),
        harp: String::new(),
        owner: None,
        // The fixture's own first run: its incarnation 1 is the one open.
        open_incarnation: Some(1),
        location: None,
    }
    .into();
    CommandBook::command_of(run_cover(), &command)
}

/// Ask `n`, with `timeout_seconds`.
pub(crate) fn asked(n: u8, timeout_seconds: u32) -> RecordRunAsked {
    let session = |id: &str| Requester {
        project_id: "p-1".to_string(),
        session: id.to_string(),
    };
    RecordRunAsked {
        request_id: request_id(n),
        ask_id: format!("ask-tidy-wren{n}"),
        engine: "claude-code".to_string(),
        root: session("root"),
        tool_name: "Bash".to_string(),
        input_excerpt: r#"{"command":"touch hi.txt"}"#.to_string(),
        input_bytes: 26,
        input_sha256: "abc".to_string(),
        timeout_seconds,
        options: claude_options("Bash", r#"{"command":"touch hi.txt"}"#),
        name: format!("projects/amber/approvals/ask-tidy-wren{n}"),
        child_name: "projects/amber/sessions/brisk".to_string(),
        root_name: "projects/amber/sessions/root".to_string(),
        child: session("child"),
    }
}

/// The fact that records ask `n` on the run.
pub(crate) fn ask_book(n: u8, timeout_seconds: u32) -> ReferenceBook {
    fact_book(
        run_cover(),
        &asked(n, timeout_seconds),
        &runs::ask_key("r", &request_id(n)),
    )
}

/// The command that answers ask `n` with `allow-once`.
pub(crate) fn answer_book(n: u8) -> CommandBook {
    let command: RunCommand = AnswerRunAsk {
        request_id: request_id(n),
        option: "allow-once".to_string(),
        message: String::new(),
    }
    .into();
    CommandBook::command_of(run_cover(), &command)
}
