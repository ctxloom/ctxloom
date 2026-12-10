//! `ctxloom deck`'s command line (DRAFT): the request it builds, the order of
//! its snapshot, and its loop over a daemon that comes and goes.

use std::cell::RefCell;
use std::collections::VecDeque;

use clap::FromArgMatches as _;
use daemon_proto::v1;
use presentation::Format;

use super::*;
use crate::tui::Look;

fn args(line: &[&str]) -> Deck {
    let matches = deck_noun()
        .try_get_matches_from(line)
        .expect("clap parses it");
    Deck::from_arg_matches(&matches).expect("it is a deck")
}

fn session(name: &str, agent: &str, engine: &str, started: i64) -> v1::Session {
    v1::Session {
        name: format!("projects/p/sessions/{name}"),
        agent: agent.to_string(),
        engine: engine.to_string(),
        start_time: Some(daemon_proto::google::protobuf::Timestamp {
            seconds: started,
            nanos: 0,
        }),
        ..v1::Session::default()
    }
}

fn names(sessions: &[v1::Session]) -> Vec<String> {
    sessions
        .iter()
        .map(|s| s.name.rsplit('/').next().unwrap().to_string())
        .collect()
}

/// A bare harp scopes the deck to that session of the current project, and a full resource name is used as given, with `--tree` asking for its subtree.
#[test]
fn a_scope_by_harp_is_that_session_of_the_project_and_by_full_name_is_as_named() {
    let deck = args(&["deck", "brisk-copper-moth"]);
    let request = deck.request("projects/calm", "projects/calm").unwrap();
    assert_eq!(request.parent, "projects/calm");
    assert_eq!(request.session, "projects/calm/sessions/brisk-copper-moth");
    assert!(!request.subtree);
    let deck = args(&["deck", "projects/api/sessions/steady-lunar-pike", "--tree"]);
    let request = deck.request("projects/calm", "projects/calm").unwrap();
    assert_eq!(request.session, "projects/api/sessions/steady-lunar-pike");
    assert_eq!(request.parent, "projects/api");
    assert!(request.subtree);
}

/// Each deck filter flag becomes the matching field of the watch request, and `--state` words map to the session states.
#[test]
fn filters_become_the_requests_and_states_are_words_of_the_listing() {
    let deck = args(&[
        "deck",
        "--state",
        "live",
        "--state",
        "ended",
        "--agent",
        "reviewer",
        "--agent",
        "fixer",
        "--profile",
        "p",
        "--tag",
        "t",
        "--engine",
        "opencode",
        "--owner",
        "amber-quiet-heron",
    ]);
    let request = deck.request("projects/calm", "projects/calm").unwrap();
    assert_eq!(
        request.states,
        vec![
            v1::session::State::Live as i32,
            v1::session::State::Ended as i32
        ]
    );
    assert_eq!(request.agents, vec!["reviewer", "fixer"]);
    assert_eq!(request.profiles, vec!["p"]);
    assert_eq!(request.tags, vec!["t"]);
    assert_eq!(request.engines, vec!["opencode"]);
    assert_eq!(request.owners, vec!["amber-quiet-heron"]);
}

/// One rule with `session list`: the ended are left out unless `--ended`.
#[test]
fn the_ended_flag_reaches_the_request_and_is_off_by_default() {
    let asked = |line: &[&str]| {
        args(line)
            .request("projects/calm", "projects/calm")
            .unwrap()
            .ended
    };
    assert!(!asked(&["deck"]));
    assert!(asked(&["deck", "--ended"]));
}

/// A `--state` word that is not a state is refused with the list of valid states, before any daemon is asked.
#[test]
fn a_state_that_is_none_is_refused_naming_the_states() {
    let failure = args(&["deck", "--state", "running"])
        .request("projects/calm", "projects/calm")
        .unwrap_err();
    assert_eq!(failure.failure.cause.code(), "session-cli-bad-state");
    let args = failure.failure.cause.args();
    assert!(
        args.iter().any(|(name, _)| *name == "states"),
        "the states are named: {args:?}"
    );
}

/// A one-session deck leaves the log to the daemon, while other scopes ask for a session's log only when `--log` names it.
#[test]
fn one_session_watches_carry_their_log_and_other_scopes_the_log_asked_for() {
    let one = args(&["deck", "brisk-copper-moth"])
        .request("projects/calm", "projects/calm")
        .unwrap();
    assert!(
        one.log_session.is_empty(),
        "the daemon logs a one-session scope itself"
    );
    let logged = args(&["deck", "--log", "brisk-copper-moth"])
        .request("projects/calm", "projects/calm")
        .unwrap();
    assert_eq!(
        logged.log_session,
        "projects/calm/sessions/brisk-copper-moth"
    );
}

/// Contradictory usage, such as `--tree` with no session, `--all` with a session or an unknown sort column, is refused before the daemon is contacted.
#[test]
fn usage_that_names_no_scope_is_refused_before_a_daemon_is_asked() {
    for (line, code) in [
        (
            vec!["deck", "--tree"],
            "session-cli-deck-tree-without-session",
        ),
        (
            vec!["deck", "brisk-copper-moth", "--all"],
            "session-cli-deck-all-with-session",
        ),
        (
            vec!["deck", "--sort", "mood"],
            "session-cli-deck-unknown-sort-column",
        ),
    ] {
        let refused = args(&line).usage().unwrap_err();
        assert_eq!(refused.failure.cause.code(), code, "{line:?}");
    }
}

/// A snapshot is ordered by the chosen sort column and direction, and by latest started when none is given.
#[test]
fn the_snapshot_is_ordered_by_the_sort_and_defaults_to_the_latest_started() {
    let mut sessions = vec![
        session("brisk-copper-moth", "reviewer", "claude-code", 10),
        session("quiet-silver-fern", "fixer", "opencode", 20),
    ];
    let sorted = |sort: Option<&str>, sessions: &[v1::Session]| {
        let mut sessions = sessions.to_vec();
        Sort::of(sort).unwrap().order(&mut sessions);
        names(&sessions)
    };
    assert_eq!(
        sorted(None, &sessions),
        ["quiet-silver-fern", "brisk-copper-moth"]
    );
    assert_eq!(
        sorted(Some("started:asc"), &sessions),
        ["brisk-copper-moth", "quiet-silver-fern"]
    );
    assert_eq!(
        sorted(Some("name"), &sessions),
        ["brisk-copper-moth", "quiet-silver-fern"]
    );
    assert_eq!(
        sorted(Some("name:desc"), &sessions),
        ["quiet-silver-fern", "brisk-copper-moth"]
    );
    assert_eq!(
        sorted(Some("agent"), &sessions),
        ["quiet-silver-fern", "brisk-copper-moth"]
    );
    assert_eq!(
        sorted(Some("engine:desc"), &sessions),
        ["quiet-silver-fern", "brisk-copper-moth"]
    );
    sessions.reverse();
    assert_eq!(
        sorted(None, &sessions),
        ["quiet-silver-fern", "brisk-copper-moth"]
    );
}

/// A source whose daemon is not there for the first `absent` opens, then
/// serves each feed in turn.
struct NoAnswers;

impl crate::DeckAnswers for NoAnswers {
    fn answer(&self, _: &v1::Approval, _: &str) -> Result<String, String> {
        Ok(String::new())
    }
}

struct Source {
    absent: RefCell<usize>,
    feeds: RefCell<VecDeque<Vec<Result<v1::TopEvent, ()>>>>,
    waits: RefCell<usize>,
}

struct Feed(VecDeque<Result<v1::TopEvent, ()>>);

impl DeckFeed for Feed {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        self.0.pop_front().map(|event| {
            event.map_err(|()| {
                fault(CliFault::Output {
                    ext_err_txt: "lost".into(),
                })
            })
        })
    }
}

impl DeckSource for Source {
    fn open(
        &self,
        _all: bool,
        make: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        make("projects/calm", "projects/calm")?;
        if *self.absent.borrow() > 0 {
            *self.absent.borrow_mut() -= 1;
            return Ok(None);
        }
        Ok(self
            .feeds
            .borrow_mut()
            .pop_front()
            .map(|events| Box::new(Feed(events.into())) as Box<dyn DeckFeed>))
    }

    fn wait(&self) {
        *self.waits.borrow_mut() += 1;
    }

    fn backoff(&self) -> daemon_api_client::Backoff {
        daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
    }
}

fn snapshot(sessions: Vec<v1::Session>) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Snapshot(v1::TopSnapshot {
            sessions,
            approvals: Vec::new(),
        })),
    }
}

fn lines(out: &[u8]) -> Vec<serde_json::Value> {
    String::from_utf8(out.to_vec())
        .unwrap()
        .lines()
        .map(|line| {
            let document: serde_json::Value =
                serde_json::from_str(line).expect("each line is one JSON object");
            assert_eq!(
                document["type"], "ctxloom.v2.WatchTopResponse",
                "{document}"
            );
            document["value"]["top_event"].clone()
        })
        .collect()
}

/// With no daemon serving, the deck says it is waiting once and keeps waiting until one serves, then prints the snapshot.
#[test]
fn with_no_daemon_it_says_waiting_once_and_waits_until_one_serves() {
    let source = Source {
        absent: RefCell::new(3),
        feeds: RefCell::new(VecDeque::from([vec![Ok(snapshot(Vec::new()))]])),
        waits: RefCell::new(0),
    };
    let mut out = Vec::new();
    deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut out,
    )
    .unwrap();
    let said = lines(&out);
    assert_eq!(said.len(), 2, "waiting once, then the snapshot: {said:?}");
    assert!(said[0].get("waiting").is_some(), "{:?}", said[0]);
    assert_eq!(said[1], serde_json::json!({"snapshot": {}}));
    assert_eq!(*source.waits.borrow(), 3);
}

/// A daemon lost mid-stream puts the deck back to waiting, and the next daemon's snapshot follows.
#[test]
fn a_daemon_lost_under_the_stream_puts_it_back_to_waiting_and_the_next_snapshot_follows() {
    let source = Source {
        absent: RefCell::new(0),
        feeds: RefCell::new(VecDeque::from([
            vec![Ok(snapshot(Vec::new())), Err(())],
            vec![Ok(snapshot(vec![session("a-b-c", "", "claude-code", 1)]))],
        ])),
        waits: RefCell::new(0),
    };
    let mut out = Vec::new();
    deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut out,
    )
    .unwrap();
    let said = lines(&out);
    let kinds: Vec<&str> = said
        .iter()
        .map(|line| line.as_object().unwrap().keys().next().unwrap().as_str())
        .collect();
    assert_eq!(kinds, ["snapshot", "waiting", "snapshot"], "{said:?}");
}

/// Nothing again is not said twice; a snapshot that has sessions but no
/// approvals, or approvals but no sessions, is not nothing.
#[test]
fn only_a_snapshot_of_neither_sessions_nor_approvals_is_nothing_said_once() {
    let said = |events: Vec<v1::TopEvent>| {
        let source = Source {
            absent: RefCell::new(0),
            feeds: RefCell::new(VecDeque::from([events.into_iter().map(Ok).collect()])),
            waits: RefCell::new(0),
        };
        let mut out = Vec::new();
        deck(
            &args(&["deck"]),
            &source,
            &NoAnswers,
            &crate::streaming_speaker(Format::Json),
            (true, DeckTerminal::Real, Look::default()),
            &mut out,
        )
        .unwrap();
        lines(&out).len()
    };
    assert_eq!(said(vec![snapshot(vec![]), snapshot(vec![])]), 1);
    let one = || snapshot(vec![session("a-b-c", "", "claude-code", 1)]);
    assert_eq!(said(vec![one(), one()]), 2);
    let approving = v1::TopEvent {
        event: Some(v1::top_event::Event::Snapshot(v1::TopSnapshot {
            sessions: Vec::new(),
            approvals: vec![Default::default()],
        })),
    };
    assert_eq!(said(vec![approving.clone(), approving]), 2);
}

/// When the daemon ends a watch the command finishes instead of reopening it.
#[test]
fn a_watch_that_ends_ends_the_command() {
    let source = Source {
        absent: RefCell::new(0),
        feeds: RefCell::new(VecDeque::from([vec![Ok(snapshot(Vec::new()))]])),
        waits: RefCell::new(0),
    };
    let mut out = Vec::new();
    deck(
        &args(&["deck", "calm-dusty-wren"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut out,
    )
    .unwrap();
    assert_eq!(lines(&out).len(), 1);
}

/// The snapshot goes out in the order the sort names, not in the order the daemon sent it.
#[test]
fn the_snapshot_is_printed_in_the_sorted_order() {
    let source = Source {
        absent: RefCell::new(0),
        feeds: RefCell::new(VecDeque::from([vec![Ok(snapshot(vec![
            session("brisk-copper-moth", "reviewer", "claude-code", 10),
            session("quiet-silver-fern", "fixer", "opencode", 20),
        ]))]])),
        waits: RefCell::new(0),
    };
    let mut out = Vec::new();
    deck(
        &args(&["deck", "--sort", "started:asc"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut out,
    )
    .unwrap();
    let said = lines(&out);
    assert!(said[0]["snapshot"]["sessions"][0]["name"]
        .as_str()
        .unwrap()
        .ends_with("brisk-copper-moth"));
}

/// Text output off a terminal is refused with an error that points at JSON, since text paints a screen.
#[test]
fn text_off_a_terminal_is_refused_naming_json() {
    let source = Source {
        absent: RefCell::new(0),
        feeds: RefCell::new(VecDeque::new()),
        waits: RefCell::new(0),
    };
    let refused = deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Text),
        (false, DeckTerminal::Real, Look::default()),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(
        refused.failure.cause.code(),
        "session-cli-deck-needs-terminal"
    );
}

/// A daemon that serves a watch which never speaks, and a command asked to
/// stop once it is open.
struct Silent {
    asked: RefCell<bool>,
}

struct Quiet;

impl DeckFeed for Quiet {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        None
    }

    fn within(&mut self, _: std::time::Duration) -> crate::Within {
        crate::Within::Idle
    }
}

impl DeckSource for Silent {
    fn open(
        &self,
        _all: bool,
        _make: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        *self.asked.borrow_mut() = true;
        Ok(Some(Box::new(Quiet)))
    }

    fn wait(&self) {}
    fn backoff(&self) -> daemon_api_client::Backoff {
        daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
    }

    fn stopped(&self) -> Option<Failure> {
        self.asked.borrow().then(|| {
            fault(CliFault::Output {
                ext_err_txt: "stopped".into(),
            })
        })
    }
}

/// A command asked to stop ends even when its watch stays silent.
#[test]
fn a_command_asked_to_stop_ends_though_its_watch_says_nothing() {
    let source = Silent {
        asked: RefCell::new(false),
    };
    let ended = deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(ended.failure.cause.code(), "session-cli-output");
}

/// A source that counts its opens and asks the command to stop once its
/// feeds have been idle `after` ticks in all.
struct Counting {
    opens: RefCell<usize>,
    ticks: std::rc::Rc<RefCell<usize>>,
    after: usize,
}

/// A watch that never speaks and, by default, is never opened again.
struct Mute(std::rc::Rc<RefCell<usize>>);

/// A watch that never speaks and asks to be opened again once idle.
struct Restless(std::rc::Rc<RefCell<usize>>);

impl DeckFeed for Restless {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        None
    }

    fn within(&mut self, _: std::time::Duration) -> crate::Within {
        *self.0.borrow_mut() += 1;
        crate::Within::Idle
    }

    fn reopened_when_idle(&self) -> bool {
        true
    }
}

/// A source whose every watch asks to be opened again once idle.
struct Reopening(Counting);

impl DeckSource for Reopening {
    fn open(
        &self,
        _all: bool,
        _make: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        *self.0.opens.borrow_mut() += 1;
        Ok(Some(Box::new(Restless(std::rc::Rc::clone(&self.0.ticks)))))
    }

    fn wait(&self) {}
    fn backoff(&self) -> daemon_api_client::Backoff {
        self.0.backoff()
    }

    fn stopped(&self) -> Option<Failure> {
        self.0.stopped()
    }
}

impl DeckFeed for Mute {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        None
    }

    fn within(&mut self, _: std::time::Duration) -> crate::Within {
        *self.0.borrow_mut() += 1;
        crate::Within::Idle
    }
}

impl DeckSource for Counting {
    fn open(
        &self,
        _all: bool,
        _make: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        *self.opens.borrow_mut() += 1;
        Ok(Some(Box::new(Mute(std::rc::Rc::clone(&self.ticks)))))
    }

    fn wait(&self) {}
    fn backoff(&self) -> daemon_api_client::Backoff {
        daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
    }

    fn stopped(&self) -> Option<Failure> {
        (*self.ticks.borrow() >= self.after).then(|| {
            fault(CliFault::Output {
                ext_err_txt: "stopped".into(),
            })
        })
    }
}

/// A watch is opened again after a silence only where it says so: one that
/// does not stays the one watch however long it is idle.
#[test]
fn a_watch_that_does_not_ask_to_be_reopened_is_never_opened_again_when_idle() {
    let source = Counting {
        opens: RefCell::new(0),
        ticks: std::rc::Rc::default(),
        after: REOPEN_AFTER_TICKS * 3,
    };
    deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(*source.opens.borrow(), 1);
}

/// A watch that asks for it is opened again once it has been idle
/// REOPEN_AFTER_TICKS ticks, and again after each such silence.
#[test]
fn a_watch_that_asks_to_be_reopened_is_opened_again_after_each_silence() {
    let source = Reopening(Counting {
        opens: RefCell::new(0),
        ticks: std::rc::Rc::default(),
        after: REOPEN_AFTER_TICKS * 3,
    });
    deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(*source.0.opens.borrow(), 3);
}

/// The JSON stream carries no colour escapes even when the terminal supports colour.
#[test]
fn test_the_json_stream_is_colour_free_even_where_the_terminal_has_colour() {
    let source = Source {
        absent: RefCell::new(0),
        feeds: RefCell::new(VecDeque::from([vec![Ok(snapshot(Vec::new()))]])),
        waits: RefCell::new(0),
    };
    let mut out = Vec::new();
    deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (
            true,
            DeckTerminal::Real,
            Look {
                colour: true,
                utf8: true,
                ahead: 0,
            },
        ),
        &mut out,
    )
    .unwrap();
    assert!(!out.contains(&0x1b), "{:?}", String::from_utf8_lossy(&out));
}

/// The deck watches every project by default, and only `--here` or a named session narrows it.
#[test]
fn test_top_watches_every_project_unless_asked_for_the_one_it_is_in_or_one_session() {
    assert!(args(&["deck"]).every());
    assert!(args(&["deck", "--all"]).every(), "--all stays accepted");
    assert!(!args(&["deck", "--here"]).every());
    assert!(!args(&["deck", "brisk-copper-moth"]).every());
    assert!(!args(&["deck", "projects/web/sessions/tidy-green-otter"]).every());
}

/// `--here` with a named session is a usage error, since the session already fixes the scope.
#[test]
fn test_here_with_a_session_is_a_usage_error() {
    let named = args(&["deck", "tidy-green-otter", "--here"])
        .usage()
        .unwrap_err();
    assert_eq!(
        named.failure.cause.code(),
        "session-cli-deck-all-with-session"
    );
}

/// Every item of the scripted-terminal test protocol sits behind the test-support gate, so the shipped binary has no stand-in terminal. A `compile_fail` doctest cannot pin this, because a workspace test build unifies `test-support` onto this crate, so this reads the source instead.
#[test]
fn test_the_scripted_terminal_seam_is_compiled_only_for_tests() {
    const GATE: &str = "#[cfg(any(test, feature = \"test-support\"))]";
    let seam: [(&str, &str, &[&str]); 3] = [
        (
            "deck.rs",
            include_str!("deck.rs"),
            &["Scripted,", "fn scripted("],
        ),
        (
            "screen_run.rs",
            include_str!("screen_run.rs"),
            &[
                "Line(String),",
                "fn resized(",
                "fn consumed(",
                "pub struct Frames<",
                "impl Display for Frames<",
            ],
        ),
        (
            "lib.rs",
            include_str!("lib.rs"),
            &["pub use screen_run::Frames;"],
        ),
    ];
    for (file, source, items) in seam {
        let lines: Vec<&str> = source.lines().map(str::trim).collect();
        for item in items {
            let at = lines
                .iter()
                .position(|line| line.starts_with(item) || line.contains(&format!(" {item}")))
                .unwrap_or_else(|| panic!("{file} has no item `{item}`"));
            assert_eq!(
                lines[at - 1], GATE,
                "{file}: `{item}` is the scripted terminal's and must sit behind the test-support gate"
            );
        }
    }
}

/// Each line is the served event as a `ctxloom.v2` message.
#[test]
fn each_line_is_the_served_event_as_a_v2_message() {
    let events = [
        snapshot(vec![session("a-b-c", "", "claude-code", 1)]),
        super::waiting(),
    ];
    let source = Source {
        absent: RefCell::new(0),
        feeds: RefCell::new(VecDeque::from([events.iter().cloned().map(Ok).collect()])),
        waits: RefCell::new(0),
    };
    let mut out = Vec::new();
    deck(
        &args(&["deck"]),
        &source,
        &NoAnswers,
        &crate::streaming_speaker(Format::Json),
        (true, DeckTerminal::Real, Look::default()),
        &mut out,
    )
    .unwrap();
    let out = String::from_utf8(out).unwrap();
    let printed: Vec<&str> = out.lines().collect();
    assert!(printed.len() >= events.len(), "{out}");
    for (line, event) in printed.into_iter().zip(&events) {
        crate::assert_prints_served::<daemon_proto::v2::WatchTopResponse>(line, event);
    }
}
