//! The `session` commands against a fake of the application: what each
//! flag asks for, and what each answer looks like in json and in text.
//! Ported from Go's `session_row_test.go`, `session_query_test.go`,
//! `session_state_test.go` and session.feature (release/0.7); the rows are
//! D16's.

use clap::{Args, Command, FromArgMatches};
use cli_support::Exit;
use presentation::Format;
use serde_json::{json, Value};
use sessions_application::Refusal;

use daemon_proto::v1;

use crate::Session;

// 2026-07-17T12:00:00Z.
const STARTED: i64 = 1_784_289_600;

fn ts(seconds: i64) -> sessions_application::Timestamp {
    sessions_application::Timestamp { seconds, nanos: 0 }
}

/// What the fake answers with.
#[derive(Default)]
struct Fake {
    transcript: Vec<v1::LogEntry>,
}

/// The parsed `session ...` of `words`.
fn parsed(words: &[&str]) -> Session {
    let command = Session::augment_args(Command::new("session")).no_binary_name(true);
    let matches = command
        .try_get_matches_from(words.iter().map(|w| w.to_string()))
        .unwrap_or_else(|e| panic!("{e}"));
    Session::from_arg_matches(&matches).unwrap()
}

struct Ran {
    out: String,
    /// Every note said, under any format.
    notes: Vec<presentation::line::Line>,
    result: Result<crate::Done, crate::Failure>,
}

fn json_of(ran: &Ran) -> Value {
    assert!(
        ran.result.is_ok(),
        "{:?}",
        ran.result
            .as_ref()
            .err()
            .map(|f| f.failure.cause.code().to_string())
    );
    let document: Value =
        serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{e}: {:?}", ran.out));
    document["value"].clone()
}

/// The value of the one document `ran` printed, for a command that failed
/// after printing it.
fn json_of_failed(ran: &Ran) -> Value {
    let document: Value =
        serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{e}: {:?}", ran.out));
    document["value"].clone()
}

// -------------------------------------------------- list, search, show

/// The daemon's client as a test sets it: the sessions it answers, and what
/// it was asked.
#[derive(Default)]
struct Reads {
    sessions: Vec<v1::Session>,
    /// `list all state`, `search words all state`, `get harp`.
    asked: std::cell::RefCell<Vec<String>>,
    /// Answer every call with this, instead.
    refuse: Option<daemon_api_client::CallError>,
    /// The transcript's entries `get_transcript` answers.
    transcript: Vec<v1::LogEntry>,
    /// The `detail` each `get_session` was asked with.
    details: std::cell::RefCell<Vec<bool>>,
    /// The scratch worktrees `worktrees` answers.
    worktrees: Vec<v1::ScratchWorktree>,
}

impl daemon_api_client::SessionReads for Reads {
    async fn list_transcripts(
        &self,
        all: bool,
    ) -> Result<v1::ListSessionsResponse, daemon_api_client::CallError> {
        self.asked.borrow_mut().push(format!("transcripts {all}"));
        if let Some(refused) = &self.refuse {
            return Err(refused.clone());
        }
        Ok(v1::ListSessionsResponse {
            sessions: self.sessions.clone(),
            ..v1::ListSessionsResponse::default()
        })
    }

    async fn list_sessions(
        &self,
        all: bool,
        state: v1::session::State,
        oneshots: bool,
        ended: bool,
    ) -> Result<v1::ListSessionsResponse, daemon_api_client::CallError> {
        self.asked.borrow_mut().push(format!(
            "list {all} {} {oneshots} {ended}",
            state.as_str_name()
        ));
        if let Some(refused) = &self.refuse {
            return Err(refused.clone());
        }
        Ok(v1::ListSessionsResponse {
            sessions: self.sessions.clone(),
            ..v1::ListSessionsResponse::default()
        })
    }

    async fn search_sessions(
        &self,
        words: Vec<String>,
        all: bool,
        state: v1::session::State,
        oneshots: bool,
        ended: bool,
    ) -> Result<v1::ListSessionsResponse, daemon_api_client::CallError> {
        self.asked.borrow_mut().push(format!(
            "search {} {all} {} {oneshots} {ended}",
            words.join(" "),
            state.as_str_name()
        ));
        Ok(v1::ListSessionsResponse {
            sessions: self.sessions.clone(),
            ..v1::ListSessionsResponse::default()
        })
    }

    async fn get_session(
        &self,
        harp: &str,
        detail: bool,
    ) -> Result<v1::Session, daemon_api_client::CallError> {
        self.asked.borrow_mut().push(format!("get {harp}"));
        self.details.borrow_mut().push(detail);
        if let Some(refused) = &self.refuse {
            return Err(refused.clone());
        }
        self.sessions
            .first()
            .cloned()
            .ok_or(daemon_api_client::CallError::Call(
                daemon_ports_like_unreachable(),
            ))
    }

    async fn worktrees(
        &self,
        session: Option<&str>,
    ) -> Result<v1::ListWorktreesResponse, daemon_api_client::CallError> {
        self.asked
            .borrow_mut()
            .push(format!("worktrees {}", session.unwrap_or("-")));
        if let Some(refused) = &self.refuse {
            return Err(refused.clone());
        }
        Ok(v1::ListWorktreesResponse {
            worktrees: self.worktrees.clone(),
            ..v1::ListWorktreesResponse::default()
        })
    }

    async fn get_transcript(
        &self,
        harp: &str,
    ) -> Result<v1::Transcript, daemon_api_client::CallError> {
        self.asked.borrow_mut().push(format!("transcript {harp}"));
        if let Some(refused) = &self.refuse {
            return Err(refused.clone());
        }
        Ok(v1::Transcript {
            name: format!("projects/calm-otter/sessions/{harp}/transcript"),
            entries: self.transcript.clone(),
        })
    }
}

/// `words` (a `transcript show`) read from the daemon, which answers the
/// fake's transcript, its entries as the daemon keeps them.
fn shown(fake: &Fake, format: Format, words: &[&str]) -> Ran {
    let reads = Reads {
        transcript: fake.transcript.clone(),
        ..Reads::default()
    };
    let ran = read_go(&reads, format, words);
    assert_eq!(
        *reads.asked.borrow(),
        vec![format!("transcript {}", words[2])],
        "the daemon was asked for it"
    );
    ran
}

/// A call that came to nothing (no daemon answered).
fn daemon_ports_like_unreachable() -> daemon_api_client::Called {
    daemon_api_client::Called::Unreachable {
        detail: "gone".to_string(),
    }
}

fn read_go(reads: &Reads, format: Format, words: &[&str]) -> Ran {
    let session = parsed(words);
    assert!(crate::is_read(&session), "{words:?} is a read");
    let mut out = Vec::new();
    // A transcript is a stream: one document a line.
    let speaker = if words.starts_with(&["transcript", "show"]) {
        crate::streaming_speaker(format)
    } else {
        crate::speaker(format)
    };
    let result = crate::read(&session, reads, &speaker, &mut out);
    Ran {
        out: String::from_utf8(out).unwrap(),
        notes: speaker.said(),
        result,
    }
}

/// The session `harp` of the project `calm-otter`, as the daemon answers it.
fn session(harp: &str, state: v1::session::State) -> v1::Session {
    v1::Session {
        name: format!("projects/calm-otter/sessions/{harp}"),
        uid: "01010101-0101-0101-0101-010101010101".to_string(),
        state: state as i32,
        engine: "claude-code".to_string(),
        summary: format!("Seeded prompt for {harp}."),
        start_time: Some(ts(STARTED).into()),
        project_root: "/work/proj".to_string(),
        ..v1::Session::default()
    }
}

/// A listing in JSON is the daemon's answer as its proto3 JSON, with default fields left out.
#[test]
fn a_listing_in_json_is_the_daemons_answer() {
    let reads = Reads {
        sessions: vec![session("amber-swift-owl", v1::session::State::Ended)],
        ..Reads::default()
    };
    let doc = json_of(&read_go(&reads, Format::Json, &["list"]));
    assert_eq!(
        doc,
        json!({"sessions": [{
            "name": "projects/calm-otter/sessions/amber-swift-owl",
            "uid": "01010101-0101-0101-0101-010101010101",
            "state": "STATE_ENDED",
            "engine": "claude-code",
            "summary": "Seeded prompt for amber-swift-owl.",
            "start_time": "2026-07-17T12:00:00Z",
            "project_root": "/work/proj",
        }]})
    );
}

/// The text table has a STATE column; a live row leaves END blank while an ended row shows its end time and kept mark.
#[test]
fn the_text_table_has_a_state_column_and_a_blank_end_while_live() {
    let live = session("amber-swift-owl", v1::session::State::Live);
    let mut ended = session("brisk-copper-moth", v1::session::State::Ended);
    ended.end_time = Some(ts(STARTED + 3600).into());
    ended.kept = true;
    let reads = Reads {
        sessions: vec![live, ended],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["list", "--all"]);
    assert!(ran.result.is_ok());
    let lines: Vec<&str> = ran.out.lines().collect();
    for header in ["HARP", "SUMMARY", "STATE", "START", "END"] {
        assert!(lines[0].contains(header), "{header} in {:?}", lines[0]);
    }
    let live_line = lines
        .iter()
        .find(|l| l.contains("amber-swift-owl"))
        .unwrap();
    let ended_line = lines
        .iter()
        .find(|l| l.contains("brisk-copper-moth"))
        .unwrap();
    assert!(
        live_line.contains("live") && !live_line.contains("13:00:00"),
        "{live_line}"
    );
    assert!(
        ended_line.contains("ended") && ended_line.contains("2026-07-17 13:00:00"),
        "{ended_line}"
    );
    assert!(ended_line.contains("kept (transcript kept at any age)"));
    assert!(live_line.contains("2026-07-17 12:00:00"));
    assert!(live_line.contains("Seeded prompt for amber-swift-owl."));
}

/// A title the user set is the row's summary, ahead of the first prompt.
#[test]
fn a_set_title_is_the_rows_summary() {
    let mut titled = session("amber-swift-owl", v1::session::State::Ended);
    titled.title = "the auth refactor".to_string();
    let mut bare = session("brisk-copper-moth", v1::session::State::Ended);
    bare.summary = String::new();
    let reads = Reads {
        sessions: vec![titled, bare],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["list"]);
    assert!(ran.out.contains("the auth refactor"), "{}", ran.out);
    assert!(!ran.out.contains("Seeded prompt for amber"), "{}", ran.out);
    assert!(ran.out.contains("(no summary)"), "{}", ran.out);
}

/// An empty listing is an empty message in JSON and the `(no sessions)` placeholder in text.
#[test]
fn an_empty_listing_is_an_empty_message_or_the_placeholder() {
    let reads = Reads::default();
    let ran = read_go(&reads, Format::Json, &["list"]);
    assert_eq!(json_of(&ran), json!({"sessions": []}));
    let ran = read_go(&reads, Format::Text, &["list"]);
    assert_eq!(ran.out, "(no sessions)\n");
}

/// A bare `session` runs its default verb, a listing.
#[test]
fn a_bare_session_lists() {
    let reads = Reads {
        sessions: vec![session("amber-swift-owl", v1::session::State::Ended)],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Json, &[]);
    assert_eq!(
        json_of(&ran)["sessions"][0]["name"],
        "projects/calm-otter/sessions/amber-swift-owl"
    );
    assert_eq!(
        *reads.asked.borrow(),
        ["list false STATE_UNSPECIFIED false false"]
    );
}

/// `--all`, `--state` and `--oneshots` reach the daemon's list request as given, and an unknown state word is passed as UNKNOWN.
#[test]
fn all_and_state_reach_the_daemon() {
    let reads = Reads::default();
    read_go(&reads, Format::Json, &["list", "--all", "--state", "ended"]);
    read_go(&reads, Format::Json, &["list", "--state", "live"]);
    read_go(&reads, Format::Json, &["list", "--state", "unknown"]);
    read_go(&reads, Format::Json, &["list", "--oneshots"]);
    assert_eq!(
        *reads.asked.borrow(),
        [
            "list true ENDED false false",
            "list false LIVE false false",
            "list false UNKNOWN false false",
            "list false STATE_UNSPECIFIED true false"
        ]
    );
}

/// One rule across list, search and top: the ended sessions are left out
/// unless `--ended` asks for them; the flag is independent of `--oneshots`.
#[test]
fn a_list_asks_for_the_ended_sessions_only_with_the_flag() {
    let reads = Reads::default();
    read_go(&reads, Format::Json, &["list", "--ended"]);
    read_go(&reads, Format::Json, &["list", "--ended", "--oneshots"]);
    assert_eq!(
        *reads.asked.borrow(),
        [
            "list false STATE_UNSPECIFIED false true",
            "list false STATE_UNSPECIFIED true true"
        ]
    );
}

/// A search leaves out ended sessions unless `--ended` asks for them.
#[test]
fn a_search_asks_for_the_ended_sessions_only_with_the_flag() {
    let reads = Reads::default();
    read_go(&reads, Format::Json, &["list", "x", "--ended"]);
    assert_eq!(
        *reads.asked.borrow(),
        ["search x false STATE_UNSPECIFIED false true"]
    );
}

/// `--state` refuses a word that is not a state, for list and search alike, naming the valid states and asking the daemon nothing.
#[test]
fn a_state_that_is_not_one_is_refused_naming_the_states() {
    let reads = Reads::default();
    for words in [
        &["list", "--state", "running"][..],
        &["list", "x", "--state", "running"],
    ] {
        let ran = read_go(&reads, Format::Json, words);
        let failure = ran.result.unwrap_err();
        assert_eq!(failure.failure.exit, Exit::REFUSED);
        assert_eq!(failure.failure.cause.code(), "session-cli-bad-state");
        let states = failure
            .failure
            .cause
            .args()
            .into_iter()
            .find(|(n, _)| *n == "states")
            .map(|(_, a)| format!("{a:?}"))
            .unwrap();
        assert!(states.contains("live, ended, unknown"), "{states}");
    }
    assert!(
        reads.asked.borrow().is_empty(),
        "refused before it asked anything"
    );
}

/// A search sends its words, `--all` and `--state` to the daemon.
#[test]
fn a_search_carries_its_words_and_scope() {
    let reads = Reads {
        sessions: vec![session("amber-swift-owl", v1::session::State::Ended)],
        ..Reads::default()
    };
    let ran = read_go(
        &reads,
        Format::Json,
        &["list", "lockfile", "migration", "--all", "--state", "live"],
    );
    assert_eq!(
        json_of(&ran)["sessions"][0]["name"],
        "projects/calm-otter/sessions/amber-swift-owl"
    );
    assert_eq!(
        *reads.asked.borrow(),
        ["search lockfile migration true LIVE false false"]
    );
}

/// One rule across list, top and search: the internal one-shots are left out
/// unless `--oneshots` asks for them.
#[test]
fn a_search_asks_for_the_internal_oneshots_only_with_the_flag() {
    let reads = Reads::default();
    read_go(&reads, Format::Json, &["list", "x"]);
    read_go(&reads, Format::Json, &["list", "x", "--oneshots"]);
    assert_eq!(
        *reads.asked.borrow(),
        [
            "search x false STATE_UNSPECIFIED false false",
            "search x false STATE_UNSPECIFIED true false"
        ]
    );
}

/// A query that matches nothing says so in text and gives an empty list in JSON, rather than printing nothing.
#[test]
fn a_search_that_matches_nothing_says_so() {
    let reads = Reads::default();
    let ran = read_go(
        &reads,
        Format::Text,
        &["list", "J001200-MATCHES-ABSOLUTELY-NOTHING"],
    );
    assert!(ran.result.is_ok());
    assert_eq!(ran.out.trim(), "(no sessions)");
    let ran = read_go(&reads, Format::Json, &["list", "nothing"]);
    assert_eq!(json_of(&ran), json!({"sessions": []}));
}

/// `show` prints the record one fact per line in text.
#[test]
fn show_prints_the_record_one_fact_per_line() {
    let mut s = session("amber-swift-owl", v1::session::State::Ended);
    s.native_session = "native-1".to_string();
    s.end_time = Some(ts(STARTED + 3600).into());
    s.kept = true;
    let reads = Reads {
        sessions: vec![s],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["show", "amber-swift-owl"]);
    assert!(ran.result.is_ok());
    assert_eq!(
        ran.out,
        "amber-swift-owl\n\
         Seeded prompt for amber-swift-owl.\n\
         \n\
         state:    ended\n\
         engine:   claude-code\n\
         native:   native-1\n\
         project:  /work/proj\n\
         started:  2026-07-17 12:00:00\n\
         ended:    2026-07-17 13:00:00\n\
         kept:     its transcript is kept at any age (`ctxloom session keep --undo` releases it)\n"
    );
    assert_eq!(*reads.asked.borrow(), ["get amber-swift-owl"]);
}

/// `show` leaves out facts that are absent instead of printing them blank, and names a session with no summary.
#[test]
fn show_leaves_out_what_is_absent_and_names_a_session_with_no_title() {
    let mut s = session("amber-swift-owl", v1::session::State::Live);
    s.summary = String::new();
    let reads = Reads {
        sessions: vec![s],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["show", "amber-swift-owl"]);
    assert!(ran.out.contains("(no summary)"), "{}", ran.out);
    for absent in [
        "native:",
        "ended:",
        "kept:",
        "owner:",
        "closed:",
        "children:",
        "pending:",
    ] {
        assert!(!ran.out.contains(absent), "{absent} in {}", ran.out);
    }
}

/// `show` in JSON is the session as its proto3 JSON, with default fields left out.
#[test]
fn show_in_json_is_the_session() {
    let mut s = session("amber-swift-owl", v1::session::State::Ended);
    s.title = "the auth refactor".to_string();
    let reads = Reads {
        sessions: vec![s],
        ..Reads::default()
    };
    let doc = json_of(&read_go(&reads, Format::Json, &["show", "amber-swift-owl"]));
    let doc = doc["session"].clone();
    assert_eq!(doc["name"], "projects/calm-otter/sessions/amber-swift-owl");
    assert_eq!(doc["state"], "STATE_ENDED");
    assert_eq!(doc["title"], "the auth refactor");
    assert!(doc.get("end_time").is_none(), "{doc}");
}

/// `show` in text lists the owner, the close, the children and the pending messages as the daemon answered them.
#[test]
fn show_in_text_names_the_owner_the_close_the_children_and_the_pending() {
    let mut s = session("brisk-copper-moth", v1::session::State::Live);
    s.owner = "projects/calm-otter/sessions/amber-quiet-heron".to_string();
    s.closed = true;
    s.children = vec!["projects/calm-otter/sessions/calm-dusty-wren".to_string()];
    s.pending = vec![
        v1::PendingMessage {
            message_id: "m1".to_string(),
            delivery: "wake".to_string(),
            text: "when you are next on\nmore".to_string(),
            sender: String::new(),
            in_reply_to: None,
        },
        v1::PendingMessage {
            message_id: "m2".to_string(),
            delivery: "wake".to_string(),
            text: "now".to_string(),
            sender: String::new(),
            in_reply_to: None,
        },
    ];
    let reads = Reads {
        sessions: vec![s],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["show", "brisk-copper-moth"]);
    for line in [
        "owner:    projects/calm-otter/sessions/amber-quiet-heron",
        "closed:   yes",
        "children: 1 held",
        "  projects/calm-otter/sessions/calm-dusty-wren",
        "pending:  2 messages not fed to a run yet",
        "  m1 (wake): when you are next on",
        "  m2 (wake): now",
    ] {
        assert!(ran.out.contains(line), "{line:?} in {}", ran.out);
    }
    assert!(!ran.out.contains("more"), "{}", ran.out);
}

/// `show` says what the session's latest run was launched with, and how its last turn failed in the notice's own words.
#[test]
fn show_in_text_names_what_its_run_was_given_and_how_its_last_turn_failed() {
    let mut s = session("brisk-copper-moth", v1::session::State::Live);
    s.grant = Some(v1::SessionGrant {
        mcp_servers: vec!["ctxloom".to_string(), "review-tools".to_string()],
        permissions: r#"{"defaultMode":"plan"}"#.to_string(),
        withheld_servers: vec![v1::SessionWithheldServer {
            server: "docs".to_string(),
            variable: "ANTHROPIC_AUTH_TOKEN".to_string(),
        }],
    });
    s.last_failure = Some(v1::SessionFailure {
        kind: "rate-limited".to_string(),
        detail: "429".to_string(),
        notice: Some(v1::Notice {
            code: "daemon-api-turn-rate-limited".to_string(),
            args: Vec::new(),
            text: "its last turn ran into its rate limit".to_string(),
        }),
    });
    let reads = Reads {
        sessions: vec![s],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["show", "brisk-copper-moth"]);
    for line in [
        "granted:  MCP servers ctxloom, review-tools",
        r#"          permissions {"defaultMode":"plan"}"#,
        "          not carried: docs (it reads ANTHROPIC_AUTH_TOKEN)",
        "failed:   rate-limited: its last turn ran into its rate limit",
        "          429",
    ] {
        assert!(ran.out.contains(line), "{line:?} in {}", ran.out);
    }
    // A session whose run journaled no grant, and no failure, says neither.
    let plain = Reads {
        sessions: vec![session("calm-dusty-wren", v1::session::State::Live)],
        ..Reads::default()
    };
    let ran = read_go(&plain, Format::Text, &["show", "calm-dusty-wren"]);
    assert!(!ran.out.contains("granted:"), "{}", ran.out);
    assert!(!ran.out.contains("failed:"), "{}", ran.out);
}

/// A cut turn is one line in `show`; its engine's words only on `--verbose`,
/// which asks the daemon for the detail.
#[test]
fn show_says_a_cut_turn_in_one_line_and_its_words_only_on_verbose() {
    let mut s = session("brisk-copper-moth", v1::session::State::Live);
    s.last_interruption = Some(v1::SessionInterruption {
        by: "the user".to_string(),
        cause: "interrupted".to_string(),
        output: String::new(),
    });
    let plain = Reads {
        sessions: vec![s.clone()],
        ..Reads::default()
    };
    let ran = read_go(&plain, Format::Text, &["show", "brisk-copper-moth"]);
    assert!(
        ran.out
            .contains("cut:      its last turn was interrupted: by the user"),
        "{}",
        ran.out
    );
    assert_eq!(*plain.details.borrow(), [false], "no detail asked");
    // With `--verbose` the daemon is asked for the detail, and says it.
    s.last_interruption.as_mut().unwrap().output = "STOP what you are doing".to_string();
    let verbose = Reads {
        sessions: vec![s],
        ..Reads::default()
    };
    let ran = read_go(
        &verbose,
        Format::Text,
        &["show", "brisk-copper-moth", "--verbose"],
    );
    assert_eq!(*verbose.details.borrow(), [true]);
    assert!(ran.out.contains("STOP what you are doing"), "{}", ran.out);
}

/// A session whose titler could not be hosted says why, once, in `show`.
#[test]
fn show_in_text_says_why_its_title_was_not_generated() {
    let mut s = session("brisk-copper-moth", v1::session::State::Live);
    s.title_failure = "run-credential-refused".to_string();
    let reads = Reads {
        sessions: vec![s],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["show", "brisk-copper-moth"]);
    assert!(
        ran.out
            .contains("title:    not generated: run-credential-refused"),
        "{}",
        ran.out
    );
    let plain = Reads {
        sessions: vec![session("calm-dusty-wren", v1::session::State::Live)],
        ..Reads::default()
    };
    let ran = read_go(&plain, Format::Text, &["show", "calm-dusty-wren"]);
    assert!(!ran.out.contains("not generated"), "{}", ran.out);
}

/// A call that came to nothing is the command's failure, with its exit.
#[test]
fn a_failed_call_is_the_commands_failure_with_its_exit_code() {
    let reads = Reads {
        refuse: Some(daemon_api_client::CallError::Unreached(
            daemon_api_client::Unreached::NotStarted {
                log: "~/.ctxloom/daemon/daemon.log".to_string(),
            },
        )),
        ..Reads::default()
    };
    for words in [&["show", "no-such-harp"][..], &["list"]] {
        let failure = read_go(&reads, Format::Json, words).result.unwrap_err();
        assert_eq!(failure.failure.cause.code(), "daemon-ports-not-started");
        assert_eq!(failure.failure.exit, Exit::FAILED);
    }
}

/// `session import` is not a verb.
#[test]
fn session_import_is_not_a_verb() {
    let command = Session::augment_args(Command::new("session")).no_binary_name(true);
    let refused = command
        .try_get_matches_from(["import".to_string()])
        .expect_err("`import` must not parse as a session verb");
    assert_eq!(refused.kind(), clap::error::ErrorKind::InvalidSubcommand);
}

/// Only list, search, show and `transcript show` are the daemon's reads, so a session read reaches the daemon and its flush runs first.
#[test]
fn only_list_search_show_and_transcript_show_are_the_daemons_reads() {
    for words in [&["keep", "a"][..], &["title", "a", "b"]] {
        assert!(!crate::is_read(&parsed(words)), "{words:?}");
    }
    for words in [
        &["list"][..],
        &["show", "a"],
        &["transcript", "show", "a"],
        &["transcript"],
        &["transcript", "list"],
    ] {
        assert!(crate::is_read(&parsed(words)), "{words:?}");
    }
}

/// A transcript the daemon refuses (none recorded, no such session) fails the
/// read and writes nothing to stdout.
#[test]
fn a_transcript_the_daemon_refuses_writes_nothing() {
    let reads = Reads {
        refuse: Some(daemon_api_client::CallError::Call(
            daemon_ports_like_unreachable(),
        )),
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Json, &["transcript", "show", "h"]);
    assert!(ran.result.is_err());
    assert_eq!(ran.out, "");
}

// ------------------------------------------------------------------------ keep

/// `keep` and `keep --undo` each send one keep command to the daemon as the user and say where the mark stands.
#[test]
fn keep_and_undo_say_where_the_mark_stands() {
    let writes = Writes::default();
    let ran = child_go(&writes, Format::Json, &["keep", "amber-swift-owl"]);
    assert_eq!(
        json_of(&ran)["session"]["name"],
        "projects/calm-otter/sessions/amber-swift-owl"
    );
    let ran = child_go(&writes, Format::Text, &["keep", "amber-swift-owl"]);
    assert_eq!(
        ran.out,
        "amber-swift-owl is marked keep: its transcript is kept at any age\n"
    );
    let ran = child_go(
        &writes,
        Format::Text,
        &["keep", "amber-swift-owl", "--undo"],
    );
    assert_eq!(
        ran.out,
        "amber-swift-owl is no longer marked keep: its transcript is reclaimable once session_transcript_retention has passed since it ended\n"
    );
    assert_eq!(
        *writes.asked.lock().unwrap(),
        [
            "keep amber-swift-owl true",
            "keep amber-swift-owl true",
            "keep amber-swift-owl false"
        ]
    );
}

// ---------------------------------------------------------------------- rename

/// `session title <harp> <title>` sends the title to the daemon and says so; the harp itself never changes.
#[test]
fn rename_sets_the_title_and_says_so() {
    let writes = Writes::default();
    let ran = child_go(
        &writes,
        Format::Json,
        &["title", "amber-swift-owl", "the auth refactor"],
    );
    assert_eq!(
        json_of(&ran)["session"]["name"],
        "projects/calm-otter/sessions/amber-swift-owl"
    );
    let ran = child_go(
        &writes,
        Format::Text,
        &["title", "amber-swift-owl", "the auth refactor"],
    );
    assert_eq!(ran.out, "amber-swift-owl: titled \"the auth refactor\"\n");
    assert_eq!(
        *writes.asked.lock().unwrap(),
        [
            "title amber-swift-owl \"the auth refactor\"",
            "title amber-swift-owl \"the auth refactor\""
        ]
    );
}

/// A name `session list` prints is a name `keep` and `rename` take back
/// (AIP-122): the writer resolves it as it resolves a harp, and the text says
/// the session's harp either way, so the two forms answer alike.
#[test]
fn keep_and_rename_answer_a_full_name_as_they_answer_its_harp() {
    const FULL: &str = "projects/calm-otter/sessions/amber-swift-owl";
    let format = Format::Text;
    let writes = Writes::default();
    let short = child_go(&writes, format, &["keep", "amber-swift-owl"]);
    let full = child_go(&writes, format, &["keep", FULL]);
    assert!(short.result.is_ok() && full.result.is_ok());
    assert_eq!(short.out, full.out);
    let short = child_go(&writes, format, &["title", "amber-swift-owl", "a title"]);
    let full = child_go(&writes, format, &["title", FULL, "a title"]);
    assert!(short.result.is_ok() && full.result.is_ok());
    assert_eq!(short.out, full.out);
}

/// A full name `session list` prints is a name `retitle` takes back, and it
/// answers with the harp as it answers a harp.
#[test]
fn retitle_answers_a_full_name_as_it_answers_its_harp() {
    const FULL: &str = "projects/calm-otter/sessions/amber-swift-owl";
    let writes = Writes::default();
    let short = child_go(&writes, Format::Text, &["title", "amber-swift-owl"]);
    let full = child_go(&writes, Format::Text, &["title", FULL]);
    assert!(short.result.is_ok() && full.result.is_ok());
    assert_eq!(short.out, full.out);
}

/// `session title <harp>` is the shared client's `retitle`, nothing more.
#[test]
fn retitle_asks_the_shared_client_and_says_so() {
    let writes = Writes::default();
    let ran = child_go(&writes, Format::Text, &["title", "amber-swift-owl"]);
    assert_eq!(
        ran.out,
        "amber-swift-owl: retitle requested; the titler's answer replaces its title\n"
    );
    let ran = child_go(&writes, Format::Json, &["title", "amber-swift-owl"]);
    assert_eq!(
        json_of(&ran)["session"]["name"],
        "projects/calm-otter/sessions/amber-swift-owl"
    );
    assert_eq!(
        *writes.asked.lock().unwrap(),
        ["retitle amber-swift-owl", "retitle amber-swift-owl"]
    );
}

/// `session edit` no longer exists, since a harp is permanent and a title is set with `session title`.
#[test]
fn the_harp_changing_edit_is_gone() {
    assert!(Session::augment_args(Command::new("session"))
        .try_get_matches_from(["session", "edit", "amber-swift-owl", "--name", "x"])
        .is_err());
}

// ---------------------------------------------------------------------- remove
// `session remove` and `session sweep` are the daemon's (owner,
// 2026-11-12): the command asks its client, and renders what it answered.

/// What the daemon answers a destroy with, and what it was asked.
#[derive(Default)]
struct Daemon {
    removed: Option<daemon_api_client::Removed>,
    swept: Option<v1::SweepSessionsResponse>,
    /// Each delete asked: harp, yes, even_if_live.
    deletes: std::cell::RefCell<Vec<(String, bool, bool)>>,
    /// Each sweep asked: all, older_than, yes.
    sweeps: std::cell::RefCell<Vec<(bool, Option<String>, bool)>>,
    /// This process's holds, by session resource name (s4-Q14, H4).
    held: std::collections::BTreeMap<String, reclaim_application::HeldOf>,
    /// The holds' reads and discards fail.
    holds_fail: bool,
    /// Each hold discarded, by name.
    discarded: std::cell::RefCell<Vec<String>>,
    /// The person at the terminal and her answer (step 10c U11); none, no
    /// terminal.
    terminal: Option<bool>,
    /// Each question asked at the terminal.
    asked: std::cell::RefCell<Vec<String>>,
    /// Each apply of a preview sent: harp, even_if_live, etag, answers.
    applies: std::cell::RefCell<Vec<Applied>>,
    /// What a prune is answered with, and each prune asked: all, yes.
    pruned: Option<v1::PruneSessionsResponse>,
    prunes: std::cell::RefCell<Vec<(bool, bool)>>,
}

/// An apply of a preview, as sent: harp, even_if_live, etag, answers.
type Applied = (String, bool, String, Vec<v1::Answer>);

impl crate::Asking for Daemon {
    fn is_terminal(&self) -> bool {
        self.terminal.is_some()
    }

    fn confirm(&self, question: &str) -> bool {
        self.asked.borrow_mut().push(question.to_string());
        self.terminal == Some(true)
    }
}

fn hold_failure() -> reclaim_application::HoldError {
    reclaim_application::HoldError::Io {
        path: "/h/.ctxloom/held".to_string(),
        ext_err_txt: "Permission denied (os error 13)".to_string(),
    }
}

impl reclaim_application::SessionHolds for Daemon {
    fn held(
        &self,
        name: &str,
    ) -> Result<Option<reclaim_application::HeldOf>, reclaim_application::HoldError> {
        if self.holds_fail {
            return Err(hold_failure());
        }
        Ok(self.held.get(name).copied())
    }

    fn discard(&self, name: &str) -> Result<(), reclaim_application::HoldError> {
        if self.holds_fail {
            return Err(hold_failure());
        }
        self.discarded.borrow_mut().push(name.to_string());
        Ok(())
    }
}

impl daemon_api_client::SessionRemovals for Daemon {
    async fn delete_session(
        &self,
        harp: &str,
        yes: bool,
        even_if_live: bool,
    ) -> Result<daemon_api_client::Removed, daemon_api_client::CallError> {
        self.deletes
            .borrow_mut()
            .push((harp.to_string(), yes, even_if_live));
        self.removed
            .clone()
            .ok_or(daemon_api_client::CallError::Call(
                daemon_api_client::Called::Failed {
                    code: 13,
                    detail: "boom".to_string(),
                },
            ))
    }

    async fn apply_removal(
        &self,
        harp: &str,
        even_if_live: bool,
        etag: &str,
        answers: Vec<v1::Answer>,
    ) -> Result<daemon_api_client::Removed, daemon_api_client::CallError> {
        self.applies
            .borrow_mut()
            .push((harp.to_string(), even_if_live, etag.to_string(), answers));
        Ok(daemon_api_client::Removed::Done(plan(true)))
    }

    async fn sweep_sessions(
        &self,
        all: bool,
        older_than: Option<String>,
        yes: bool,
    ) -> Result<v1::SweepSessionsResponse, daemon_api_client::CallError> {
        self.sweeps.borrow_mut().push((all, older_than, yes));
        Ok(self.swept.clone().unwrap_or_default())
    }

    async fn prune_sessions(
        &self,
        all: bool,
        yes: bool,
    ) -> Result<v1::PruneSessionsResponse, daemon_api_client::CallError> {
        self.prunes.borrow_mut().push((all, yes));
        Ok(self.pruned.clone().unwrap_or_default())
    }
}

fn destroy_go(daemon: &Daemon, format: Format, words: &[&str]) -> Ran {
    let session = parsed(words);
    assert!(crate::is_destroy(&session), "{words:?}");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let speaker = crate::speaker(format);
    let result = crate::destroy(
        &session,
        daemon,
        daemon,
        daemon,
        &speaker,
        (&mut out, &mut err),
    );
    Ran {
        out: String::from_utf8(out).unwrap(),
        notes: speaker.said(),
        result,
    }
}

fn plan(applied: bool) -> v1::DeleteSessionResponse {
    v1::DeleteSessionResponse {
        name: "projects/calm-otter/sessions/amber-swift-owl".to_string(),
        harp: "amber-swift-owl".to_string(),
        applied: Some(applied),
        authored: vec!["notes.md".to_string()],
        files: vec![
            v1::RemovalFile {
                path: "/h/.ctxloom/sessions/amber-swift-owl/native/history.jsonl".to_string(),
                rel: "native/history.jsonl".to_string(),
                class: v1::removal_file::Class::Machine as i32,
                bytes: 9,
            },
            v1::RemovalFile {
                path: "/h/.ctxloom/sessions/amber-swift-owl/notes.md".to_string(),
                rel: "notes.md".to_string(),
                class: v1::removal_file::Class::Authored as i32,
                bytes: 4,
            },
        ],
        bytes_freed: if applied { 13 } else { 0 },
        events_destroyed: if applied { 7 } else { 0 },
        ..v1::DeleteSessionResponse::default()
    }
}

fn done_with(plan: v1::DeleteSessionResponse) -> Daemon {
    Daemon {
        removed: Some(daemon_api_client::Removed::Done(plan)),
        ..Daemon::default()
    }
}

fn refused_with(why: Refusal) -> Daemon {
    Daemon {
        removed: Some(daemon_api_client::Removed::Refused {
            plan: plan(false),
            why: daemon_api_client::RemovalRejection::Session(why),
        }),
        ..Daemon::default()
    }
}

/// A preview asking its confirmation, tagged `e-7`, for a daemon whose
/// terminal is `terminal`.
fn asking(terminal: Option<bool>) -> Daemon {
    let mut preview = plan(false);
    preview.etag = "e-7".to_string();
    preview.needs = vec![v1::Need {
        id: "confirm".to_string(),
        kind: Some(v1::need::Kind::Confirm(v1::Confirm {
            text: "Remove session \"amber-swift-owl\"?".to_string(),
            ..v1::Confirm::default()
        })),
        optional: false,
    }];
    Daemon {
        terminal,
        ..done_with(preview)
    }
}

/// At a terminal the preview's own question is asked, and a yes applies what the preview showed, sending its tag and the answer back; the result is the removal applied.
#[test]
fn at_a_terminal_a_yes_applies_the_preview_with_its_tag_and_her_answer() {
    let daemon = asking(Some(true));
    let ran = destroy_go(
        &daemon,
        Format::Json,
        &["remove", "--session", "amber-swift-owl"],
    );
    assert_eq!(
        *daemon.asked.borrow(),
        ["Remove session \"amber-swift-owl\"?"]
    );
    let confirmed = vec![v1::Answer {
        need_id: "confirm".to_string(),
        answer: Some(v1::answer::Answer::Confirmed(true)),
    }];
    assert_eq!(
        *daemon.applies.borrow(),
        [(
            "amber-swift-owl".to_string(),
            false,
            "e-7".to_string(),
            confirmed
        )]
    );
    assert_eq!(json_of(&ran)["applied"], true);
    let done = ran.result.unwrap();
    assert!(!done.would_change);
    assert!(ran.notes.iter().all(|n| n.code != "ctxloom-previewed"));
}

/// A no, or no terminal at all, applies nothing: the preview stands.
#[test]
fn a_no_or_no_terminal_applies_nothing() {
    for (terminal, questions) in [(Some(false), 1), (None, 0)] {
        let daemon = asking(terminal);
        let ran = destroy_go(
            &daemon,
            Format::Json,
            &["remove", "--session", "amber-swift-owl"],
        );
        assert_eq!(daemon.asked.borrow().len(), questions, "{terminal:?}");
        assert!(daemon.applies.borrow().is_empty(), "{terminal:?}");
        assert_eq!(json_of(&ran)["applied"], false);
        assert!(ran.result.unwrap().would_change, "{terminal:?}");
    }
}

/// `--yes` is one call: nothing is asked, even at a terminal.
#[test]
fn yes_at_a_terminal_asks_nothing() {
    let daemon = asking(Some(true));
    destroy_go(
        &daemon,
        Format::Json,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert!(daemon.asked.borrow().is_empty());
    assert!(daemon.applies.borrow().is_empty());
}

/// `session remove` first reports the destroy: the daemon's plan as proto3 JSON, naming every file including authored ones, with nothing applied.
#[test]
fn a_removal_report_is_the_plan_and_says_nothing_was_removed() {
    let daemon = done_with(plan(false));
    let ran = destroy_go(
        &daemon,
        Format::Json,
        &["remove", "--session", "amber-swift-owl"],
    );
    let doc = json_of(&ran);
    assert_eq!(doc["harp"], "amber-swift-owl");
    // A plan is a preview: its note says so, and the message is printed whole,
    // its `applied: false` too.
    assert_eq!(doc["applied"], false);
    assert_eq!(doc.get("events_destroyed"), None);
    assert_eq!(doc["files"][0]["rel"], "native/history.jsonl");
    assert_eq!(doc["files"][0]["class"], "CLASS_MACHINE");
    assert_eq!(doc["files"][0]["bytes"], "9");
    assert_eq!(doc["files"][1]["class"], "CLASS_AUTHORED");
    assert_eq!(doc["authored"], json!(["notes.md"]));
    let notices = without_authored(&ran.notes);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].code, "ctxloom-previewed");
    let command = format!("{:?}", notices[0].ext);
    assert!(
        command.contains("ctxloom session remove --session amber-swift-owl --yes"),
        "{command}"
    );
    assert_eq!(
        *daemon.deletes.borrow(),
        [("amber-swift-owl".to_string(), false, false)]
    );
}

/// The plan's summary line, its table, and one line for the session itself.
#[test]
fn a_removal_report_in_text_names_each_file_and_the_session() {
    let daemon = done_with(plan(false));
    let ran = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl"],
    );
    let lines: Vec<&str> = ran.out.lines().collect();
    assert_eq!(
        lines[0],
        "session amber-swift-owl \u{2014} would destroy 2 file(s) (0 byte(s) freed)"
    );
    for header in ["PATH", "CLASS", "BYTES"] {
        assert!(lines[1].contains(header), "{header}: {}", lines[1]);
    }
    assert!(ran.out.contains("native/history.jsonl"));
    assert!(ran.out.contains("notes.md") && ran.out.contains("authored"));
    assert_eq!(
        *lines.last().unwrap(),
        "session amber-swift-owl: would be destroyed, its events and its runs' with it"
    );
    assert!(ran.result.unwrap().would_change);
}

/// An applied removal says what was destroyed, would change nothing more, and carries no preview notice.
#[test]
fn an_applied_removal_says_destroyed_and_adds_no_notice() {
    let daemon = done_with(plan(true));
    let ran = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert!(ran
        .out
        .starts_with("session amber-swift-owl \u{2014} destroyed 2 file(s) (13 byte(s) freed)"));
    assert!(ran
        .out
        .ends_with("session amber-swift-owl: destroyed, 7 event(s) of it and its runs\n"));
    let done = ran.result.unwrap();
    assert!(!done.would_change);
    assert!(without_authored(&ran.notes).is_empty());
    assert!(daemon.deletes.borrow()[0].1);
}

/// A command's notices but the authored-files warning (owner ruling 104),
/// which the removal tests below hold on their own.
fn without_authored(notes: &[presentation::line::Line]) -> Vec<&presentation::line::Line> {
    notes
        .iter()
        .filter(|n| n.code != "sessions-application-destroys-authored")
        .collect()
}

/// The warning a removal's notices hold, if any: the authored files it names.
fn authored_warning(notes: &[presentation::line::Line]) -> Option<String> {
    notes
        .iter()
        .find(|n| n.code == "sessions-application-destroys-authored")
        .map(|n| format!("{:?}", n.ext))
}

/// A removal that destroys files a person wrote warns first, naming each, as a notice and never a refusal, whether applied, reported or run with `--even-if-live`.
#[test]
fn a_removal_that_destroys_authored_files_warns_naming_them() {
    for words in [
        &["remove", "--session", "amber-swift-owl", "--yes"][..],
        &["remove", "--session", "amber-swift-owl"][..],
        &[
            "remove",
            "--session",
            "amber-swift-owl",
            "--yes",
            "--even-if-live",
        ][..],
    ] {
        let daemon = done_with(plan(words.contains(&"--yes")));
        let ran = destroy_go(&daemon, Format::Text, words);
        let warned =
            authored_warning(&ran.notes).unwrap_or_else(|| panic!("{words:?}: no warning"));
        assert!(warned.contains("notes.md"), "{words:?}: {warned}");
        assert!(
            !warned.contains("native/history.jsonl"),
            "{words:?}: {warned}"
        );
    }
}

/// A removal with no authored file says nothing of them, and a refused one
/// destroys nothing, so it warns of nothing.
#[test]
fn a_removal_of_machine_files_alone_or_a_refused_one_does_not_warn() {
    let mut machine = plan(true);
    machine.authored.clear();
    let ran = destroy_go(
        &done_with(machine),
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert_eq!(authored_warning(&ran.notes), None);
    let failed = destroy_go(
        &refused_with(Refusal::Kept {
            harp: "amber-swift-owl".to_string(),
        }),
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    )
    .result
    .unwrap_err();
    assert!(!format!("{failed:?}").contains("notes.md"));
}

const NAME: &str = "projects/calm-otter/sessions/amber-swift-owl";

/// `daemon`, its session holding `facts` and `set_aside` parts.
fn holding(mut daemon: Daemon, name: &str, facts: u64, set_aside: u32) -> Daemon {
    daemon.held.insert(
        name.to_string(),
        reclaim_application::HeldOf { facts, set_aside },
    );
    daemon
}

/// The held-facts warning a command's notices hold, if any: its args.
fn held_warning(notes: &[presentation::line::Line]) -> Option<String> {
    notes
        .iter()
        .find(|n| n.code == "sessions-application-destroys-held")
        .map(|n| format!("{:?}", n.ext))
}

/// A removal's plan warns of the session's held facts, naming the count, and discards nothing.
#[test]
fn a_removal_report_warns_of_the_sessions_held_facts_and_keeps_them() {
    let daemon = holding(done_with(plan(false)), NAME, 3, 0);
    let done = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl"],
    );
    let warned = held_warning(&done.notes).expect("the held facts' warning");
    assert!(warned.contains("amber-swift-owl"), "{warned}");
    assert!(warned.contains("facts") && warned.contains('3'), "{warned}");
    assert!(
        daemon.discarded.borrow().is_empty(),
        "a plan discards nothing"
    );
    assert!(done.result.unwrap().would_change);
}

/// An applied removal warns of the session's held facts, then discards the hold with its set-aside parts.
#[test]
fn an_applied_removal_warns_of_its_held_facts_and_discards_them() {
    let daemon = holding(done_with(plan(true)), NAME, 3, 1);
    let done = destroy_go(
        &daemon,
        Format::Json,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    let warned = held_warning(&done.notes).expect("the held facts' warning");
    assert!(
        warned.contains("set_aside") && warned.contains('1'),
        "{warned}"
    );
    assert_eq!(*daemon.discarded.borrow(), [NAME]);
}

/// A session with no hold is warned of nothing, and no hold is touched.
#[test]
fn a_removal_of_a_session_that_holds_nothing_does_not_warn_of_held_facts() {
    let daemon = holding(
        done_with(plan(true)),
        "projects/calm-otter/sessions/brisk-copper-moth",
        9,
        0,
    );
    let done = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert_eq!(held_warning(&done.notes), None);
    assert!(daemon.discarded.borrow().is_empty());
}

/// A refused removal destroys nothing: its hold is neither warned of nor
/// discarded.
#[test]
fn a_refused_removal_leaves_its_hold_alone() {
    let daemon = holding(
        refused_with(Refusal::Kept {
            harp: "amber-swift-owl".to_string(),
        }),
        NAME,
        3,
        0,
    );
    let failure = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    )
    .result
    .unwrap_err();
    assert_eq!(failure.failure.exit, Exit::REFUSED);
    assert!(daemon.discarded.borrow().is_empty());
}

/// A hold that cannot be read or discarded fails the command (10), after the
/// daemon's answer is printed: never a quiet leftover.
#[test]
fn a_removal_whose_hold_cannot_be_reached_fails() {
    let mut daemon = holding(done_with(plan(true)), NAME, 3, 0);
    daemon.holds_fail = true;
    let ran = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert!(ran.out.contains("destroyed"), "{}", ran.out);
    let failure = ran.result.unwrap_err();
    assert_eq!(failure.failure.exit, Exit::FAILED);
    assert_eq!(failure.failure.cause.code(), "run-ports-hold-io");
}

/// --even-if-live reaches the daemon, which judges by the lock; the applying
/// command repeats it.
#[test]
fn even_if_live_reaches_the_daemon_and_the_applying_command_repeats_it() {
    let daemon = done_with(plan(false));
    let ran = destroy_go(
        &daemon,
        Format::Json,
        &["remove", "--session", "amber-swift-owl", "--even-if-live"],
    );
    assert!(daemon.deletes.borrow()[0].2);
    let notices = without_authored(&ran.notes);
    let command = format!("{:?}", notices[0].ext);
    assert!(command.contains("--yes --even-if-live"), "{command}");
}

/// A refused removal still prints the plan, carries the refusal as the document's error, then exits refused in the refusing use case's words.
#[test]
fn a_refusal_prints_the_plan_then_fails_refused() {
    let daemon = refused_with(Refusal::Retained {
        harp: "amber-swift-owl".to_string(),
        detail: "it ended an hour ago".to_string(),
    });
    let ran = destroy_go(
        &daemon,
        Format::Json,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    let doc = json_of_failed(&ran);
    assert_eq!(
        doc["files"][1]["rel"], "notes.md",
        "the plan is still printed"
    );
    // The refusal is the same document's error.
    let document: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(
        document["error"]["code"], "sessions-application-refused-retained",
        "{document}"
    );
    let failure = ran.result.unwrap_err();
    assert_eq!(failure.failure.exit, Exit::REFUSED);
    assert_eq!(
        failure.failure.cause.code(),
        "sessions-application-refused-retained"
    );
    let text = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert!(text.out.contains("would destroy 2 file(s)"), "{}", text.out);
}

/// A worktree that keeps the session is refused in isolation's words, after
/// the plan and the worktrees are printed.
#[test]
fn a_session_its_worktrees_keep_prints_them_then_fails_refused() {
    let mut kept = plan(false);
    kept.worktrees = Some(v1::WorktreeReport {
        worktrees: vec![v1::ScratchWorktree {
            harp: "amber-swift-owl".to_string(),
            worktree: "ctxloom-wt-wip".to_string(),
            path: "/h/wt".to_string(),
            owner_state: "dead".to_string(),
            verdict: "spared".to_string(),
            reason: "uncommitted changes".to_string(),
        }],
        spared: 1,
        ..v1::WorktreeReport::default()
    });
    let daemon = Daemon {
        removed: Some(daemon_api_client::Removed::Refused {
            plan: kept,
            why: daemon_api_client::RemovalRejection::KeepsSession {
                harp: "amber-swift-owl".to_string(),
                spared: 1,
                skipped: 0,
            },
        }),
        ..Daemon::default()
    };
    let ran = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert!(ran.out.contains("ctxloom-wt-wip"), "{}", ran.out);
    assert!(ran.out.contains("spared"), "{}", ran.out);
    let failure = ran.result.unwrap_err();
    assert_eq!(failure.failure.exit, Exit::REFUSED);
    assert_eq!(
        failure.failure.cause.code(),
        "isolation-application-keeps-session"
    );
}

/// A call that came to nothing is the command's failure, with its exit.
#[test]
fn a_removal_the_daemon_could_not_answer_fails() {
    let failure = destroy_go(
        &Daemon::default(),
        Format::Text,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    )
    .result
    .unwrap_err();
    assert_eq!(failure.failure.exit, Exit::FAILED);
}

// ------------------------------------------------------------------ transcript

/// The sessions the daemon lists for `transcript list`: the first has a
/// transcript of nine bytes, the second none.
fn listed_with_transcripts() -> Reads {
    let mut owl = session("amber-swift-owl", v1::session::State::Ended);
    owl.transcript_captured = true;
    owl.transcript_bytes = 9;
    let moth = session("brisk-copper-moth", v1::session::State::Ended);
    Reads {
        sessions: vec![owl, moth],
        ..Reads::default()
    }
}

/// The transcript listing names every session, captured or not, with its transcript size.
#[test]
fn the_transcript_listing_names_every_session_captured_or_not() {
    let reads = listed_with_transcripts();
    let doc = json_of(&read_go(
        &reads,
        Format::Json,
        &["transcript", "list", "--all"],
    ));
    let sessions = doc["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["transcript_captured"], true);
    assert_eq!(sessions[0]["transcript_bytes"], "9");
    // A session with none says nothing of one: proto3 JSON leaves a default out.
    assert_eq!(sessions[1].get("transcript_captured"), None);
    assert_eq!(*reads.asked.borrow(), ["transcripts true"]);
}

/// The transcript table says `false` for a session with no captured transcript instead of dropping it.
#[test]
fn the_transcript_table_says_false_for_an_uncaptured_one() {
    let reads = listed_with_transcripts();
    let ran = read_go(&reads, Format::Text, &["transcript", "list"]);
    let lines: Vec<&str> = ran.out.lines().collect();
    for header in ["HARP", "CAPTURED", "BYTES"] {
        assert!(lines[0].contains(header), "{header}: {}", lines[0]);
    }
    let moth = lines
        .iter()
        .find(|l| l.contains("brisk-copper-moth"))
        .unwrap();
    assert!(moth.contains("false"), "{moth}");
}

/// A bare `transcript` lists, a `--session` harp narrows it to that session, and an unknown harp is refused as not found.
#[test]
fn the_bare_transcript_lists_and_names_the_harp_it_is_given() {
    let reads = listed_with_transcripts();
    let all = json_of(&read_go(&reads, Format::Json, &["transcript"]));
    assert_eq!(all["sessions"].as_array().unwrap().len(), 2);
    let one = json_of(&read_go(
        &reads,
        Format::Json,
        &["transcript", "list", "--session", "amber-swift-owl"],
    ));
    assert_eq!(one["sessions"].as_array().unwrap().len(), 1);
    let unknown = read_go(
        &reads,
        Format::Json,
        &["transcript", "list", "--session", "no-such-harp"],
    );
    let failure = unknown.result.unwrap_err();
    assert_eq!(failure.failure.exit, Exit::REFUSED);
    assert_eq!(
        failure.failure.cause.code(),
        "daemon-api-contract-session-not-found"
    );
}

/// A transcript listing with no sessions prints the `(no sessions)` placeholder.
#[test]
fn an_empty_transcript_listing_is_the_placeholder() {
    let reads = Reads::default();
    assert_eq!(
        read_go(&reads, Format::Text, &["transcript", "list"]).out,
        "(no sessions)\n"
    );
}

fn prompt(prompt_id: &str, text: &str) -> v1::LogEntry {
    v1::LogEntry {
        entry: Some(v1::log_entry::Entry::Prompt(v1::LogPrompt {
            prompt_id: prompt_id.to_string(),
            text: text.to_string(),
        })),
        ..v1::LogEntry::default()
    }
}

fn words(message: &str, index: u32, text: &str) -> v1::LogEntry {
    v1::LogEntry {
        entry: Some(v1::log_entry::Entry::Words(v1::LogWords {
            prompt_id: "p1".to_string(),
            message_id: message.to_string(),
            index,
            text: text.to_string(),
            ..v1::LogWords::default()
        })),
        ..v1::LogEntry::default()
    }
}

/// `transcript show` prints one JSON document per log entry and nothing else, ready for a pipe.
#[test]
fn transcript_show_prints_each_entry_as_its_proto3_json() {
    let fake = Fake {
        transcript: vec![
            prompt("p1", "Seeded prompt for amber-swift-owl."),
            words("m", 0, "ok"),
        ],
    };
    let ran = shown(
        &fake,
        Format::Json,
        &["transcript", "show", "amber-swift-owl"],
    );
    assert!(ran.result.is_ok());
    let lines: Vec<Value> = ran
        .out
        .lines()
        .map(|l| {
            let document: Value = serde_json::from_str(l).unwrap();
            assert_eq!(document["type"], "ctxloom.v2.LogEntry", "{document}");
            document["value"].clone()
        })
        .collect();
    assert_eq!(lines.len(), 2, "{}", ran.out);
    assert_eq!(
        lines[0],
        json!({"prompt": {"prompt_id": "p1", "text": "Seeded prompt for amber-swift-owl."}})
    );
    assert_eq!(
        lines[1],
        json!({"words": {"prompt_id": "p1", "message_id": "m", "text": "ok"}})
    );
}

/// `transcript show` in text reads as a conversation of `user:` and `assistant:` lines.
#[test]
fn transcript_show_in_text_reads_as_a_conversation() {
    let fake = Fake {
        transcript: vec![prompt("p1", "What now?"), words("m", 0, "This.")],
    };
    let ran = shown(&fake, Format::Text, &["transcript", "show", "h"]);
    assert_eq!(ran.out, "user: What now?\nassistant: This.\n");
}

/// The assistant's words are one entry per piece in the transcript; the
/// reader joins a message's pieces by index, wherever the pieces came in the
/// stream.
#[test]
fn transcript_show_in_text_joins_a_messages_deltas() {
    let tool = v1::LogEntry {
        entry: Some(v1::log_entry::Entry::Tool(v1::LogTool {
            name: "Bash".to_string(),
            ..v1::LogTool::default()
        })),
        ..v1::LogEntry::default()
    };
    let fake = Fake {
        transcript: vec![
            prompt("p1", "Hi"),
            words("m1", 1, "world"),
            tool,
            words("m1", 0, "Hello "),
            words("m1", 1, "world"),
        ],
    };
    let ran = shown(&fake, Format::Text, &["transcript", "show", "h"]);
    assert_eq!(ran.out, "user: Hi\nassistant: Hello world\n");
}

// ----------------------------------------------------------------------- shape

/// The retired verbs, such as rename, search, watch and sweep, are not commands.
#[test]
fn the_retired_verbs_are_not_commands() {
    let command = Session::augment_args(Command::new("session")).no_binary_name(true);
    for retired in [
        "rename", "retitle", "search", "sweep", "watch", "distill", "forget",
    ] {
        assert!(
            command
                .clone()
                .try_get_matches_from([retired, "x"])
                .is_err(),
            "{retired}"
        );
    }
}

/// A writer that refuses everything.
struct Broken;

impl std::io::Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("broken pipe"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An answer that cannot be written is the command's failure, not a success.
#[test]
fn an_answer_that_cannot_be_written_fails_the_command() {
    let reads = Reads::default();
    let session = parsed(&["list"]);
    let failure =
        crate::read(&session, &reads, &crate::speaker(Format::Json), &mut Broken).unwrap_err();
    assert_eq!(failure.failure.cause.code(), "session-cli-output");
    assert_eq!(failure.failure.exit, Exit::FAILED);
}

// ---------------------------------------------------------------- worktrees
// Ported from Go's cli/session_worktrees.go (release/0.7) and the scenarios
// of cli/session.feature and j001300_closeout.feature. The listing is the
// daemon's (`ListWorktrees`): these tests pin what the CLI asks and how it
// renders what it was answered.

fn checkout(harp: &str, name: &str, verdict: &str, reason: &str) -> v1::ScratchWorktree {
    v1::ScratchWorktree {
        harp: harp.to_string(),
        worktree: format!("ctxloom-wt-{name}"),
        path: format!("/home/.ctxloom/sessions/{harp}/work/ctxloom-wt-{name}"),
        owner_state: "dead".to_string(),
        verdict: verdict.to_string(),
        reason: reason.to_string(),
    }
}

/// The bare `worktrees` and `worktrees list`, with or without a session, all list scratch worktrees.
#[test]
fn worktrees_lists_bare_and_by_verb_and_by_session() {
    let reads = Reads::default();
    for words in [
        vec!["worktrees"],
        vec!["worktrees", "list"],
        vec!["worktrees", "list", "--session", "amber-swift-owl"],
    ] {
        assert!(read_go(&reads, Format::Text, &words).result.is_ok());
    }
    assert_eq!(
        *reads.asked.borrow(),
        ["worktrees -", "worktrees -", "worktrees amber-swift-owl"]
    );
}

/// With no scratch worktrees, the listing says so in words.
#[test]
fn worktrees_with_nothing_to_list_says_so() {
    assert_eq!(
        read_go(&Reads::default(), Format::Text, &["worktrees"]).out,
        "no ctxloom-owned scratch worktrees\n"
    );
}

/// The text listing names each worktree's harp, owner state and verdict, and says it removed nothing.
#[test]
fn the_text_listing_names_harp_owner_and_verdict_and_says_it_removed_nothing() {
    let reads = Reads {
        worktrees: vec![
            checkout("amber-quiet-heron", "clean", "reapable", ""),
            checkout(
                "amber-quiet-heron",
                "wip",
                "spared",
                "session amber-quiet-heron has ended, but the worktree has uncommitted changes (or unknown state)",
            ),
        ],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Text, &["worktrees"]);
    for expected in [
        "HARP",
        "WORKTREE",
        "OWNER STATE",
        "VERDICT",
        "amber-quiet-heron",
        "ctxloom-wt-clean",
        "dead",
        "reapable",
        "spared",
        "uncommitted changes",
        "2 worktree(s) reviewed; 1 spared, 0 skipped (read-only - nothing was removed)",
    ] {
        assert!(ran.out.contains(expected), "{expected}: {}", ran.out);
    }
}

/// The old `worktrees --reap` switch is refused.
#[test]
fn the_retired_reap_switch_is_refused() {
    let command = Session::augment_args(Command::new("session")).no_binary_name(true);
    let refused = command.try_get_matches_from(["worktrees", "--reap", "--yes"]);
    assert!(refused.is_err());
}

/// A session the daemon refuses is its refusal, with its exit code.
#[test]
fn a_refused_listing_is_the_daemons_refusal() {
    let reads = Reads {
        refuse: Some(daemon_api_client::CallError::Call(
            daemon_ports_like_unreachable(),
        )),
        ..Reads::default()
    };
    let failure = read_go(
        &reads,
        Format::Text,
        &["worktrees", "list", "--session", "nobody"],
    )
    .result
    .unwrap_err();
    assert_ne!(failure.failure.exit, Exit::OK);
}

// ----------------------------------------------------------------------- sweep

fn notice_command(notes: &[presentation::line::Line]) -> String {
    let notices = without_authored(notes);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].code, "ctxloom-previewed");
    format!("{:?}", notices[0].ext)
}

fn row(harp: &str, action: &str, verdict: &str, reason: &str, command: &str) -> v1::SweepRow {
    v1::SweepRow {
        harp: harp.to_string(),
        action: action.to_string(),
        verdict: verdict.to_string(),
        reason: reason.to_string(),
        command: command.to_string(),
        ..v1::SweepRow::default()
    }
}

fn swept(rows: Vec<v1::SweepRow>, counts: v1::SweepCounts) -> Daemon {
    Daemon {
        swept: Some(v1::SweepSessionsResponse {
            rows,
            purge_cutoff: "2026-07-16".to_string(),
            counts: Some(counts),
            ..v1::SweepSessionsResponse::default()
        }),
        ..Daemon::default()
    }
}

/// The daemon's report, a line per row with its reason and command, and the
/// tally; without --yes it names the command that applies it.
#[test]
fn a_sweep_reports_each_sessions_fate_with_its_reason_and_command_and_removes_nothing() {
    let daemon = swept(
        vec![
            row("live-one", "skip", "skipped", "it is running", ""),
            row(
                "plan-one",
                "purge",
                "planned",
                "",
                "ctxloom session remove --session plan-one --yes",
            ),
        ],
        v1::SweepCounts {
            planned: 1,
            skipped: 1,
            ..v1::SweepCounts::default()
        },
    );
    let ran = destroy_go(&daemon, Format::Text, &["remove", "--older-than", "1d"]);
    assert!(
        ran.out
            .starts_with("Session sweep: purge before 2026-07-16."),
        "{}",
        ran.out
    );
    assert!(ran.out.contains("it is running"), "{}", ran.out);
    assert!(
        ran.out
            .contains("run: ctxloom session remove --session plan-one --yes"),
        "{}",
        ran.out
    );
    assert!(ran
        .out
        .contains("0 done, 1 planned, 0 held, 0 left, 1 skipped, 0 failed."));
    let done = ran.result.unwrap();
    assert!(done.would_change);
    let command = notice_command(&ran.notes);
    assert!(
        command.contains("ctxloom session remove --older-than 1d --yes"),
        "{command}"
    );
    assert_eq!(
        *daemon.sweeps.borrow(),
        [(false, Some("1d".to_string()), false)]
    );
}

/// A sweep with no purge age configured says purges are held, and names the command that applies it.
#[test]
fn a_sweep_without_a_purge_age_says_purges_are_held() {
    let mut daemon = swept(Vec::new(), v1::SweepCounts::default());
    if let Some(swept) = daemon.swept.as_mut() {
        swept.purge_cutoff.clear();
    }
    let ran = destroy_go(&daemon, Format::Text, &["remove", "--all"]);
    assert!(ran.out.contains("not set (purges are held)"), "{}", ran.out);
    let done = ran.result.unwrap();
    assert!(!done.would_change);
    let command = notice_command(&ran.notes);
    assert!(
        command.contains("ctxloom session remove --all --yes"),
        "{command}"
    );
    assert_eq!(*daemon.sweeps.borrow(), [(true, None, false)]);
}

/// A sweep report in JSON is the daemon's answer as its proto3 JSON.
#[test]
fn a_sweep_report_in_json_is_the_report() {
    let daemon = swept(
        vec![row("plan-one", "purge", "planned", "", "")],
        v1::SweepCounts {
            planned: 1,
            ..v1::SweepCounts::default()
        },
    );
    let doc = json_of(&destroy_go(
        &daemon,
        Format::Json,
        &["remove", "--older-than", "1d"],
    ));
    assert_eq!(doc["rows"][0]["harp"], "plan-one");
    assert_eq!(doc["rows"][0]["verdict"], "planned");
    assert_eq!(doc["counts"]["planned"], "1");
    assert_eq!(doc["purge_cutoff"], "2026-07-16");
}

/// Each session a sweep destroys, or plans to, that holds a person's files gets the same warning `session remove` gives, naming them.
#[test]
fn a_sweep_warns_of_the_authored_files_each_destroy_takes() {
    let mut planned = row("plan-one", "purge", "planned", "", "");
    planned.authored = vec!["notes.md".to_string()];
    let daemon = swept(vec![planned], v1::SweepCounts::default());
    let ran = destroy_go(&daemon, Format::Text, &["remove"]);
    let warned = authored_warning(&ran.notes).expect("the warning");
    assert!(warned.contains("notes.md"), "{warned}");
}

/// A sweep's removal of `harp` (of calm-otter), `applied` or planned.
fn swept_removal(harp: &str, applied: bool) -> v1::DeleteSessionResponse {
    v1::DeleteSessionResponse {
        name: format!("projects/calm-otter/sessions/{harp}"),
        harp: harp.to_string(),
        applied: Some(applied),
        ..v1::DeleteSessionResponse::default()
    }
}

/// Each session a sweep plans to destroy warns of its held facts; a report discards nothing.
#[test]
fn a_sweep_report_warns_of_each_planned_destroys_held_facts() {
    let mut daemon = swept(
        vec![
            row("plan-one", "purge", "planned", "", ""),
            row("plan-two", "purge", "planned", "", ""),
        ],
        v1::SweepCounts {
            planned: 2,
            ..v1::SweepCounts::default()
        },
    );
    if let Some(swept) = daemon.swept.as_mut() {
        swept.sessions = vec![
            swept_removal("plan-one", false),
            swept_removal("plan-two", false),
        ];
    }
    let daemon = holding(daemon, "projects/calm-otter/sessions/plan-two", 4, 0);
    let ran = destroy_go(&daemon, Format::Text, &["remove"]);
    let warnings: Vec<String> = ran
        .notes
        .iter()
        .filter(|n| n.code == "sessions-application-destroys-held")
        .map(|n| format!("{:?}", n.ext))
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("plan-two"), "{warnings:?}");
    assert!(daemon.discarded.borrow().is_empty());
}

/// Each session a sweep destroyed has its hold discarded, even when another
/// row failed (the failure is still the command's exit).
#[test]
fn a_sweep_discards_the_hold_of_each_session_it_destroyed() {
    let mut daemon = swept(
        vec![
            row("gone-one", "purge", "done", "", ""),
            row("bad-one", "purge", "failed", "boom", ""),
        ],
        v1::SweepCounts {
            done: 1,
            failed: 1,
            ..v1::SweepCounts::default()
        },
    );
    if let Some(swept) = daemon.swept.as_mut() {
        swept.sessions = vec![swept_removal("gone-one", true)];
    }
    let daemon = holding(daemon, "projects/calm-otter/sessions/gone-one", 2, 0);
    let failure = destroy_go(&daemon, Format::Text, &["remove", "--yes"])
        .result
        .unwrap_err();
    assert_eq!(failure.failure.cause.code(), "session-cli-sweep-failed");
    assert_eq!(
        *daemon.discarded.borrow(),
        ["projects/calm-otter/sessions/gone-one"]
    );
}

/// A sweep with `--yes` acts, passes yes to the daemon and leaves no preview notice.
#[test]
fn a_sweep_with_yes_acts_and_leaves_no_notice() {
    let daemon = swept(
        vec![row("plan-one", "purge", "done", "", "")],
        v1::SweepCounts {
            done: 1,
            ..v1::SweepCounts::default()
        },
    );
    let ran = destroy_go(&daemon, Format::Text, &["remove", "--yes"]);
    assert!(ran.out.contains("1 done"), "{}", ran.out);
    assert!(without_authored(&ran.notes).is_empty());
    assert_eq!(*daemon.sweeps.borrow(), [(false, None, true)]);
}

/// A sweep that failed while acting exits nonzero, but a report that only describes a failed row exits clean.
#[test]
fn a_sweep_that_failed_while_acting_exits_nonzero_but_a_report_of_a_failure_does_not() {
    let daemon = swept(
        vec![row("plan-one", "purge", "failed", "boom", "")],
        v1::SweepCounts {
            failed: 1,
            ..v1::SweepCounts::default()
        },
    );
    let ran = destroy_go(&daemon, Format::Text, &["remove"]);
    assert!(ran.out.contains("1 failed"), "{}", ran.out);
    assert!(ran.result.is_ok(), "a report only reports");
    let failure = destroy_go(&daemon, Format::Text, &["remove", "--yes"])
        .result
        .unwrap_err();
    assert_eq!(failure.failure.cause.code(), "session-cli-sweep-failed");
    assert_eq!(failure.failure.exit, Exit::FAILED);
}

/// A `--older-than` that is no age is refused with the refused exit, naming the flag, before the daemon is asked.
#[test]
fn a_purge_age_that_is_none_is_refused_before_the_daemon_is_asked() {
    let daemon = swept(Vec::new(), v1::SweepCounts::default());
    let failure = destroy_go(&daemon, Format::Text, &["remove", "--older-than", "soon"])
        .result
        .unwrap_err();
    assert_eq!(failure.failure.exit, Exit::REFUSED);
    assert_eq!(failure.failure.cause.code(), "reclaim-application-bad-age");
    assert!(daemon.sweeps.borrow().is_empty());
}

/// `remove --older-than <age>` sweeps this project by that age, reports it with the command that applies it, and asks for no single session.
#[test]
fn remove_older_than_sweeps_this_project_by_that_age_and_names_the_apply() {
    let daemon = swept(
        vec![row(
            "plan-one",
            "purge",
            "planned",
            "",
            "ctxloom session remove --session plan-one --yes",
        )],
        v1::SweepCounts {
            planned: 1,
            ..v1::SweepCounts::default()
        },
    );
    let ran = destroy_go(&daemon, Format::Text, &["remove", "--older-than", "90d"]);
    assert!(
        ran.out
            .starts_with("Session sweep: purge before 2026-07-16."),
        "{}",
        ran.out
    );
    let done = ran.result.unwrap();
    assert!(done.would_change);
    let command = notice_command(&ran.notes);
    assert!(
        command.contains("ctxloom session remove --older-than 90d --yes"),
        "{command}"
    );
    assert_eq!(
        *daemon.sweeps.borrow(),
        [(false, Some("90d".to_string()), false)]
    );
    assert!(daemon.deletes.borrow().is_empty());
}

/// `remove --older-than <age> --yes` applies the sweep for that age and reports nothing left to change.
#[test]
fn remove_older_than_with_yes_applies_the_sweep() {
    let daemon = swept(
        vec![row("plan-one", "purge", "done", "", "")],
        v1::SweepCounts {
            done: 1,
            ..v1::SweepCounts::default()
        },
    );
    let ran = destroy_go(
        &daemon,
        Format::Text,
        &["remove", "--older-than", "90d", "--yes"],
    );
    let done = ran.result.unwrap_or_else(|_| unreachable!("it ran"));
    assert!(!done.would_change);
    assert!(without_authored(&ran.notes).is_empty());
    assert_eq!(
        *daemon.sweeps.borrow(),
        [(false, Some("90d".to_string()), true)]
    );
}

/// An age that is none is refused naming the flag the user typed, before the
/// daemon is asked.
#[test]
fn remove_older_than_an_age_that_is_none_is_refused_naming_the_flag() {
    let daemon = swept(Vec::new(), v1::SweepCounts::default());
    let failure = destroy_go(&daemon, Format::Text, &["remove", "--older-than", "soon"])
        .result
        .unwrap_err();
    assert_eq!(failure.failure.exit, Exit::REFUSED);
    assert_eq!(failure.failure.cause.code(), "reclaim-application-bad-age");
    let args = format!("{:?}", failure.failure.cause.args());
    assert!(args.contains("\"--older-than\""), "{args}");
    assert!(daemon.sweeps.borrow().is_empty());
}

/// One session, or an age (or none, the configured one): never both, and
/// `--even-if-live` is the single session's override alone, `--all` the sweep's.
#[test]
fn remove_takes_a_session_or_an_age_never_both() {
    let refused = |words: &[&str]| {
        Session::augment_args(Command::new("session"))
            .no_binary_name(true)
            .try_get_matches_from(words.iter().map(|w| w.to_string()))
            .is_err()
    };
    assert!(!refused(&["remove"]));
    assert!(refused(&[
        "remove",
        "--session",
        "amber-swift-owl",
        "--all"
    ]));
    assert!(refused(&[
        "remove",
        "amber-swift-owl",
        "--older-than",
        "90d"
    ]));
    assert!(refused(&[
        "remove",
        "--older-than",
        "90d",
        "--even-if-live"
    ]));
    assert!(refused(&["remove", "--all", "--even-if-live"]));
    assert!(refused(&["remove", "--even-if-live"]));
    assert!(!refused(&[
        "remove",
        "--session",
        "amber-swift-owl",
        "--even-if-live"
    ]));
    assert!(!refused(&["remove", "--session", "amber-swift-owl"]));
    assert!(!refused(&["remove", "--older-than", "90d"]));
    assert!(!refused(&["remove", "--older-than", "90d", "--all"]));
}

/// Two messages whose pieces interleave in the stream are two `assistant:`
/// lines, each of its own pieces only (a piece of another message, or an entry
/// of another kind, is not joined in).
#[test]
fn transcript_show_in_text_keeps_two_messages_apart() {
    let fake = Fake {
        transcript: vec![
            words("m1", 0, "One "),
            words("m2", 0, "Two "),
            words("m1", 1, "again"),
            words("m2", 1, "too"),
        ],
    };
    let ran = shown(&fake, Format::Text, &["transcript", "show", "h"]);
    assert_eq!(ran.out, "assistant: One again\nassistant: Two too\n");
}

/// The engine's Stop hook can fire before the message-display hook of the same turn, so a turn's words may reach the transcript after its turn end or even after the next prompt; the reader places an assistant message by its prompt id, not by position.
#[test]
fn transcript_show_in_text_places_a_message_under_its_own_prompt_whatever_arrived_first() {
    let tool = |prompt: &str| v1::LogEntry {
        entry: Some(v1::log_entry::Entry::Tool(v1::LogTool {
            prompt_id: prompt.to_string(),
            name: "Bash".to_string(),
            ..v1::LogTool::default()
        })),
        ..v1::LogEntry::default()
    };
    let end = |prompt: &str| v1::LogEntry {
        entry: Some(v1::log_entry::Entry::TurnEnd(v1::LogTurnEnd {
            prompt_id: prompt.to_string(),
        })),
        ..v1::LogEntry::default()
    };
    let said = |prompt: &str, text: &str| v1::LogEntry {
        entry: Some(v1::log_entry::Entry::Words(v1::LogWords {
            prompt_id: prompt.to_string(),
            turn_id: prompt.to_string(),
            message_id: format!("m-{prompt}"),
            index: 0,
            is_final: true,
            text: text.to_string(),
        })),
        ..v1::LogEntry::default()
    };
    // The probe's own order (Stop first), then the worst case: turn 1's words
    // after turn 2's prompt.
    let orders = [
        vec![
            prompt("p1", "q1"),
            tool("p1"),
            end("p1"),
            said("p1", "a1"),
            prompt("p2", "q2"),
            end("p2"),
            said("p2", "a2"),
        ],
        vec![
            prompt("p1", "q1"),
            tool("p1"),
            end("p1"),
            prompt("p2", "q2"),
            said("p1", "a1"),
            end("p2"),
            said("p2", "a2"),
        ],
    ];
    for entries in orders {
        let fake = Fake {
            transcript: entries.clone(),
        };
        let ran = shown(&fake, Format::Text, &["transcript", "show", "h"]);
        assert_eq!(
            ran.out, "user: q1\nassistant: a1\nuser: q2\nassistant: a2\n",
            "{entries:?}"
        );
    }
}

/// The transcript has no destroyer of its own; its events go with the session, by `session remove`.
#[test]
fn there_is_no_transcript_purge() {
    let command = Session::augment_args(Command::new("session")).no_binary_name(true);
    let refused = command.try_get_matches_from(["transcript", "purge", "amber-swift-owl"]);
    assert!(refused.is_err());
}

/// A removal or sweep preview that `--yes` would act on would change something; an applied command, or a preview with nothing planned, would not.
#[test]
fn a_preview_that_would_destroy_says_it_would_change_and_an_applied_one_does_not() {
    let previewed = destroy_go(
        &done_with(plan(false)),
        Format::Json,
        &["remove", "--session", "amber-swift-owl"],
    );
    assert!(previewed.result.unwrap().would_change);
    let applied = destroy_go(
        &done_with(plan(true)),
        Format::Json,
        &["remove", "--session", "amber-swift-owl", "--yes"],
    );
    assert!(!applied.result.unwrap().would_change);

    let sweep = |planned: u64, words: &[&str]| {
        let daemon = swept(
            Vec::new(),
            v1::SweepCounts {
                planned,
                ..v1::SweepCounts::default()
            },
        );
        destroy_go(&daemon, Format::Json, words)
            .result
            .unwrap()
            .would_change
    };
    let words = ["remove", "--older-than", "1d", "--all"];
    assert!(sweep(1, &words), "one is planned");
    assert!(!sweep(0, &words), "nothing is planned");
    let yes = ["remove", "--older-than", "1d", "--all", "--yes"];
    assert!(!sweep(1, &yes), "applied");
}

/// Only `remove` is the daemon's destroy; a read or a worktree listing is
/// not, and `sweep` is no verb.
#[test]
fn only_remove_is_a_destroy() {
    for words in [
        vec![],
        vec!["list"],
        vec!["show", "amber-swift-owl"],
        vec!["worktrees"],
    ] {
        assert!(!crate::is_destroy(&parsed(&words)), "{words:?}");
    }
    for words in [
        vec!["remove", "--session", "amber-swift-owl"],
        vec!["remove"],
        vec!["remove", "--older-than", "90d", "--all"],
    ] {
        assert!(crate::is_destroy(&parsed(&words)), "{words:?}");
    }
    let refused = Session::augment_args(Command::new("session"))
        .no_binary_name(true)
        .try_get_matches_from(["sweep"]);
    assert!(refused.is_err(), "`session sweep` is no verb");
}

// ---- the child verbs (slice 4 U3, S2, S19)

/// The user's writes a test scripts: each answers with the target's
/// session, applied unless `duplicate`, and records what it was asked.
#[derive(Default)]
struct Writes {
    asked: std::sync::Mutex<Vec<String>>,
    duplicate: bool,
}

impl Writes {
    fn written(&self, harp: &str, id: &str) -> daemon_api_client::Written {
        daemon_api_client::Written {
            session: session(harp, v1::session::State::Live),
            id: id.to_string(),
            applied: !self.duplicate,
            delivered: None,
            queued: None,
        }
    }
}

impl daemon_api_client::ChildWrites for Writes {
    async fn launch(
        &self,
        launch: &daemon_api_client::Launch,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked.lock().unwrap().push(format!("{launch:?}"));
        Ok(self.written(launch.harp.as_deref().unwrap_or("minted-name-here"), "c1"))
    }

    async fn send_as(
        &self,
        target: &str,
        delivery: sessions_application::Delivery,
        text: &str,
        id: Option<&str>,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("send {target} {delivery:?} {text} {id:?}"));
        let mut written = self.written(target, id.unwrap_or("minted"));
        // The daemon's engine here has no urgent: it records a steer.
        written.delivered = Some(match delivery {
            sessions_application::Delivery::Urgent => "steer".to_string(),
            other => sessions_application::delivery_word(other).to_string(),
        });
        Ok(written)
    }

    async fn clear(
        &self,
        target: &str,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked.lock().unwrap().push(format!("clear {target}"));
        Ok(self.written(target, "k1"))
    }

    async fn close(
        &self,
        target: &str,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked.lock().unwrap().push(format!("close {target}"));
        Ok(self.written(target, "uid"))
    }

    async fn stop(
        &self,
        target: &str,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked.lock().unwrap().push(format!("stop {target}"));
        Ok(self.written(target, "uid"))
    }

    async fn restart(
        &self,
        target: &str,
        note: &str,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("restart {target} {note:?}"));
        Ok(self.written(target, "uid"))
    }

    async fn keep(
        &self,
        target: &str,
        kept: bool,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("keep {target} {kept}"));
        Ok(self.written(target, "keep-call"))
    }

    async fn retitle(
        &self,
        target: &str,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked.lock().unwrap().push(format!("retitle {target}"));
        Ok(self.written(target, "t1"))
    }

    async fn title(
        &self,
        target: &str,
        title: &str,
    ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("title {target} {title:?}"));
        Ok(self.written(target, "title-call"))
    }
}

fn child_go(writes: &Writes, format: Format, words: &[&str]) -> Ran {
    let command = parsed(words);
    assert!(crate::is_child(&command), "{words:?} is a child verb");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let speaker = crate::speaker(format);
    let result = crate::child(&command, writes, &speaker, (&mut out, &mut err));
    Ran {
        out: String::from_utf8(out).unwrap(),
        notes: speaker.said(),
        result,
    }
}

/// A launch sends its owner, child name, agent, engine, project, title, runtime, workspace and task to the daemon and says who the child is.
#[test]
fn a_launch_names_its_owner_child_agent_engine_and_task() {
    let writes = Writes::default();
    let ran = child_go(
        &writes,
        Format::Text,
        &[
            "launch",
            "amber-quiet-heron",
            "--name",
            "brisk-copper-moth",
            "--agent",
            "reviewer",
            "--engine",
            "claude-code",
            "--project",
            "../api",
            "--title",
            "review",
            "--runtime",
            "host",
            "--workspace",
            "none",
            "review the change",
        ],
    );
    assert!(ran.result.is_ok());
    assert_eq!(
        ran.out,
        "brisk-copper-moth: launched, a child of amber-quiet-heron\n"
    );
    let asked = writes.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        [format!(
            "{:?}",
            daemon_api_client::Launch {
                owner: Some("amber-quiet-heron".to_string()),
                harp: Some("brisk-copper-moth".to_string()),
                engine: "claude-code".to_string(),
                agent: "reviewer".to_string(),
                task: "review the change".to_string(),
                project: Some("../api".to_string()),
                title: Some("review".to_string()),
                runtime: "host".to_string(),
                workspace: "none".to_string(),
            }
        )]
    );
}

/// A send carries its delivery, text and id to the daemon, and says when the id was already recorded.
#[test]
fn a_send_carries_its_urgency_text_and_id_and_says_a_duplicate() {
    let writes = Writes::default();
    let ran = child_go(
        &writes,
        Format::Text,
        &[
            "send",
            "--session",
            "brisk-copper-moth",
            "steer",
            "look at main.rs",
            "--id",
            "m1",
        ],
    );
    assert!(ran.result.is_ok());
    assert_eq!(ran.out, "brisk-copper-moth: m1 recorded\n");
    assert_eq!(
        *writes.asked.lock().unwrap(),
        ["send brisk-copper-moth Steer look at main.rs Some(\"m1\")".to_string()]
    );
    let again = Writes {
        duplicate: true,
        ..Writes::default()
    };
    let ran = child_go(
        &again,
        Format::Text,
        &[
            "send",
            "--session",
            "brisk-copper-moth",
            "wake",
            "x",
            "--id",
            "m1",
        ],
    );
    assert_eq!(ran.out, "brisk-copper-moth: m1 already recorded\n");
}

/// A send the target's engine could not honour as asked says what it was lowered to; one it
/// honoured says nothing more.
#[test]
fn a_send_says_when_its_delivery_was_lowered() {
    let ran = child_go(
        &Writes::default(),
        Format::Text,
        &[
            "send",
            "--session",
            "brisk-copper-moth",
            "urgent",
            "stop",
            "--id",
            "m2",
        ],
    );
    assert_eq!(
        ran.out,
        "brisk-copper-moth: m2 recorded, lowered to steer\n"
    );
}

/// A send with no delivery is a usage error that names the four deliveries.
#[test]
fn a_send_with_no_delivery_is_a_usage_error_naming_the_four() {
    let command = Session::augment_args(Command::new("session")).no_binary_name(true);
    let refused = command
        .try_get_matches_from(["send", "--session", "brisk-copper-moth", "check the tests"])
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("wake, steer, urgent, interrupt"),
        "{refused}"
    );
}

/// Clear and close say what they did, and closing an already closed session says so, on its own line in text and as a note in JSON.
#[test]
fn a_clear_and_a_close_say_what_they_did_and_a_second_close_says_so() {
    let writes = Writes::default();
    let ran = child_go(&writes, Format::Text, &["clear", "brisk-copper-moth"]);
    assert_eq!(ran.out, "brisk-copper-moth: k1 recorded\n");
    let ran = child_go(&writes, Format::Text, &["close", "brisk-copper-moth"]);
    assert_eq!(ran.out, "brisk-copper-moth: closed\n");
    let again = Writes {
        duplicate: true,
        ..Writes::default()
    };
    let ran = child_go(&again, Format::Text, &["close", "brisk-copper-moth"]);
    assert_eq!(ran.out, "brisk-copper-moth: already closed\n");
    assert!(ran.notes.is_empty(), "said on its line");
    let ran = child_go(&again, Format::Json, &["close", "brisk-copper-moth"]);
    assert_eq!(ran.notes.len(), 1);
    assert_eq!(ran.notes[0].code, "session-cli-already-closed");
    let ran = child_go(&writes, Format::Json, &["close", "brisk-copper-moth"]);
    assert!(ran.notes.is_empty(), "closed now");
    let ran = child_go(
        &again,
        Format::Json,
        &["send", "--session", "brisk-copper-moth", "wake", "x"],
    );
    assert!(ran.notes.is_empty(), "no close");
}

/// A child verb the daemon refuses fails with that refusal's code and refused exit.
#[test]
fn a_refused_child_verb_fails_as_its_refusal_says() {
    struct Refusing;
    impl daemon_api_client::ChildWrites for Refusing {
        async fn launch(
            &self,
            _: &daemon_api_client::Launch,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
        async fn send_as(
            &self,
            _: &str,
            _: sessions_application::Delivery,
            _: &str,
            _: Option<&str>,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            Err(daemon_api_client::CallError::Refused(
                daemon_api_client::Rejection::Api(
                    daemon_api_client::ApiRejection::SessionNotFound {
                        name: "brisk-copper-moth".to_string(),
                    },
                ),
            ))
        }
        async fn clear(
            &self,
            _: &str,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
        async fn close(
            &self,
            _: &str,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
        async fn stop(
            &self,
            _: &str,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
        async fn restart(
            &self,
            _: &str,
            _: &str,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
        async fn keep(
            &self,
            _: &str,
            _: bool,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
        async fn title(
            &self,
            _: &str,
            _: &str,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
        async fn retitle(
            &self,
            _: &str,
        ) -> Result<daemon_api_client::Written, daemon_api_client::CallError> {
            unreachable!()
        }
    }
    let command = parsed(&[
        "send",
        "--session",
        "brisk-copper-moth",
        "wake",
        "one more thing",
    ]);
    let mut out = Vec::new();
    let failed = crate::child(
        &command,
        &Refusing,
        &crate::speaker(Format::Text),
        (&mut out, &mut Vec::new()),
    )
    .unwrap_err();
    assert_eq!(failed.failure.exit, Exit::REFUSED);
    assert_eq!(
        failed.failure.cause.code(),
        "daemon-api-contract-session-not-found"
    );
}

/// `session stop` asks the child's run to stop and leaves the child open; stopping a run already stopped or ended says so.
#[test]
fn a_stop_stops_the_childs_run_and_says_so() {
    let writes = Writes::default();
    let ran = child_go(&writes, Format::Text, &["stop", "quiet-silver-fern"]);
    assert_eq!(ran.out, "quiet-silver-fern: its run asked to stop\n");
    assert_eq!(*writes.asked.lock().unwrap(), ["stop quiet-silver-fern"]);
    let again = Writes {
        duplicate: true,
        ..Writes::default()
    };
    let ran = child_go(&again, Format::Text, &["stop", "quiet-silver-fern"]);
    assert_eq!(ran.out, "quiet-silver-fern: no run of it to stop\n");
    let ran = child_go(&writes, Format::Json, &["stop", "quiet-silver-fern"]);
    assert!(
        ran.out.contains("projects/"),
        "the session as json: {}",
        ran.out
    );
}

/// `session restart` asks the session to restart its engine with resume once its turn ends, and says so when one is already owed.
#[test]
fn a_restart_asks_the_session_and_says_so() {
    let writes = Writes::default();
    let ran = child_go(&writes, Format::Text, &["restart", "quiet-silver-fern"]);
    assert_eq!(
        ran.out,
        "quiet-silver-fern: a restart asked: its engine is restarted, resuming its conversation, once its turn ends\n"
    );
    assert_eq!(
        *writes.asked.lock().unwrap(),
        ["restart quiet-silver-fern \"\""]
    );
    let noted = child_go(
        &writes,
        Format::Text,
        &["restart", "quiet-silver-fern", "--note", "new context"],
    );
    assert!(noted.result.is_ok());
    assert_eq!(
        writes.asked.lock().unwrap()[1],
        "restart quiet-silver-fern \"new context\""
    );
    let again = Writes {
        duplicate: true,
        ..Writes::default()
    };
    let ran = child_go(&again, Format::Text, &["restart", "quiet-silver-fern"]);
    assert_eq!(ran.out, "quiet-silver-fern: a restart is asked already\n");
    let ran = child_go(&writes, Format::Json, &["restart", "quiet-silver-fern"]);
    assert!(
        ran.out.contains("projects/"),
        "the session as json: {}",
        ran.out
    );
}

/// Reads and shows are not child verbs, while close is.
#[test]
fn only_the_four_child_verbs_are_child_verbs() {
    assert!(!crate::is_child(&parsed(&["list"])));
    assert!(!crate::is_child(&parsed(&["show", "x"])));
    assert!(crate::is_child(&parsed(&["close", "x"])));
}

/// A launch refused for the plan's fatal findings lists each of them, with its remedy as the fix, beside the summary.
#[test]
fn a_launch_refused_for_fatal_findings_lists_them() {
    let error = daemon_api_client::CallError::Refused(daemon_api_client::Rejection::Runs(
        daemon_api_client::RunRejection::LaunchRefused {
            refusals: Vec::new(),
            fatal_findings: 2,
            findings: vec![
                daemon_api_client::LaunchFinding {
                    text: "failed to load bundle \"hub/demo\"".to_string(),
                    remedy: "run `ctxloom deps pull`".to_string(),
                    finding: Default::default(),
                },
                daemon_api_client::LaunchFinding {
                    text: "second".to_string(),
                    remedy: String::new(),
                    finding: Default::default(),
                },
            ],
        },
    ));
    let failure = crate::run::call_failure(error);
    let said: Vec<String> = failure
        .failure
        .refusals
        .iter()
        .map(|r| r.code().to_string())
        .collect();
    assert_eq!(said, ["runs-fatal-finding", "runs-fatal-finding-said"]);
}

/// A fatal finding that carries its typed cause is listed as that cause (its
/// code, for the catalog to render), the English only for one that does not.
#[test]
fn a_launch_refused_for_a_finding_with_its_cause_lists_the_cause() {
    let error = daemon_api_client::CallError::Refused(daemon_api_client::Rejection::Runs(
        daemon_api_client::RunRejection::LaunchRefused {
            refusals: Vec::new(),
            fatal_findings: 1,
            findings: vec![daemon_api_client::LaunchFinding {
                text: "failed to load bundle".to_string(),
                remedy: String::new(),
                finding: Some(daemon_api_client::RunDiagnostic {
                    code: "library-bundle-unloaded".to_string(),
                    args: Vec::new(),
                }),
            }],
        },
    ));
    let failure = crate::run::call_failure(error);
    let said: Vec<String> = failure
        .failure
        .refusals
        .iter()
        .map(|r| r.code().to_string())
        .collect();
    assert_eq!(said, ["library-bundle-unloaded"]);
}

// ------------------------------------------------- the served ctxloom.v2 message

use daemon_proto::v2;

/// The one document `ran` printed is the `ctxloom.v2` message `V` of `served`.
fn prints_served<V>(ran: &Ran, served: &V::V1)
where
    V: daemon_proto::Lifts + daemon_proto::SchemaName + serde::Serialize,
    V::V1: Clone,
{
    crate::assert_prints_served::<V>(&ran.out, served);
}

/// A listing, a bare `session` and a search all print the served `ListSessionsResponse` as a `ctxloom.v2` message.
#[test]
fn a_listing_and_a_search_print_the_served_list_sessions_response() {
    let reads = Reads {
        sessions: vec![session("amber-swift-owl", v1::session::State::Ended)],
        ..Reads::default()
    };
    let served = v1::ListSessionsResponse {
        sessions: reads.sessions.clone(),
        ..v1::ListSessionsResponse::default()
    };
    for words in [&["list"][..], &[]] {
        let ran = read_go(&reads, Format::Json, words);
        assert!(ran.result.is_ok(), "{words:?}");
        prints_served::<v2::ListSessionsResponse>(&ran, &served);
    }
    // A search is answered as a listing: the client's one message for both.
    let ran = read_go(&reads, Format::Json, &["list", "lockfile"]);
    prints_served::<v2::ListSessionsResponse>(&ran, &served);
}

/// `show` prints the served session as a `ctxloom.v2` message.
#[test]
fn show_prints_the_served_session() {
    let mut s = session("amber-swift-owl", v1::session::State::Live);
    s.title = "the auth refactor".to_string();
    let reads = Reads {
        sessions: vec![s.clone()],
        ..Reads::default()
    };
    let ran = read_go(&reads, Format::Json, &["show", "amber-swift-owl"]);
    prints_served::<v2::GetSessionResponse>(&ran, &s);
}

/// `worktrees list` prints the served `ListWorktreesResponse` as a `ctxloom.v2` message.
#[test]
fn worktrees_print_the_served_list_worktrees_response() {
    let reads = Reads {
        worktrees: vec![checkout("amber-quiet-heron", "clean", "reapable", "")],
        ..Reads::default()
    };
    let served = v1::ListWorktreesResponse {
        worktrees: reads.worktrees.clone(),
        ..v1::ListWorktreesResponse::default()
    };
    let ran = read_go(&reads, Format::Json, &["worktrees", "list"]);
    prints_served::<v2::ListWorktreesResponse>(&ran, &served);
}

/// The transcript listing prints the served sessions as a `ctxloom.v2` message, narrowed to one session when `--session` names it.
#[test]
fn the_transcript_listing_prints_the_served_list_sessions_response() {
    let reads = listed_with_transcripts();
    let served = v1::ListSessionsResponse {
        sessions: reads.sessions.clone(),
        ..v1::ListSessionsResponse::default()
    };
    let ran = read_go(&reads, Format::Json, &["transcript", "list", "--all"]);
    prints_served::<v2::ListSessionsResponse>(&ran, &served);
    // Restricted to one session, the message holds that session alone.
    let ran = read_go(
        &reads,
        Format::Json,
        &["transcript", "list", "--session", "amber-swift-owl"],
    );
    let one = v1::ListSessionsResponse {
        sessions: vec![reads.sessions[0].clone()],
        ..v1::ListSessionsResponse::default()
    };
    prints_served::<v2::ListSessionsResponse>(&ran, &one);
}

/// `transcript show` prints each served log entry as its own `ctxloom.v2.LogEntry` document.
#[test]
fn transcript_show_prints_each_served_log_entry_as_a_document() {
    let entries = vec![prompt("p1", "What now?"), words("m", 0, "This.")];
    let fake = Fake {
        transcript: entries.clone(),
    };
    let ran = shown(
        &fake,
        Format::Json,
        &["transcript", "show", "amber-swift-owl"],
    );
    let lines: Vec<&str> = ran.out.lines().collect();
    assert_eq!(lines.len(), entries.len());
    // The entries as the served transcript's `ctxloom.v2` form has them.
    let transcript = <v2::GetTranscriptResponse as daemon_proto::Lifts>::from_v1(v1::Transcript {
        entries,
        ..v1::Transcript::default()
    })
    .expect("lifts to ctxloom.v2")
    .transcript
    .expect("the transcript")
    .entries;
    for (line, entry) in lines.into_iter().zip(&transcript) {
        let document: Value = serde_json::from_str(line).unwrap();
        assert_eq!(document["type"], "ctxloom.v2.LogEntry", "{line}");
        assert_eq!(document["value"], serde_json::to_value(entry).unwrap());
    }
}

/// A removal, previewed or applied, prints the served `DeleteSessionResponse` whole as a `ctxloom.v2` message.
#[test]
fn a_removal_prints_the_served_delete_session_response_whole() {
    for applied in [false, true] {
        let served = plan(applied);
        let words: &[&str] = match applied {
            true => &["remove", "--session", "amber-swift-owl", "--yes"],
            false => &["remove", "--session", "amber-swift-owl"],
        };
        let ran = destroy_go(&done_with(served.clone()), Format::Json, words);
        prints_served::<v2::DeleteSessionResponse>(&ran, &served);
    }
}

/// A refused removal still prints the served plan beside the failure.
#[test]
fn a_refused_removal_prints_the_served_plan_beside_its_failure() {
    let ran = destroy_go(
        &refused_with(Refusal::Retained {
            harp: "amber-swift-owl".to_string(),
            detail: "it ended an hour ago".to_string(),
        }),
        Format::Json,
        &["remove", "--session", "amber-swift-owl"],
    );
    assert!(ran.result.is_err());
    prints_served::<v2::DeleteSessionResponse>(&ran, &plan(false));
}

/// A sweep prints the served `SweepSessionsResponse` as a `ctxloom.v2` message.
#[test]
fn a_sweep_prints_the_served_sweep_sessions_response() {
    let daemon = swept(
        vec![row("plan-one", "purge", "planned", "", "")],
        v1::SweepCounts {
            planned: 1,
            ..v1::SweepCounts::default()
        },
    );
    let ran = destroy_go(&daemon, Format::Json, &["remove", "--older-than", "1d"]);
    prints_served::<v2::SweepSessionsResponse>(&ran, daemon.swept.as_ref().unwrap());
}

/// Every child verb prints the target's served session as a `ctxloom.v2` message.
#[test]
fn every_child_verb_prints_the_targets_served_session() {
    let writes = Writes::default();
    let served = session("brisk-copper-moth", v1::session::State::Live);
    for words in [
        &[
            "launch",
            "amber-quiet-heron",
            "--name",
            "brisk-copper-moth",
            "--runtime",
            "host",
            "--workspace",
            "none",
        ][..],
        &["send", "--session", "brisk-copper-moth", "wake", "x"],
        &["clear", "brisk-copper-moth"],
        &["close", "brisk-copper-moth"],
        &["stop", "brisk-copper-moth"],
        &["restart", "brisk-copper-moth"],
        &["keep", "brisk-copper-moth"],
        &["keep", "brisk-copper-moth", "--undo"],
        &["title", "brisk-copper-moth", "a title"],
        &["title", "brisk-copper-moth"],
    ] {
        let ran = child_go(&writes, Format::Json, words);
        assert!(ran.result.is_ok(), "{words:?}");
        prints_served::<v2::GetSessionResponse>(&ran, &served);
    }
}

/// The default build shows `session remove` and its sweep form, and refuses both before anything
/// is asked of the daemon: a typed diagnostic that names the verb, exit 48 (refused). A verb it
/// does not refuse is none.
#[test]
fn test_a_destroy_is_refused_in_the_default_build_with_a_typed_diagnostic() {
    for words in [
        vec!["remove", "--session", "amber-swift-owl", "--yes"],
        vec!["remove", "--older-than", "90d", "--yes"],
        vec!["remove", "--all"],
        vec!["remove"],
    ] {
        let refused = crate::not_in_this_build(&parsed(&words))
            .unwrap_or_else(|| panic!("{words:?} is refused"));
        assert_eq!(
            refused.failure.cause.code(),
            "session-cli-not-in-this-build",
            "{words:?}"
        );
        assert_eq!(refused.failure.exit, Exit::REFUSED, "{words:?}");
    }
    for words in [vec![], vec!["list"], vec!["show", "amber-swift-owl"]] {
        assert!(
            crate::not_in_this_build(&parsed(&words)).is_none(),
            "{words:?}"
        );
    }
}

/// The verb's help says it is not enabled in the default build, in the one text both builds carry:
/// in the line the `session` help lists it by, and in its own help.
#[test]
fn test_session_remove_help_says_it_exists_only_in_the_purge_build() {
    let disclaimer =
        "Not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`.";
    let noun = crate::noun();
    let remove = noun.find_subcommand("remove").expect("remove is shown");
    let about = remove.get_about().expect("it has help").to_string();
    assert!(about.contains(disclaimer.trim_end_matches('.')), "{about}");
    let after = remove
        .get_after_help()
        .expect("it has examples")
        .to_string();
    assert!(after.contains(disclaimer), "{after}");
}

// ----------------------------------------------------------------------- prune

fn pruned_row(harp: &str, verdict: &str, code: &str) -> v1::PrunedSession {
    v1::PrunedSession {
        name: format!("projects/calm-otter/sessions/{harp}"),
        harp: harp.to_string(),
        verdict: verdict.to_string(),
        code: code.to_string(),
        reason: if code.is_empty() {
            String::new()
        } else {
            "it has a run that has not ended".to_string()
        },
        events_destroyed: if verdict == "pruned" { 5 } else { 0 },
    }
}

fn pruning(rows: Vec<v1::PrunedSession>) -> Daemon {
    Daemon {
        pruned: Some(v1::PruneSessionsResponse { sessions: rows }),
        ..Daemon::default()
    }
}

/// `session prune` is a destroy, shown in both builds as `session remove` is.
#[test]
fn prune_is_a_destroy_verb() {
    assert!(crate::is_destroy(&parsed(&["prune"])));
    assert!(crate::is_destroy(&parsed(&["prune", "--all", "--yes"])));
    assert!(crate::noun().find_subcommand("prune").is_some());
}

/// The default build refuses `session prune` before anything is asked of the daemon, with the same
/// typed diagnostic as `remove`, naming the verb: exit 48 (refused).
#[test]
fn test_prune_is_refused_in_the_default_build_with_a_typed_diagnostic() {
    for words in [vec!["prune"], vec!["prune", "--all", "--yes"]] {
        let refused = crate::not_in_this_build(&parsed(&words))
            .unwrap_or_else(|| panic!("{words:?} is refused"));
        assert_eq!(
            refused.failure.cause.code(),
            "session-cli-not-in-this-build",
            "{words:?}"
        );
        assert_eq!(refused.failure.exit, Exit::REFUSED, "{words:?}");
        assert!(
            refused.failure.cause.to_string().contains("session prune"),
            "{words:?}: {}",
            refused.failure.cause
        );
    }
}

/// `session prune`'s help says it exists only in the purge build, in the line the `session` help
/// lists it by and in its own help.
#[test]
fn test_session_prune_help_says_it_exists_only_in_the_purge_build() {
    let disclaimer =
        "Not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`.";
    let noun = crate::noun();
    let prune = noun.find_subcommand("prune").expect("prune is shown");
    let about = prune.get_about().expect("it has help").to_string();
    assert!(about.contains(disclaimer.trim_end_matches('.')), "{about}");
    let after = prune.get_after_help().expect("it has examples").to_string();
    assert!(after.contains(disclaimer), "{after}");
}

/// Without --yes a prune reports each session whose directory is gone and names the command that
/// applies it; with sessions to prune, the preview would change something (exit 17).
#[test]
fn a_prune_without_yes_reports_and_names_the_apply() {
    let daemon = pruning(vec![pruned_row("gone-one", "planned", "")]);
    let ran = destroy_go(&daemon, Format::Text, &["prune"]);
    assert!(ran.out.contains("gone-one"), "{}", ran.out);
    assert!(ran.out.contains("planned"), "{}", ran.out);
    assert!(
        notice_command(&ran.notes).contains("ctxloom session prune --yes"),
        "{}",
        notice_command(&ran.notes)
    );
    assert!(ran.result.unwrap().would_change);
    assert_eq!(*daemon.prunes.borrow(), [(false, false)]);
}

/// With --yes, and --all for every project's, the daemon is asked to apply, and the session it
/// destroyed has its hold discarded.
#[test]
fn a_prune_with_yes_applies_and_discards_the_hold_of_each_session_it_destroyed() {
    let daemon = pruning(vec![pruned_row("gone-one", "pruned", "")]);
    let daemon = holding(daemon, "projects/calm-otter/sessions/gone-one", 2, 0);
    let ran = destroy_go(&daemon, Format::Text, &["prune", "--all", "--yes"]);
    assert!(ran.result.is_ok());
    assert_eq!(*daemon.prunes.borrow(), [(true, true)]);
    assert_eq!(
        *daemon.discarded.borrow(),
        ["projects/calm-otter/sessions/gone-one"]
    );
}

/// A session the daemon refused to prune ends the command in a coded refusal (exit 48), its
/// report printed first; a preview that only reports the refusal exits clean.
#[test]
fn a_prune_that_was_refused_a_session_ends_in_its_refusal() {
    let daemon = pruning(vec![pruned_row("busy-one", "refused", "prune-live-run")]);
    let ran = destroy_go(&daemon, Format::Text, &["prune", "--yes"]);
    assert!(ran.out.contains("prune-live-run"), "{}", ran.out);
    let failure = ran.result.unwrap_err();
    assert_eq!(failure.failure.cause.code(), "session-cli-prune-refused");
    assert_eq!(failure.failure.exit, Exit::REFUSED);
    let preview = destroy_go(&daemon, Format::Text, &["prune"]);
    assert!(preview.result.is_ok());
}

/// A prune in JSON is the daemon's answer as its proto3 JSON.
#[test]
fn a_prune_report_in_json_is_the_report() {
    let daemon = pruning(vec![pruned_row("gone-one", "pruned", "")]);
    let ran = destroy_go(&daemon, Format::Json, &["prune", "--yes"]);
    let served = daemon.pruned.clone().unwrap();
    prints_served::<v2::PruneSessionsResponse>(&ran, &served);
}
