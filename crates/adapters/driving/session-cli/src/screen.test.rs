//! The screen's model: the frames it makes from what the watch said, and
//! what keys do to it.

use daemon_proto::v1;
use daemon_proto::v1::log_lifecycle::Kind;

use super::{Effect, Group, Key, Mark, Screen, Tone, FAULT_UTF8, ICON_ASCII, ICON_UTF8, WAITING};
use crate::deck::Sort;

fn session(harp: &str, owner: &str, agent: &str, started: i64) -> v1::Session {
    v1::Session {
        name: format!("projects/p/sessions/{harp}"),
        owner: match owner {
            "" => String::new(),
            owner => format!("projects/p/sessions/{owner}"),
        },
        agent: agent.to_string(),
        engine: "claude-code".to_string(),
        state: v1::session::State::Live as i32,
        start_time: Some(started)
            .map(|seconds| daemon_proto::google::protobuf::Timestamp { seconds, nanos: 0 }),
        ..v1::Session::default()
    }
}

fn ask(name: &str, child: &str) -> v1::Approval {
    v1::Approval {
        name: format!("projects/p/approvals/{name}"),
        child: format!("projects/p/sessions/{child}"),
        tool_name: "Bash".to_string(),
        input_excerpt: "rm -rf build/".to_string(),
        state: "waiting".to_string(),
        options: ["allow-once", "allow-session", "allow-always", "deny"]
            .map(|id| v1::ApprovalOption {
                id: id.to_string(),
                kind: if id == "allow-always" {
                    "allow_always"
                } else {
                    "allow_once"
                }
                .to_string(),
                label: String::new(),
                rule: String::new(),
            })
            .to_vec(),
        ..v1::Approval::default()
    }
}

fn snapshot(sessions: Vec<v1::Session>, approvals: Vec<v1::Approval>) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Snapshot(v1::TopSnapshot {
            sessions,
            approvals,
        })),
    }
}

fn tree() -> Screen {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![
            session("amber-quiet-heron", "", "", 10),
            session("brisk-copper-moth", "amber-quiet-heron", "reviewer", 20),
            session("quiet-silver-fern", "brisk-copper-moth", "fixer", 30),
        ],
        vec![ask("ask-a", "brisk-copper-moth")],
    ));
    // The bell for the asks waiting at open is the open test's to take.
    screen.take_bell();
    screen
}

/// A screen with two live sessions and one ask on a session the watch's
/// filters leave out of the table.
fn with_hidden_ask() -> Screen {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![
            session("amber-quiet-heron", "", "", 10),
            session("brisk-copper-moth", "amber-quiet-heron", "reviewer", 20),
        ],
        vec![ask("ask-h", "title-copper-moth")],
    ));
    screen
}

fn names(screen: &Screen) -> Vec<String> {
    screen
        .frame()
        .rows
        .iter()
        .map(|row| {
            row.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

/// Before any daemon serves, the frame has no rows and says it is waiting.
#[test]
fn before_a_daemon_serves_the_frame_has_no_row_and_says_it_waits() {
    let mut screen = Screen::new("this project", None);
    assert!(!screen.ready());
    screen.wait();
    assert!(screen.ready());
    let frame = screen.frame();
    assert!(frame.rows.is_empty());
    assert!(frame.status.iter().any(|line| line == WAITING));
}

/// A snapshot ends the waiting and fills the table with its columns.
#[test]
fn a_snapshot_ends_the_waiting_and_fills_the_table() {
    let screen = tree();
    let frame = screen.frame();
    assert!(!frame.status.iter().any(|line| line == WAITING));
    assert_eq!(frame.rows.len(), 3);
    assert_eq!(
        frame.columns.split_whitespace().collect::<Vec<_>>(),
        ["NAME", "STATE", "AGENT", "HARP"]
    );
}

/// Children sit under their owner, indented by depth, and only the first row starts marked as selected.
#[test]
fn children_sit_under_their_owner_indented_and_the_first_row_is_marked() {
    let text = tree().frame().text();
    let rows: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("-") && !l.starts_with("highlighted"))
        .collect();
    assert!(rows[0].starts_with("> amber-quiet-heron"), "{text}");
    assert!(rows[1].starts_with("    brisk-copper-moth"), "{text}");
    assert!(rows[2].starts_with("      quiet-silver-fern"), "{text}");
    assert_eq!(
        text.lines().filter(|l| l.starts_with("> ")).count(),
        1,
        "{text}"
    );
    assert!(text.ends_with("---\n"));
}

/// A session with an ask waiting shows the ask state in place of its own state word.
#[test]
fn a_row_with_an_ask_waiting_is_in_the_ask_state_instead_of_its_own() {
    let frame = tree().frame();
    let ask = format!("{ICON_ASCII} ASK");
    assert!(frame.rows[1].contains(&ask), "{}", frame.rows[1]);
    assert!(!frame.rows[1].contains("live"), "{}", frame.rows[1]);
    assert!(frame.rows[0].contains("live"), "{}", frame.rows[0]);
    assert!(!frame.rows[0].contains("ASK"), "{}", frame.rows[0]);
}

/// The ask state says how many asks wait once more than one does.
#[test]
fn test_the_ask_state_says_the_count_when_more_than_one_waits() {
    let mut screen = tree();
    screen.apply(asked("ask-b", "brisk-copper-moth"));
    let frame = screen.frame();
    assert!(
        frame.rows[1].contains(&format!("{ICON_ASCII} ASK x2")),
        "{}",
        frame.rows[1]
    );
}

/// Moving down selects the next row, and the asks section follows it, listing the ask and its numbered options.
#[test]
fn moving_down_selects_the_next_row_and_the_asks_section_follows() {
    let mut screen = tree();
    assert_eq!(screen.key(Key::Down), None);
    let text = screen.frame().text();
    assert!(text.contains("--- asks of brisk-copper-moth"), "{text}");
    assert!(text.contains("ask-a Bash rm -rf build/"), "{text}");
    for option in [
        "1 allow-once",
        "2 allow-session",
        "3 allow-always",
        "4 deny",
    ] {
        assert!(text.contains(option), "{option} in {text}");
    }
    screen.key(Key::Down);
    assert!(screen
        .frame()
        .text()
        .contains("--- asks of quiet-silver-fern"));
}

/// A digit in the focused asks pane chooses that numbered option of the ask.
#[test]
fn a_digit_in_the_asks_chooses_that_option_of_the_ask() {
    let mut screen = tree();
    screen.key(Key::Down);
    screen.key(Key::Tab);
    let effect = screen.key(Key::Digit(4));
    assert_eq!(
        effect,
        Some(Effect::Choose {
            ask: Box::new(ask("ask-a", "brisk-copper-moth")),
            option: "deny".to_string()
        })
    );
}

/// A digit for an ask that was settled meanwhile chooses nothing and says how it was settled.
#[test]
fn a_digit_for_an_ask_settled_meanwhile_says_how_it_was_settled() {
    let mut screen = tree();
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalSettled(
            v1::TopApprovalSettled {
                approval: Some(v1::Approval {
                    state: "answered".to_string(),
                    option: "deny".to_string(),
                    ..ask("ask-a", "brisk-copper-moth")
                }),
            },
        )),
    });
    screen.key(Key::Down);
    assert_eq!(screen.key(Key::Digit(1)), None);
    let text = screen.frame().text();
    assert!(text.contains("already settled, answered (deny)"), "{text}");
}

/// A digit beyond the ask's options chooses nothing.
#[test]
fn a_digit_past_the_options_chooses_nothing() {
    let mut screen = tree();
    screen.key(Key::Down);
    assert_eq!(screen.key(Key::Digit(9)), None);
}

/// `allow-always` is chosen like any other option and asks no confirmation first.
#[test]
fn allow_always_is_chosen_like_any_option_and_asks_nothing_first() {
    let mut screen = tree();
    screen.key(Key::Down);
    screen.key(Key::Tab);
    assert_eq!(
        screen.key(Key::Digit(3)),
        Some(Effect::Choose {
            ask: Box::new(ask("ask-a", "brisk-copper-moth")),
            option: "allow-always".to_string()
        })
    );
    assert!(!screen.frame().text().contains("[y/N]"));
}

/// A `y` with no confirmation open does nothing.
#[test]
fn y_with_no_confirmation_open_answers_nothing() {
    let mut screen = tree();
    assert_eq!(screen.key(Key::Char('y')), None);
}

/// A settled ask is shown as settled with its option and no longer counts as waiting, so the row returns to its own state.
#[test]
fn a_settled_ask_is_shown_settled_and_no_longer_counted() {
    let mut screen = tree();
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalSettled(
            v1::TopApprovalSettled {
                approval: Some(v1::Approval {
                    state: "answered".to_string(),
                    option: "allow-once".to_string(),
                    ..ask("ask-a", "brisk-copper-moth")
                }),
            },
        )),
    });
    screen.key(Key::Down);
    let text = screen.frame().text();
    assert!(text.contains("answered allow-once"), "{text}");
    let row = &screen.frame().rows[1];
    assert!(row.contains("live") && !row.contains("ASK"), "{row}");
}

/// A typed filter narrows the rows and the header names it; an empty one widens them again.
#[test]
fn a_filter_typed_narrows_the_rows_and_an_empty_one_widens_them() {
    let mut screen = tree();
    screen.key(Key::Char('f'));
    screen.key(Key::Text("agent=reviewer".to_string()));
    assert_eq!(names(&screen), ["brisk-copper-moth"]);
    assert!(screen.frame().header.contains("agent=reviewer"));
    screen.key(Key::Char('f'));
    screen.key(Key::Text(String::new()));
    assert_eq!(names(&screen).len(), 3);
}

fn filtered_by_state(value: &str) -> Vec<String> {
    use v1::session::Activity;
    let mut screen = screen_of(
        vec![
            active(session("amber-quiet-heron", "", "", 10), Activity::Working),
            active(session("brisk-copper-moth", "", "", 10), Activity::Idle),
            session("quiet-silver-fern", "", "", 10),
        ],
        vec![],
    );
    screen.key(Key::Char('f'));
    screen.key(Key::Text(format!("state={value}")));
    names(&screen)
}

/// A `state=working` or `state=idle` filter picks live sessions by their activity.
#[test]
fn a_state_filter_of_working_or_idle_selects_live_sessions_by_their_activity() {
    assert_eq!(filtered_by_state("working"), ["amber-quiet-heron"]);
    assert_eq!(filtered_by_state("idle"), ["brisk-copper-moth"]);
}

/// A `state=live` filter selects every live session whatever its activity.
#[test]
fn a_state_filter_of_live_selects_every_live_session() {
    assert_eq!(filtered_by_state("live").len(), 3);
}

/// A filter typed key by key takes effect when Enter ends it.
#[test]
fn a_filter_typed_key_by_key_ends_on_enter() {
    let mut screen = tree();
    screen.key(Key::Char('f'));
    for c in "agent=fixer".chars() {
        screen.key(Key::Char(c));
    }
    screen.key(Key::Enter);
    assert_eq!(names(&screen), ["quiet-silver-fern"]);
}

/// `s` switches to a flat sort by the next column, dropping the tree indent, and `r` reverses it.
#[test]
fn s_sorts_flat_by_the_next_column_and_r_reverses_it() {
    let mut screen = tree();
    screen.key(Key::Char('s'));
    let flat = screen.frame().text();
    assert!(flat.contains("sort: name:asc"), "{flat}");
    assert_eq!(
        names(&screen),
        [
            "amber-quiet-heron",
            "brisk-copper-moth",
            "quiet-silver-fern"
        ]
    );
    assert!(screen.frame().rows.iter().all(|row| !row.starts_with(' ')));
    screen.key(Key::Char('r'));
    assert_eq!(names(&screen)[0], "quiet-silver-fern");
}

/// A sort given at the start orders the rows and is named in the header, and `r` reverses it.
#[test]
fn a_given_sort_orders_the_rows_and_the_header_names_it() {
    let mut screen = Screen::new("this project", Some(Sort::of(Some("agent")).unwrap()));
    screen.apply(snapshot(
        vec![
            session("brisk-copper-moth", "", "reviewer", 1),
            session("quiet-silver-fern", "", "fixer", 2),
        ],
        vec![],
    ));
    assert_eq!(names(&screen), ["quiet-silver-fern", "brisk-copper-moth"]);
    assert!(screen.frame().header.contains("agent:asc"));
    screen.key(Key::Char('r'));
    assert_eq!(names(&screen), ["brisk-copper-moth", "quiet-silver-fern"]);
}

/// The log lists the selected session's entries oldest first.
#[test]
fn the_log_section_lists_the_selected_sessions_entries_oldest_first() {
    let mut screen = tree();
    screen.key(Key::Down);
    for kind in [Kind::Started, Kind::Exited] {
        screen.apply(lifecycle_log("brisk-copper-moth", kind));
    }
    let text = screen.frame().text();
    let started = text.find("started").expect("started");
    let exited = text.find("run 1 ended").expect("exited");
    assert!(started < exited, "{text}");
}

/// A tool entry's result lines are lines of the log of their own.
#[test]
fn a_tools_result_lines_are_lines_of_the_log() {
    let mut screen = tree();
    screen.key(Key::Down);
    let mut entry = v1::LogEntry {
        entry: Some(v1::log_entry::Entry::Tool(v1::LogTool {
            name: "Bash".to_string(),
            ..v1::LogTool::default()
        })),
        ..v1::LogEntry::default()
    };
    entry
        .extra
        .insert("claude-code.summary".to_string(), "make".to_string());
    entry
        .extra
        .insert("claude-code.result".to_string(), "one\ntwo".to_string());
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::Log(v1::TopLog {
            session: "projects/p/sessions/brisk-copper-moth".to_string(),
            entry: Some(entry),
            ..v1::TopLog::default()
        })),
    });
    let log = screen.frame().log;
    assert_eq!(log.len(), 3, "{log:?}");
    assert!(log[0].ends_with("tool Bash: make"), "{log:?}");
    assert!(
        log[1].ends_with("  one") && !log[1].contains("tool"),
        "{log:?}"
    );
    assert!(log[2].ends_with("  two"), "{log:?}");
}

/// `q` quits.
#[test]
fn q_quits() {
    assert_eq!(tree().key(Key::Char('q')), Some(Effect::Quit));
}

/// The text seam names its keys: arrows, digits and letters, and none for an unknown word.
#[test]
fn the_seam_names_its_keys() {
    assert_eq!(Key::named("down"), Some(Key::Down));
    assert_eq!(Key::named("3"), Some(Key::Digit(3)));
    assert_eq!(Key::named("y"), Some(Key::Char('y')));
    assert_eq!(Key::named("what"), None);
}

fn removed(harp: &str, reason: v1::top_session_removed::Reason) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::SessionRemoved(
            v1::TopSessionRemoved {
                name: format!("projects/p/sessions/{harp}"),
                reason: reason as i32,
            },
        )),
    }
}

fn lifecycle_log(harp: &str, kind: Kind) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Log(v1::TopLog {
            session: format!("projects/p/sessions/{harp}"),
            entry: Some(v1::LogEntry {
                entry: Some(v1::log_entry::Entry::Lifecycle(v1::LogLifecycle {
                    kind: kind as i32,
                    run: 1,
                    cause: "runner-exit".to_string(),
                    engine: "claude-code".to_string(),
                    ..v1::LogLifecycle::default()
                })),
                ..v1::LogEntry::default()
            }),
            ..v1::TopLog::default()
        })),
    }
}

/// A selected row that leaves the view stays, marked ended, with its last log lines.
#[test]
fn test_the_selected_row_that_leaves_the_view_stays_marked_ended_with_its_last_words() {
    let mut screen = tree();
    screen.key(Key::Down);
    assert_eq!(screen.frame().asks_title, "--- asks of brisk-copper-moth");
    screen.apply(removed(
        "brisk-copper-moth",
        v1::top_session_removed::Reason::LeftFilter,
    ));
    screen.apply(lifecycle_log("brisk-copper-moth", Kind::Exited));
    let frame = screen.frame();
    let row = frame
        .rows
        .iter()
        .find(|row| row.contains("brisk-copper-moth"))
        .expect("the row stays while it is selected");
    assert!(row.contains("ended"), "{row}");
    assert_eq!(frame.log_title, "--- log of brisk-copper-moth");
    assert!(frame.log.iter().any(|line| line.contains("run 1 ended")));
}

/// A row that left the view goes once the selection moves off it.
#[test]
fn test_the_row_that_left_goes_when_the_selection_moves() {
    let mut screen = tree();
    screen.key(Key::Down);
    screen.apply(removed(
        "brisk-copper-moth",
        v1::top_session_removed::Reason::LeftFilter,
    ));
    screen.key(Key::Down);
    assert!(!names(&screen).contains(&"brisk-copper-moth".to_string()));
}

/// A row that leaves the view while another row is selected goes at once.
#[test]
fn test_a_row_that_leaves_while_another_is_selected_goes_at_once() {
    let mut screen = tree();
    screen.apply(removed(
        "brisk-copper-moth",
        v1::top_session_removed::Reason::LeftFilter,
    ));
    assert!(!names(&screen).contains(&"brisk-copper-moth".to_string()));
}

/// A destroyed session goes even while it is selected, since nothing of it remains to show.
#[test]
fn test_a_destroyed_session_goes_even_when_selected() {
    let mut screen = tree();
    screen.key(Key::Down);
    screen.apply(removed(
        "brisk-copper-moth",
        v1::top_session_removed::Reason::Destroyed,
    ));
    assert!(!names(&screen).contains(&"brisk-copper-moth".to_string()));
}

/// A lingering row that comes back live is not dropped when the selection moves off it.
#[test]
fn test_a_kept_row_that_comes_back_live_is_not_dropped_when_the_selection_moves() {
    let mut screen = tree();
    screen.key(Key::Down);
    screen.apply(removed(
        "brisk-copper-moth",
        v1::top_session_removed::Reason::LeftFilter,
    ));
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::SessionChanged(
            v1::TopSessionChanged {
                session: Some(session(
                    "brisk-copper-moth",
                    "amber-quiet-heron",
                    "reviewer",
                    20,
                )),
            },
        )),
    });
    screen.key(Key::Down);
    assert!(names(&screen).contains(&"brisk-copper-moth".to_string()));
}

fn asked(name: &str, child: &str) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalAsked(v1::TopApprovalAsked {
            approval: Some(ask(name, child)),
        })),
    }
}

/// A row with an ask waiting is marked for highlight and named in the text frame.
#[test]
fn test_a_row_with_an_ask_waiting_is_highlighted_and_named_in_the_text_frame() {
    let frame = tree().frame();
    assert_eq!(frame.alerts, [1]);
    let text = frame.text();
    assert!(
        text.lines().any(|l| l == "highlighted: brisk-copper-moth"),
        "{text}"
    );
}

/// No row is highlighted when no ask waits.
#[test]
fn test_no_row_is_highlighted_when_no_ask_waits() {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("amber-quiet-heron", "", "", 10)],
        vec![],
    ));
    let frame = screen.frame();
    assert!(frame.alerts.is_empty());
    assert!(!frame.text().contains("highlighted"));
}

/// The asks waiting in the opening snapshot ring the bell once.
#[test]
fn test_the_asks_waiting_at_open_ring_the_bell_once() {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 20)],
        vec![
            ask("ask-a", "brisk-copper-moth"),
            ask("ask-b", "brisk-copper-moth"),
        ],
    ));
    assert!(screen.take_bell());
    assert!(!screen.take_bell(), "taken once");
}

/// An opening snapshot with no ask waiting rings nothing.
#[test]
fn test_an_opening_snapshot_with_no_ask_rings_no_bell() {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 20)],
        vec![],
    ));
    assert!(!screen.take_bell());
}

/// The header says how many asks wait, though no row holds them.
#[test]
fn test_the_header_says_the_asks_waiting_whatever_the_rows() {
    let frame = with_hidden_ask().frame();
    assert!(frame.header.contains("1 ask waiting"), "{}", frame.header);
    assert!(frame
        .text()
        .lines()
        .next()
        .unwrap()
        .contains("1 ask waiting"));
    let mut two = with_hidden_ask();
    two.apply(asked("ask-i", "brisk-copper-moth"));
    assert!(two.frame().header.contains("2 asks waiting"));
}

/// No ask waiting, no count in the header.
#[test]
fn test_the_header_says_no_asks_when_none_wait() {
    let mut screen = tree();
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalSettled(
            v1::TopApprovalSettled {
                approval: Some(v1::Approval {
                    state: "answered".to_string(),
                    ..ask("ask-a", "brisk-copper-moth")
                }),
            },
        )),
    });
    assert!(!screen.frame().header.contains("waiting"));
}

/// An ask on a session the table does not hold is listed in the asks pane,
/// and the digit keys answer it from there.
#[test]
fn test_an_ask_of_a_session_outside_the_table_is_listed_and_answered() {
    let mut screen = with_hidden_ask();
    let text = screen.frame().text();
    assert!(text.contains("ask-h Bash rm -rf build/"), "{text}");
    assert!(text.contains("title-copper-moth"), "{text}");
    assert_eq!(screen.key(Key::Tab), None);
    assert!(screen.frame().asks_focused);
    assert_eq!(
        screen.key(Key::Digit(4)),
        Some(Effect::Choose {
            ask: Box::new(ask("ask-h", "title-copper-moth")),
            option: "deny".to_string()
        })
    );
}

/// The selected session's own asks come first, then the others', and the
/// cursor walks across both.
#[test]
fn test_the_cursor_walks_the_selected_sessions_asks_then_the_others() {
    let mut screen = tree();
    screen.apply(asked("ask-z", "title-copper-moth"));
    screen.key(Key::Down);
    screen.key(Key::Tab);
    screen.key(Key::Down);
    let Some(Effect::Choose { ask, .. }) = screen.key(Key::Digit(1)) else {
        panic!("no answer");
    };
    assert_eq!(ask.name, "projects/p/approvals/ask-z");
}

/// An ask waiting on a session that is not live still shows on its row.
#[test]
fn test_a_waiting_ask_shows_on_a_row_that_is_not_live() {
    let mut screen = Screen::new("this project", None);
    let mut ended = session("brisk-copper-moth", "", "", 20);
    ended.state = v1::session::State::Ended as i32;
    screen.apply(snapshot(
        vec![ended],
        vec![ask("ask-a", "brisk-copper-moth")],
    ));
    let frame = screen.frame();
    assert!(
        frame.rows[0].contains(&format!("{ICON_ASCII} ASK")),
        "{}",
        frame.rows[0]
    );
    assert_eq!(frame.alerts, [0]);
}

/// A new ask rings the bell once.
#[test]
fn test_a_new_ask_rings_the_bell_once() {
    let mut screen = tree();
    screen.apply(asked("ask-b", "quiet-silver-fern"));
    assert!(screen.take_bell());
    assert!(!screen.take_bell(), "taken once");
}

/// The same ask told again does not ring a second bell.
#[test]
fn test_the_same_ask_told_again_rings_no_second_bell() {
    let mut screen = tree();
    screen.apply(asked("ask-b", "quiet-silver-fern"));
    assert!(screen.take_bell());
    screen.apply(asked("ask-b", "quiet-silver-fern"));
    assert!(!screen.take_bell());
}

/// An ask the snapshot already held, told again as newly asked, rings no bell.
#[test]
fn test_an_ask_of_the_snapshot_told_again_as_asked_rings_no_bell() {
    let mut screen = tree();
    screen.apply(asked("ask-a", "brisk-copper-moth"));
    assert!(!screen.take_bell());
}

/// A snapshot after a reconnect rings no bell for the asks it holds.
#[test]
fn test_a_snapshot_after_a_reconnect_rings_no_bell_for_asks_it_holds() {
    let mut screen = tree();
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 20)],
        vec![
            ask("ask-a", "brisk-copper-moth"),
            ask("ask-c", "brisk-copper-moth"),
        ],
    ));
    assert!(!screen.take_bell());
}

/// The text frame says a bell in a line of its own.
#[test]
fn test_the_frame_says_a_bell_in_a_line_of_its_own() {
    let mut frame = tree().frame();
    assert!(!frame.text().lines().any(|l| l == "bell"));
    frame.bell = true;
    assert!(frame.text().lines().any(|l| l == "bell"));
}

/// The wide raised-hand icon takes two columns and the table's columns stay aligned.
#[test]
fn test_the_raised_hand_takes_two_columns_and_the_table_stays_aligned() {
    use ratatui::text::Span;
    let mut screen = Screen::new("this project", None).with_icon(ICON_UTF8);
    screen.apply(snapshot(
        vec![
            session("amber-quiet-heron", "", "", 10),
            session("brisk-copper-moth", "amber-quiet-heron", "reviewer", 20),
        ],
        vec![ask("ask-a", "brisk-copper-moth")],
    ));
    let frame = screen.frame();
    assert!(frame.rows[1].contains("\u{270b} ASK"), "{}", frame.rows[1]);
    let before = |line: &str, word: &str| Span::raw(&line[..line.find(word).expect(word)]).width();
    assert_eq!(
        before(&frame.rows[1], "reviewer"),
        before(&frame.columns, "AGENT"),
        "{frame:?}"
    );
}

/// The text seam uses the ASCII ask icon until a display chooses another.
#[test]
fn test_the_seam_icon_is_ascii_until_the_display_chooses_another() {
    let frame = tree().frame();
    assert!(frame.rows[1].contains("! ASK"), "{}", frame.rows[1]);
    assert!(frame.rows[1].is_ascii());
}

fn changed_at(mut session: v1::Session, seconds: i64) -> v1::Session {
    session.state_change_time =
        Some(daemon_proto::google::protobuf::Timestamp { seconds, nanos: 0 });
    session
}

fn screen_of(sessions: Vec<v1::Session>, asks: Vec<v1::Approval>) -> Screen {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(sessions, asks));
    screen
}

/// A row's state word is followed by the time since it last changed.
#[test]
fn test_the_state_is_followed_by_the_time_since_it_changed() {
    let mut screen = screen_of(
        vec![changed_at(session("amber-quiet-heron", "", "", 10), 1_000)],
        vec![],
    );
    screen.tick(1_000 + 3 * 60 + 20);
    let row = &screen.frame().rows[0];
    assert!(row.contains("live 3m"), "{row}");
}

fn active(mut session: v1::Session, activity: v1::session::Activity) -> v1::Session {
    session.activity = activity as i32;
    session
}

/// A live session says `working` or `idle` by its activity.
#[test]
fn test_a_live_session_says_working_or_idle_by_its_activity() {
    use v1::session::Activity;
    let screen = screen_of(
        vec![
            active(session("amber-quiet-heron", "", "", 10), Activity::Working),
            active(session("brisk-copper-moth", "", "", 10), Activity::Idle),
        ],
        vec![],
    );
    let rows = screen.frame().rows;
    assert!(rows[0].contains("working"), "{}", rows[0]);
    assert!(rows[1].contains("idle"), "{}", rows[1]);
}

/// The timer moves only with the screen's own clock, never the system's.
#[test]
fn test_the_timer_moves_with_the_screens_clock_and_never_with_the_system_s() {
    let mut screen = screen_of(
        vec![changed_at(session("amber-quiet-heron", "", "", 10), 1_000)],
        vec![],
    );
    screen.tick(1_012);
    assert!(screen.frame().rows[0].contains("live 12s"));
    screen.tick(1_000 + 2 * 3600 + 5);
    assert!(screen.frame().rows[0].contains("live 2h"));
}

/// A row the daemon gave no change time has no timer.
#[test]
fn test_a_row_the_daemon_gave_no_change_time_has_no_timer() {
    let mut screen = screen_of(vec![session("amber-quiet-heron", "", "", 10)], vec![]);
    screen.tick(5_000);
    let row = &screen.frame().rows[0];
    let words: Vec<&str> = row.split_whitespace().collect();
    assert_eq!(words, ["amber-quiet-heron", "live"], "{row}");
}

/// A change time later than the clock reads as zero seconds.
#[test]
fn test_a_change_time_after_the_clock_reads_zero_seconds() {
    let mut screen = screen_of(
        vec![changed_at(session("amber-quiet-heron", "", "", 10), 2_000)],
        vec![],
    );
    screen.tick(1_990);
    assert!(screen.frame().rows[0].contains("live 0s"));
}

/// The ask state carries the timer, with the count before it.
#[test]
fn test_the_ask_state_carries_the_timer_and_the_count_comes_first() {
    let mut screen = screen_of(
        vec![changed_at(
            session("brisk-copper-moth", "", "reviewer", 20),
            1_000,
        )],
        vec![ask("ask-a", "brisk-copper-moth")],
    );
    screen.tick(1_012);
    let ask = format!("{ICON_ASCII} ASK 12s");
    assert!(screen.frame().rows[0].contains(&ask));
    screen.apply(asked("ask-b", "brisk-copper-moth"));
    let two = format!("{ICON_ASCII} ASK x2 12s");
    assert!(screen.frame().rows[0].contains(&two));
}

/// An ended session says `ended` and the time since.
#[test]
fn test_an_ended_session_says_ended_and_its_time() {
    let mut ended = changed_at(session("amber-quiet-heron", "", "", 10), 1_000);
    ended.state = v1::session::State::Ended as i32;
    let mut screen = screen_of(vec![ended], vec![]);
    screen.tick(1_000 + 2 * 86_400 + 1);
    assert!(screen.frame().rows[0].contains("ended 2d"));
}

fn settle(screen: &mut Screen, name: &str, state: &str, option: &str, time: i64) {
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalSettled(
            v1::TopApprovalSettled {
                approval: Some(v1::Approval {
                    state: state.to_string(),
                    option: option.to_string(),
                    ask_time: Some(daemon_proto::google::protobuf::Timestamp {
                        seconds: time,
                        nanos: 0,
                    }),
                    input_excerpt: "a very long command ".repeat(20),
                    ..ask(name, "brisk-copper-moth")
                }),
            },
        )),
    });
}

/// A settled ask says its state right after its name, before the long excerpt, so a narrow terminal still shows it.
#[test]
fn a_settled_ask_says_its_state_right_after_its_name_before_the_excerpt() {
    let mut screen = tree();
    settle(&mut screen, "ask-a", "answered", "allow-once", 1);
    settle(&mut screen, "ask-b", "expired", "", 2);
    screen.key(Key::Down);
    let asks = screen.frame().asks;
    let a = asks.iter().find(|l| l.contains("ask-a")).unwrap();
    let b = asks.iter().find(|l| l.contains("ask-b")).unwrap();
    assert!(a.starts_with("  ask-a answered allow-once Bash "), "{a}");
    assert!(b.starts_with("  ask-b expired Bash "), "{b}");
    // Narrow: what a terminal keeps of the line still says the state.
    assert!(a.chars().take(40).collect::<String>().contains("answered"));
}

/// Only the last few settled asks stay in view beneath the waiting ones.
#[test]
fn only_the_last_few_settled_asks_stay_in_view_under_the_waiting_ones() {
    let mut screen = tree();
    for (n, name) in ["ask-1", "ask-2", "ask-3", "ask-4", "ask-5"]
        .iter()
        .enumerate()
    {
        settle(&mut screen, name, "answered", "deny", n as i64);
    }
    screen.key(Key::Down);
    let asks = screen.frame().asks;
    let named: Vec<&str> = ["ask-1", "ask-2", "ask-3", "ask-4", "ask-5"]
        .into_iter()
        .filter(|n| asks.iter().any(|l| l.contains(n)))
        .collect();
    assert_eq!(named, ["ask-3", "ask-4", "ask-5"], "{asks:?}");
}

/// The ask the digit keys answer is marked with an arrow, and the arrow moves with the cursor.
#[test]
fn the_ask_the_digit_keys_answer_is_marked_with_an_arrow() {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 10)],
        vec![
            ask("ask-a", "brisk-copper-moth"),
            ask("ask-b", "brisk-copper-moth"),
        ],
    ));
    screen.key(Key::Tab);
    let marked = |screen: &Screen| -> Vec<String> {
        screen
            .frame()
            .asks
            .into_iter()
            .filter(|l| l.starts_with('>'))
            .collect()
    };
    let first = marked(&screen);
    assert_eq!(first.len(), 1, "{first:?}");
    screen.key(Key::Down);
    let second = marked(&screen);
    assert_eq!(second.len(), 1);
    assert_ne!(first, second);
}

/// What an answer says is cleaned of newlines and control characters, so it cannot move the cursor or leave its line.
#[test]
fn what_an_answer_says_never_leaves_its_line_or_moves_the_cursor() {
    let mut screen = tree();
    screen.say("it failed\n  fix: do \u{1b}[2J this\tnow");
    let status = screen.frame().status;
    assert!(
        status.iter().all(|l| !l.chars().any(char::is_control)),
        "{status:?}"
    );
    assert!(status.iter().any(|l| l.contains("fix: do")), "{status:?}");
    let status = screen.frame().status;
    assert!(status.iter().all(|l| !l.contains('\n')), "{status:?}");
}

// What the display needs to paint, as facts of the frame: tones over spans
// of the lines, never a colour or an escape.

fn painted_with(line: &str, marks: &[Mark], tone: Tone) -> Vec<String> {
    marks
        .iter()
        .filter(|mark| mark.tone == tone)
        .map(|mark| line.chars().skip(mark.at).take(mark.len).collect())
        .collect()
}

/// A live row's state word is live-toned and its age is quiet.
#[test]
fn test_a_live_rows_state_word_is_live_and_its_age_is_quiet() {
    let mut screen = screen_of(
        vec![changed_at(session("amber-quiet-heron", "", "", 10), 1_000)],
        vec![],
    );
    screen.tick(1_000 + 3 * 60);
    let frame = screen.frame();
    let (row, marks) = (&frame.rows[0], &frame.row_marks[0]);
    assert_eq!(painted_with(row, marks, Tone::Live), ["live"], "{row}");
    assert_eq!(painted_with(row, marks, Tone::Quiet), ["3m"], "{row}");
}

/// An ended row's state is ended-toned, and a row without a timer has no quiet span.
#[test]
fn test_an_ended_rows_state_is_ended_toned_and_a_row_without_a_timer_has_no_quiet_span() {
    let mut ended = session("amber-quiet-heron", "", "", 10);
    ended.state = v1::session::State::Ended as i32;
    let frame = screen_of(vec![ended], vec![]).frame();
    let (row, marks) = (&frame.rows[0], &frame.row_marks[0]);
    assert_eq!(painted_with(row, marks, Tone::Ended), ["ended"], "{row}");
    assert!(painted_with(row, marks, Tone::Quiet).is_empty(), "{row}");
}

/// The ask state is ask-toned with its count, and its age is quiet.
#[test]
fn test_an_ask_state_is_ask_toned_with_its_count_and_its_age_quiet() {
    let mut screen = screen_of(
        vec![changed_at(
            session("brisk-copper-moth", "", "reviewer", 20),
            1_000,
        )],
        vec![ask("ask-a", "brisk-copper-moth")],
    );
    screen.apply(asked("ask-b", "brisk-copper-moth"));
    screen.tick(1_012);
    let frame = screen.frame();
    let (row, marks) = (&frame.rows[0], &frame.row_marks[0]);
    assert_eq!(
        painted_with(row, marks, Tone::Ask),
        [format!("{ICON_ASCII} ASK x2")],
        "{row}"
    );
    assert_eq!(painted_with(row, marks, Tone::Quiet), ["12s"], "{row}");
}

/// Each line has its own marks, and the text seam shows none of them, nor any escape.
#[test]
fn test_every_line_has_marks_of_its_own_and_the_text_seam_does_not_show_them() {
    let frame = tree().frame();
    assert_eq!(frame.row_marks.len(), frame.rows.len());
    assert_eq!(frame.asks.len(), frame.ask_marks.len());
    assert_eq!(frame.log.len(), frame.log_marks.len());
    assert_eq!(frame.status.len(), frame.status_marks.len());
    let text = frame.text();
    assert!(!text.contains('\u{1b}'), "{text}");
}

/// The asks cursor and option numbers carry the cursor tone.
#[test]
fn test_the_asks_cursor_and_option_numbers_are_cursor_toned() {
    let mut screen = tree();
    screen.key(Key::Down);
    let frame = screen.frame();
    let cursor: Vec<String> = frame
        .asks
        .iter()
        .zip(&frame.ask_marks)
        .flat_map(|(line, marks)| painted_with(line, marks, Tone::Cursor))
        .collect();
    assert_eq!(cursor, [">", "1", "2", "3", "4"], "{:?}", frame.asks);
}

/// A settled ask line is quiet from end to end.
#[test]
fn test_a_settled_ask_is_quiet_all_through() {
    let mut screen = screen_of(vec![session("brisk-copper-moth", "", "", 10)], vec![]);
    screen.apply(asked("ask-a", "brisk-copper-moth"));
    settle(&mut screen, "ask-a", "answered", "allow-once", 5);
    let frame = screen.frame();
    let at = frame
        .asks
        .iter()
        .position(|l| l.contains("answered"))
        .expect("a settled line");
    let (line, marks) = (&frame.asks[at], &frame.ask_marks[at]);
    assert_eq!(
        painted_with(line, marks, Tone::Quiet),
        std::slice::from_ref(line)
    );
}

/// A close confirmation prompt carries the strong tone.
#[test]
fn test_a_close_confirmation_prompt_is_strong() {
    let mut screen = tree();
    screen.key(Key::Down);
    screen.key(Key::Char('c'));
    let frame = screen.frame();
    let strong: Vec<String> = frame
        .status
        .iter()
        .zip(&frame.status_marks)
        .flat_map(|(line, marks)| painted_with(line, marks, Tone::Strong))
        .collect();
    assert_eq!(
        strong,
        ["close brisk-copper-moth? [y/N]"],
        "{:?}",
        frame.status
    );
}

fn logged(entry: v1::log_entry::Entry, extra: &[(&str, &str)]) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Log(v1::TopLog {
            session: "projects/p/sessions/brisk-copper-moth".to_string(),
            time: Some(daemon_proto::google::protobuf::Timestamp {
                seconds: 3_661,
                nanos: 0,
            }),
            entry: Some(v1::LogEntry {
                entry: Some(entry),
                extra: extra
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                ..v1::LogEntry::default()
            }),
        })),
    }
}

fn log_of(events: Vec<v1::TopEvent>) -> super::Frame {
    let mut screen = tree();
    screen.key(Key::Down);
    for event in events {
        screen.apply(event);
    }
    screen.frame()
}

fn tool(status: Option<v1::log_tool::Status>) -> v1::log_entry::Entry {
    v1::log_entry::Entry::Tool(v1::LogTool {
        name: "Bash".to_string(),
        status: status.map(|s| s as i32),
        ..v1::LogTool::default()
    })
}

/// A log line's clock is quiet and its words take the tone of their entry.
#[test]
fn test_a_log_lines_clock_is_quiet_and_its_words_take_the_entrys_tone() {
    use v1::log_entry::Entry;
    let frame = log_of(vec![
        logged(
            Entry::Prompt(v1::LogPrompt {
                text: "fix it".to_string(),
                ..v1::LogPrompt::default()
            }),
            &[],
        ),
        logged(tool(None), &[("claude-code.summary", "make")]),
        logged(Entry::TurnEnd(v1::LogTurnEnd::default()), &[]),
        logged(
            Entry::Words(v1::LogWords {
                text: "done".to_string(),
                ..v1::LogWords::default()
            }),
            &[],
        ),
    ]);
    let toned = |i: usize, tone: Tone| painted_with(&frame.log[i], &frame.log_marks[i], tone);
    assert_eq!(toned(0, Tone::Quiet), ["01:01:01"], "{:?}", frame.log);
    assert_eq!(toned(0, Tone::User), ["user: fix it"]);
    assert_eq!(toned(1, Tone::Tool), ["tool Bash: make"]);
    assert_eq!(toned(2, Tone::Quiet), ["01:01:01", "turn ended"]);
    assert_eq!(toned(3, Tone::Assistant), ["assistant: done"]);
}

/// A failed tool, a nonzero exit and a failed launch are faults; a zero exit is not.
#[test]
fn test_a_failed_tool_a_nonzero_exit_and_a_failed_launch_are_faults() {
    use v1::log_entry::Entry;
    let failed = log_of(vec![
        logged(tool(Some(v1::log_tool::Status::Error)), &[]),
        logged(
            tool(None),
            &[("claude-code.summary", "make"), ("claude-code.exit", "2")],
        ),
        logged(
            tool(None),
            &[("claude-code.summary", "make"), ("claude-code.exit", "0")],
        ),
        logged(
            Entry::Lifecycle(v1::LogLifecycle {
                kind: Kind::LaunchFailed as i32,
                cause: "no program".to_string(),
                ..v1::LogLifecycle::default()
            }),
            &[],
        ),
    ]);
    let fault =
        |i: usize| !painted_with(&failed.log[i], &failed.log_marks[i], Tone::Fault).is_empty();
    assert!(
        fault(0) && fault(1) && !fault(2) && fault(3),
        "{:?}",
        failed.log
    );
}

/// A lifecycle line is quiet, and a tool's result lines keep the tool's tone.
#[test]
fn test_a_lifecycle_line_is_quiet_and_a_tools_result_lines_keep_its_tone() {
    let frame = log_of(vec![
        lifecycle_log("brisk-copper-moth", Kind::Started),
        logged(
            tool(None),
            &[
                ("claude-code.summary", "make"),
                ("claude-code.result", "one"),
            ],
        ),
    ]);
    assert_eq!(
        painted_with(&frame.log[0], &frame.log_marks[0], Tone::Quiet).len(),
        2
    );
    let result = frame.log.len() - 1;
    assert_eq!(
        painted_with(&frame.log[result], &frame.log_marks[result], Tone::Tool),
        ["  one"]
    );
}

/// An ask's options share one line, with each number marked.
#[test]
fn test_an_asks_options_are_one_line_with_each_number_marked() {
    let mut screen = tree();
    screen.key(Key::Down);
    let frame = screen.frame();
    assert_eq!(frame.asks.len(), 2, "{:?}", frame.asks);
    let options = "    1 allow-once   2 allow-session   3 allow-always   4 deny";
    assert_eq!(frame.asks[1], options);
    assert_eq!(
        painted_with(&frame.asks[1], &frame.ask_marks[1], Tone::Cursor),
        ["1", "2", "3", "4"]
    );
}

/// Two waiting asks take two lines each.
#[test]
fn test_two_waiting_asks_are_two_lines_each() {
    let mut screen = tree();
    screen.apply(asked("ask-b", "brisk-copper-moth"));
    screen.key(Key::Down);
    assert_eq!(screen.frame().asks.len(), 4, "{:?}", screen.frame().asks);
}

fn in_project(project: &str, harp: &str, owner: &str, started: i64) -> v1::Session {
    let mut one = session(harp, owner, "", started);
    one.name = format!("projects/{project}/sessions/{harp}");
    one.project_root = format!("/work/{project}/main");
    if !owner.is_empty() {
        one.owner = format!("projects/{project}/sessions/{owner}");
    }
    one
}

fn two_projects() -> Screen {
    screen_of(
        vec![
            in_project("web", "tidy-green-otter", "", 10),
            in_project("api", "amber-quiet-heron", "", 20),
            in_project("api", "brisk-copper-moth", "amber-quiet-heron", 30),
        ],
        vec![],
    )
}

/// Rows of several projects are grouped under a project line each.
#[test]
fn test_rows_of_several_projects_are_grouped_under_a_line_for_each() {
    let frame = two_projects().frame();
    assert_eq!(
        names(&two_projects()),
        ["amber-quiet-heron", "brisk-copper-moth", "tidy-green-otter"]
    );
    assert_eq!(
        frame.groups,
        [
            Group {
                before: 0,
                text: "  [api  /work/api/main]".to_string()
            },
            Group {
                before: 2,
                text: "  [web  /work/web/main]".to_string()
            },
        ]
    );
    let text = frame.text();
    let at = |needle: &str| text.find(needle).expect(needle);
    assert!(at("[api ") < at("amber-quiet-heron"), "{text}");
    assert!(at("brisk-copper-moth") < at("[web "), "{text}");
    assert!(at("[web ") < at("tidy-green-otter"), "{text}");
}

/// A project line shows the end of the project's root beside its name, the
/// home shortened to `~`: a checkout's leaf is often just `main`.
#[test]
fn test_a_project_line_shows_the_root_with_the_home_as_a_tilde() {
    let frame = two_projects().with_home("/work").frame();
    let texts: Vec<&str> = frame.groups.iter().map(|g| g.text.as_str()).collect();
    assert_eq!(texts, ["  [api  ~/api/main]", "  [web  ~/web/main]"]);
}

/// Short of columns the root is trimmed from the left, so its end shows.
#[test]
fn test_a_project_line_trims_the_root_from_the_left_on_a_narrow_terminal() {
    let mut screen = two_projects().with_home("/work");
    screen.resize(16, 24);
    let frame = screen.frame();
    let first = &frame.groups[0].text;
    assert_eq!(first.chars().count(), 16, "{first}");
    assert!(first.starts_with("  [api  \u{2026}"), "{first}");
    assert!(first.ends_with("/main]"), "{first}");
}

/// A single project has no project line.
#[test]
fn test_one_project_has_no_project_line() {
    let frame = tree().frame();
    assert!(frame.groups.is_empty());
    assert!(!frame.text().contains("[p]"));
}

/// The selection steps over a project line and counts only real rows.
#[test]
fn test_the_selection_steps_over_a_project_line_and_indexes_real_rows() {
    let mut screen = two_projects();
    let selected = |screen: &Screen| screen.frame().selected;
    assert_eq!(selected(&screen), Some(0));
    screen.key(Key::Down);
    assert_eq!(selected(&screen), Some(1));
    // The next row is the first of the next project: the line between is no stop.
    screen.key(Key::Down);
    assert_eq!(selected(&screen), Some(2));
    assert!(screen.frame().text().contains("> tidy-green-otter"));
    screen.key(Key::Up);
    assert_eq!(selected(&screen), Some(1));
    let frame = screen.frame();
    assert_eq!(frame.rows.len(), 3);
    assert!(
        frame.rows.iter().all(|row| !row.contains('[')),
        "{:?}",
        frame.rows
    );
}

/// An ask alerts its own row, not the project line above it.
#[test]
fn test_an_ask_alerts_the_real_row_and_not_the_line_above_it() {
    let mut screen = two_projects();
    screen.apply(asked_in("web", "ask-w", "tidy-green-otter"));
    let frame = screen.frame();
    assert_eq!(frame.alerts, [2], "{:?}", frame.rows);
    assert!(frame.text().contains("highlighted: tidy-green-otter"));
}

fn asked_in(project: &str, name: &str, child: &str) -> v1::TopEvent {
    let mut one = ask(name, child);
    one.child = format!("projects/{project}/sessions/{child}");
    v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalAsked(v1::TopApprovalAsked {
            approval: Some(one),
        })),
    }
}

/// Flat sorted rows are not grouped by project.
#[test]
fn test_sorted_flat_rows_are_not_grouped() {
    let mut screen = Screen::new("every project", Some(Sort::of(None).expect("a sort")));
    screen.apply(snapshot(
        vec![
            in_project("web", "tidy-green-otter", "", 10),
            in_project("api", "amber-quiet-heron", "", 20),
        ],
        vec![],
    ));
    assert!(screen.frame().groups.is_empty());
}

/// A working session's word is live-toned, while an idle one's has no tone.
#[test]
fn test_a_working_session_is_live_toned_and_an_idle_one_has_no_tone() {
    let mut working = session("amber-quiet-heron", "", "", 10);
    working.activity = v1::session::Activity::Working as i32;
    let mut idle = session("brisk-copper-moth", "", "", 20);
    idle.activity = v1::session::Activity::Idle as i32;
    let frame = screen_of(vec![working, idle], vec![]).frame();
    let at = |harp: &str| {
        names_of(&frame)
            .iter()
            .position(|n| n == harp)
            .expect("a row")
    };
    let (w, i) = (at("amber-quiet-heron"), at("brisk-copper-moth"));
    assert_eq!(
        painted_with(&frame.rows[w], &frame.row_marks[w], Tone::Live),
        ["working"]
    );
    assert!(frame.rows[i].contains("idle"), "{}", frame.rows[i]);
    assert!(frame.row_marks[i].is_empty(), "{:?}", frame.row_marks[i]);
}

fn names_of(frame: &super::Frame) -> Vec<String> {
    frame
        .rows
        .iter()
        .map(|row| {
            row.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

/// A screen told no size is never too small.
#[test]
fn test_a_screen_told_no_size_is_never_too_small() {
    assert_eq!(tree().frame().small, None);
}

/// A size below the minimum makes the frame a single line saying so.
#[test]
fn test_a_size_below_the_minimum_is_one_line_saying_so() {
    let mut screen = tree();
    screen.resize(39, 10);
    let frame = screen.frame();
    assert_eq!(
        frame.small.as_deref(),
        Some("terminal too small (needs 40x10)")
    );
    assert_eq!(frame.text(), "terminal too small (needs 40x10)\n---\n");
}

/// The minimum size and anything larger draws the whole frame, and anything smaller does not.
#[test]
fn test_the_minimum_size_and_up_is_drawn_whole() {
    let mut screen = tree();
    for (width, height) in [(40, 10), (41, 10), (40, 11), (500, 500)] {
        screen.resize(width, height);
        assert_eq!(screen.frame().small, None, "{width}x{height}");
    }
    for (width, height) in [(39, 10), (40, 9), (0, 0), (500, 9)] {
        screen.resize(width, height);
        assert!(screen.frame().small.is_some(), "{width}x{height}");
    }
}

/// A screen resized and then returned to a size makes the frame it made before.
#[test]
fn test_a_screen_resized_and_back_makes_the_frame_it_made_before() {
    let mut screen = tree();
    screen.resize(80, 24);
    let before = screen.frame().text();
    screen.resize(20, 5);
    assert_ne!(screen.frame().text(), before);
    screen.resize(200, 60);
    screen.resize(80, 24);
    assert_eq!(screen.frame().text(), before);
}

/// An open prompt survives a resize through a size too small to draw.
#[test]
fn test_what_was_typed_and_chosen_survives_a_resize_through_a_size_too_small() {
    let mut screen = tree();
    screen.resize(80, 24);
    screen.key(Key::Down);
    screen.key(Key::Char('f'));
    screen.resize(10, 3);
    assert!(screen.prompting());
    screen.resize(80, 24);
    assert!(screen.prompting());
    screen.key(Key::Text("agent=reviewer".to_string()));
    assert_eq!(names(&screen), ["brisk-copper-moth"]);
}

fn waiting_on(mut session: v1::Session, tool: &str, since: i64) -> v1::Session {
    session.activity = v1::session::Activity::WaitingOnTool as i32;
    session.activity_tool = Some(tool.to_string());
    changed_at(session, since)
}

/// A session waiting on a tool reads like `working` with the word `waiting`, its age counted from the tool's start and the same tone; the tool's name is not in the cell.
#[test]
fn test_a_session_waiting_on_a_tool_says_waiting_with_working_s_tone_and_age() {
    let mut screen = screen_of(
        vec![waiting_on(
            session("amber-quiet-heron", "", "", 10),
            "Bash",
            1_000,
        )],
        vec![],
    );
    screen.tick(1_012);
    let frame = screen.frame();
    let (row, marks) = (&frame.rows[0], &frame.row_marks[0]);
    assert_eq!(painted_with(row, marks, Tone::Live), ["waiting"], "{row}");
    assert_eq!(painted_with(row, marks, Tone::Quiet), ["12s"], "{row}");
    assert!(row.contains("waiting 12s"), "{row}");
    assert!(!row.contains("Bash"), "{row}");
}

/// An ask waiting outranks a session's waiting-on-a-tool state.
#[test]
fn test_an_ask_outranks_waiting() {
    let mut screen = screen_of(
        vec![waiting_on(
            session("brisk-copper-moth", "", "reviewer", 20),
            "Bash",
            1_000,
        )],
        vec![ask("ask-a", "brisk-copper-moth")],
    );
    screen.tick(1_012);
    let row = &screen.frame().rows[0];
    assert!(row.contains("ASK"), "{row}");
    assert!(!row.contains("waiting"), "{row}");
}

/// The state filter matches the word the cell says, so `state=waiting` selects sessions waiting on a tool.
#[test]
fn test_a_state_filter_of_waiting_selects_the_sessions_waiting_on_a_tool() {
    use v1::session::Activity;
    let mut screen = screen_of(
        vec![
            waiting_on(session("amber-quiet-heron", "", "", 10), "Bash", 1_000),
            active(session("brisk-copper-moth", "", "", 10), Activity::Working),
            active(session("quiet-silver-fern", "", "", 10), Activity::Idle),
        ],
        vec![],
    );
    screen.key(Key::Char('f'));
    screen.key(Key::Text("state=waiting".to_string()));
    assert_eq!(names(&screen), ["amber-quiet-heron"]);
}

fn faults_and_a_clean_tool(screen: Screen) -> super::Frame {
    use v1::log_entry::Entry;
    use v1::log_lifecycle::Kind;
    let mut screen = screen;
    screen.key(Key::Down);
    for event in [
        logged(
            tool(None),
            &[("claude-code.summary", "make"), ("claude-code.exit", "2")],
        ),
        logged(tool(None), &[("claude-code.summary", "make")]),
        logged(
            Entry::Lifecycle(v1::LogLifecycle {
                kind: Kind::LaunchFailed as i32,
                cause: "no program".to_string(),
                ..v1::LogLifecycle::default()
            }),
            &[],
        ),
    ] {
        screen.apply(event);
    }
    screen.frame()
}

/// A fault line leads with an `x` in the text seam, and the glyph is part of its fault mark.
#[test]
fn test_a_fault_line_leads_with_x_in_the_seam_and_the_glyph_is_part_of_its_fault_mark() {
    let frame = faults_and_a_clean_tool(tree());
    assert_eq!(frame.log[0], "  01:01:01 x tool Bash: make (exit 2)");
    assert_eq!(
        painted_with(&frame.log[0], &frame.log_marks[0], Tone::Fault),
        ["x tool Bash: make (exit 2)"]
    );
    assert!(frame.log[2].starts_with("  01:01:01 x "), "{:?}", frame.log);
}

/// A line that is not a fault carries no fault glyph.
#[test]
fn test_a_line_that_is_no_fault_has_no_fault_glyph() {
    let frame = faults_and_a_clean_tool(tree());
    assert_eq!(frame.log[1], "  01:01:01 tool Bash: make");
}

/// A display that draws UTF-8 leads a fault with a cross.
#[test]
fn test_a_display_that_draws_utf8_leads_a_fault_with_the_cross() {
    let frame = faults_and_a_clean_tool(tree().with_fault_icon(FAULT_UTF8));
    assert_eq!(frame.log[0], "  01:01:01 \u{2717} tool Bash: make (exit 2)");
    assert_eq!(
        painted_with(&frame.log[0], &frame.log_marks[0], Tone::Fault),
        ["\u{2717} tool Bash: make (exit 2)"]
    );
}

fn waiting_with(input: &str, tool: &str) -> Screen {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 10)],
        vec![v1::Approval {
            input_excerpt: input.to_string(),
            tool_name: tool.to_string(),
            ..ask("ask-a", "brisk-copper-moth")
        }],
    ));
    screen.key(Key::Down);
    screen
}

/// The selected ask's Bash command keeps its own line breaks.
#[test]
fn test_the_selected_asks_bash_command_keeps_its_own_line_breaks() {
    let screen = waiting_with(r#"{"command":"cd build\nmake -j4\nmake install"}"#, "Bash");
    let asks = screen.frame().asks;
    assert_eq!(asks[0], "> ask-a Bash cd build", "{asks:?}");
    assert!(asks[1].starts_with("    1 allow-once"), "{asks:?}");
    assert_eq!(asks[2..], ["    make -j4", "    make install"], "{asks:?}");
}

/// The selected ask's JSON input is pretty-printed over lines.
#[test]
fn test_the_selected_asks_json_input_is_pretty_printed_over_lines() {
    let screen = waiting_with(r#"{"file_path":"/a/b.rs","old_string":"x"}"#, "Edit");
    let asks = screen.frame().asks;
    assert_eq!(asks[0], "> ask-a Edit", "{asks:?}");
    assert!(asks.contains(&"    {".to_string()), "{asks:?}");
    assert!(
        asks.contains(&r#"      "file_path": "/a/b.rs","#.to_string()),
        "{asks:?}"
    );
}

/// An input past the line cap ends with a marker naming the lines left out.
#[test]
fn test_an_input_past_the_cap_ends_with_a_marker_naming_the_lines_left() {
    let input = (0..100)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let json = serde_json::json!({ "command": input }).to_string();
    let asks = waiting_with(&json, "Bash").frame().asks;
    let last = asks.last().unwrap();
    assert!(
        last.starts_with("    \u{2026} (") && last.ends_with(" more lines)"),
        "{last}"
    );
    assert!(asks.len() < 60, "{}", asks.len());
}

/// An ask that is not selected stays on one line.
#[test]
fn test_an_ask_that_is_not_selected_stays_one_line() {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 10)],
        vec![
            v1::Approval {
                input_excerpt: r#"{"command":"a\nb\nc"}"#.to_string(),
                ..ask("ask-a", "brisk-copper-moth")
            },
            v1::Approval {
                input_excerpt: r#"{"command":"x\ny\nz"}"#.to_string(),
                ..ask("ask-b", "brisk-copper-moth")
            },
        ],
    ));
    screen.key(Key::Down);
    let asks = screen.frame().asks;
    let other = asks.iter().find(|l| l.contains("ask-b")).unwrap();
    assert!(!asks.iter().any(|l| l == "    y"), "{asks:?}");
    assert!(other.starts_with("  ask-b Bash"), "{other}");
}

fn said(n: usize) -> v1::TopEvent {
    logged(
        v1::log_entry::Entry::Prompt(v1::LogPrompt {
            text: format!("entry-{n:03}"),
            ..v1::LogPrompt::default()
        }),
        &[],
    )
}

/// A screen with the log focused over `count` entries.
fn scrolling(count: usize) -> Screen {
    let mut screen = tree();
    screen.key(Key::Down);
    for n in 0..count {
        screen.apply(said(n));
    }
    screen.key(Key::Tab);
    screen.key(Key::Tab);
    screen
}

fn last_log(screen: &Screen) -> String {
    screen.frame().log.last().cloned().unwrap_or_default()
}

/// The text seam names the scrolling keys: page up, page down, home and end.
#[test]
fn test_the_seams_keys_for_scrolling_are_named() {
    assert_eq!(Key::named("pgup"), Some(Key::PageUp));
    assert_eq!(Key::named("pgdn"), Some(Key::PageDown));
    assert_eq!(Key::named("home"), Some(Key::Home));
    assert_eq!(Key::named("end"), Some(Key::End));
}

/// With no asks, a first Tab focuses the log and a second returns to the table.
#[test]
fn test_a_second_tab_focuses_the_log_and_a_third_goes_back_to_the_table() {
    let mut screen = scrolling(3);
    assert!(screen.frame().log_focused);
    screen.key(Key::Tab);
    assert!(!screen.frame().log_focused);
    assert!(!screen.frame().asks_focused);
}

/// The log follows new entries until it is scrolled up.
#[test]
fn test_the_log_follows_new_entries_until_it_is_scrolled_up() {
    let mut screen = scrolling(20);
    assert!(last_log(&screen).contains("entry-019"));
    screen.apply(said(20));
    assert!(last_log(&screen).contains("entry-020"));
}

/// After paging up the view holds still, and new entries are counted rather than shown.
#[test]
fn test_page_up_holds_the_view_and_a_new_entry_is_counted_not_shown() {
    let mut screen = scrolling(20);
    screen.key(Key::PageUp);
    let held = last_log(&screen);
    assert!(!held.contains("entry-019"), "{held}");
    screen.apply(said(20));
    screen.apply(said(21));
    assert_eq!(last_log(&screen), "  \u{2193} 2 new");
    assert!(
        screen.frame().log.iter().all(|l| !l.contains("entry-02")),
        "{:?}",
        screen.frame().log
    );
}

/// End resumes following the newest entry and drops the new-entries marker.
#[test]
fn test_end_resumes_following_and_drops_the_marker() {
    let mut screen = scrolling(20);
    screen.key(Key::PageUp);
    screen.apply(said(20));
    screen.key(Key::End);
    assert!(
        last_log(&screen).contains("entry-020"),
        "{}",
        last_log(&screen)
    );
    assert!(screen.frame().log.iter().all(|l| !l.contains("new")));
}

/// Page down moves back toward the newest entry and follows it at the end.
#[test]
fn test_page_down_moves_back_toward_the_newest_and_follows_at_the_end() {
    let mut screen = scrolling(40);
    screen.key(Key::PageUp);
    screen.key(Key::PageUp);
    let twice = last_log(&screen);
    screen.key(Key::PageDown);
    assert_ne!(last_log(&screen), twice);
    screen.key(Key::PageDown);
    screen.key(Key::PageDown);
    assert!(last_log(&screen).contains("entry-039"));
}

/// Home goes to the oldest entries.
#[test]
fn test_home_goes_to_the_oldest_entries() {
    let mut screen = scrolling(40);
    screen.key(Key::Home);
    let log = screen.frame().log;
    assert!(log.first().unwrap().contains("entry-000"), "{log:?}");
    assert!(!log.iter().any(|l| l.contains("entry-039")), "{log:?}");
}

/// Page keys do nothing while the table has the focus.
#[test]
fn test_page_keys_do_nothing_while_the_table_has_the_focus() {
    let mut screen = tree();
    screen.key(Key::Down);
    for n in 0..20 {
        screen.apply(said(n));
    }
    screen.key(Key::PageUp);
    assert!(last_log(&screen).contains("entry-019"));
}

/// The mouse wheel scrolls the log whatever has the focus.
#[test]
fn test_the_mouse_wheel_scrolls_the_log_whatever_has_the_focus() {
    let mut screen = tree();
    screen.key(Key::Down);
    for n in 0..20 {
        screen.apply(said(n));
    }
    screen.key(Key::WheelUp);
    assert!(!last_log(&screen).contains("entry-019"));
    screen.key(Key::WheelDown);
    assert!(last_log(&screen).contains("entry-019"));
}

/// Scrolling past either end of the log stays in bounds.
#[test]
fn test_scrolling_past_either_end_stays_in_bounds() {
    let mut screen = scrolling(5);
    for _ in 0..10 {
        screen.key(Key::PageUp);
    }
    assert!(!screen.frame().log.is_empty());
    for _ in 0..10 {
        screen.key(Key::PageDown);
    }
    assert!(last_log(&screen).contains("entry-004"));
}

/// Each session keeps its own scroll position.
#[test]
fn test_each_session_keeps_its_own_scroll() {
    let mut screen = scrolling(20);
    screen.key(Key::PageUp);
    screen.key(Key::Tab);
    screen.key(Key::Up);
    screen.key(Key::Down);
    // Back on the first session the view is where it was left.
    assert!(!last_log(&screen).contains("entry-019"));
}

const MOTH: &str = "projects/p/sessions/brisk-copper-moth";

fn selected_moth() -> Screen {
    let mut screen = tree();
    screen.key(Key::Down);
    screen
}

fn status(screen: &Screen) -> String {
    screen.frame().status.join("\n")
}

/// `m` asks for the message text, then the delivery, and an empty delivery defaults to wake.
#[test]
fn test_m_asks_for_the_text_then_the_delivery_and_defaults_to_wake() {
    let mut screen = selected_moth();
    assert_eq!(screen.key(Key::Char('m')), None);
    assert!(screen.prompting());
    assert!(
        status(&screen).contains("message to brisk-copper-moth"),
        "{}",
        status(&screen)
    );
    assert_eq!(screen.key(Key::Text("check the logs".to_string())), None);
    assert!(status(&screen).contains("delivery"), "{}", status(&screen));
    assert_eq!(
        screen.key(Key::Text(String::new())),
        Some(Effect::Send {
            session: MOTH.to_string(),
            delivery: "wake".to_string(),
            text: "check the logs".to_string(),
        })
    );
    assert!(!screen.prompting());
}

/// Deck's `t` asks for a title, and Enter sends it as `session title` does.
#[test]
fn test_t_asks_for_a_title_and_enter_sets_it() {
    let mut screen = selected_moth();
    assert_eq!(screen.key(Key::Char('t')), None);
    assert!(screen.prompting());
    assert!(
        status(&screen).contains("title of brisk-copper-moth"),
        "{}",
        status(&screen)
    );
    assert_eq!(
        screen.key(Key::Text("the auth refactor".to_string())),
        Some(Effect::Title {
            session: MOTH.to_string(),
            title: "the auth refactor".to_string(),
        })
    );
    assert!(!screen.prompting());
}

/// Esc cancels the title editor, and a blank line writes nothing.
#[test]
fn test_esc_cancels_the_title_editor_and_writes_nothing() {
    let mut screen = selected_moth();
    screen.key(Key::Char('t'));
    screen.key(Key::Char('x'));
    assert_eq!(screen.key(Key::Esc), None);
    assert!(!screen.prompting());
    screen.key(Key::Char('t'));
    assert_eq!(screen.key(Key::Text("   ".to_string())), None);
    assert!(!screen.prompting());
}

/// The details of a session name its agent's description once the loop has
/// read it (`agents_wanted` says which project's agents it needs).
#[test]
fn test_the_details_show_the_agents_description_once_it_is_heard() {
    let mut screen = selected_moth();
    assert_eq!(
        screen.agents_wanted(),
        None,
        "details closed: nothing wanted"
    );
    screen.key(Key::Char('d'));
    assert_eq!(screen.agents_wanted(), Some("p".to_string()));
    screen.agents_heard(
        "p",
        vec![("reviewer".to_string(), "Reviews a Rust change".to_string())],
    );
    assert_eq!(screen.agents_wanted(), None);
    let details = screen.frame().details.join("\n");
    assert!(
        details.contains("agent description") && details.contains("Reviews a Rust change"),
        "{details}"
    );
    screen.agents_forget("p");
    assert_eq!(screen.agents_wanted(), Some("p".to_string()), "read again");
}

/// With the details open, `a` asks for the agent's description on the prompt
/// line, and Enter writes it as `agent edit --description` does.
#[test]
fn test_a_in_the_details_asks_for_the_agents_description_and_enter_writes_it() {
    let mut screen = selected_moth();
    screen.key(Key::Char('d'));
    assert_eq!(screen.key(Key::Char('a')), None);
    assert!(screen.prompting());
    assert!(
        status(&screen).contains("description of agent reviewer"),
        "{}",
        status(&screen)
    );
    assert_eq!(
        screen.key(Key::Text("Reviews a Rust change".to_string())),
        Some(Effect::AgentDescription {
            project: "p".to_string(),
            agent: "reviewer".to_string(),
            description: "Reviews a Rust change".to_string(),
        })
    );
    assert!(!screen.prompting());
}

/// Esc writes nothing, and neither does a blank line, as the title's does.
#[test]
fn test_esc_and_a_blank_line_write_no_agent_description() {
    let mut screen = selected_moth();
    screen.key(Key::Char('d'));
    screen.key(Key::Char('a'));
    screen.key(Key::Char('x'));
    assert_eq!(screen.key(Key::Esc), None);
    assert!(!screen.prompting());
    screen.key(Key::Char('a'));
    assert_eq!(screen.key(Key::Text("  ".to_string())), None);
    assert!(!screen.prompting());
}

/// `a` is the details' key alone, and a session of no agent has none to edit.
#[test]
fn test_a_asks_nothing_without_the_details_open_or_an_agent() {
    let mut closed = selected_moth();
    assert_eq!(closed.key(Key::Char('a')), None);
    assert!(!closed.prompting());
    let mut agentless = tree();
    agentless.key(Key::Char('d'));
    assert_eq!(agentless.agents_wanted(), None);
    agentless.key(Key::Char('a'));
    assert!(!agentless.prompting());
}

/// `g` asks to retitle the selected session, and does nothing with none selected.
#[test]
fn test_g_retitles_the_selected_session() {
    let mut screen = selected_moth();
    assert_eq!(
        screen.key(Key::Char('g')),
        Some(Effect::Retitle {
            session: MOTH.to_string(),
        })
    );
    let mut none = Screen::new("this project", None);
    assert_eq!(none.key(Key::Char('g')), None, "nothing selected");
}

/// The delivery typed is the one sent.
#[test]
fn test_the_urgency_typed_is_the_one_sent() {
    for word in ["wake", "steer"] {
        let mut screen = selected_moth();
        screen.key(Key::Char('m'));
        screen.key(Key::Text("go".to_string()));
        assert_eq!(
            screen.key(Key::Text(word.to_string())),
            Some(Effect::Send {
                session: MOTH.to_string(),
                delivery: word.to_string(),
                text: "go".to_string(),
            })
        );
    }
}

/// A delivery that is not one is said in the status and nothing is sent.
#[test]
fn test_an_urgency_that_is_none_is_said_and_nothing_is_sent() {
    let mut screen = selected_moth();
    screen.key(Key::Char('m'));
    screen.key(Key::Text("go".to_string()));
    assert_eq!(screen.key(Key::Text("loudly".to_string())), None);
    assert!(status(&screen).contains("loudly"), "{}", status(&screen));
    assert!(!screen.prompting());
}

/// Esc leaves either message prompt, and an empty text sends nothing.
#[test]
fn test_escape_leaves_either_message_prompt_and_an_empty_text_sends_nothing() {
    let mut screen = selected_moth();
    screen.key(Key::Char('m'));
    assert_eq!(screen.key(Key::Esc), None);
    assert!(!screen.prompting());
    screen.key(Key::Char('m'));
    assert_eq!(screen.key(Key::Text(String::new())), None);
    assert!(!screen.prompting());
    screen.key(Key::Char('m'));
    screen.key(Key::Text("go".to_string()));
    assert_eq!(screen.key(Key::Esc), None);
    assert!(!screen.prompting());
}

/// Text typed key by key becomes the message just as pasted text does.
#[test]
fn test_text_typed_by_keys_is_the_message_too() {
    let mut screen = selected_moth();
    screen.key(Key::Char('m'));
    for c in "hi".chars() {
        screen.key(Key::Char(c));
    }
    screen.key(Key::Enter);
    assert_eq!(
        screen.key(Key::Enter),
        Some(Effect::Send {
            session: MOTH.to_string(),
            delivery: "wake".to_string(),
            text: "hi".to_string(),
        })
    );
}

/// Close and stop ask for confirmation first, and anything but `y` cancels.
#[test]
fn test_close_and_stop_ask_first_and_default_to_no() {
    for (key, word, effect) in [
        (
            'c',
            "close",
            Effect::Close {
                session: MOTH.to_string(),
            },
        ),
        (
            'x',
            "stop",
            Effect::Stop {
                session: MOTH.to_string(),
            },
        ),
    ] {
        let mut screen = selected_moth();
        assert_eq!(screen.key(Key::Char(key)), None);
        let said = status(&screen);
        assert!(
            said.contains(&format!("{word} brisk-copper-moth? [y/N]")),
            "{said}"
        );
        assert_eq!(screen.key(Key::Char('y')), Some(effect));
        // Not confirmed: nothing happens, whichever way.
        for no in [Key::Char('n'), Key::Esc, Key::Enter] {
            let mut screen = selected_moth();
            screen.key(Key::Char(key));
            assert_eq!(screen.key(no), None);
            assert!(!status(&screen).contains("[y/N]"));
        }
    }
}

/// Digits do not answer asks while a close confirmation is open.
#[test]
fn test_digits_do_not_answer_asks_while_a_close_is_asked() {
    let mut screen = selected_moth();
    screen.key(Key::Char('c'));
    assert_eq!(screen.key(Key::Digit(1)), None);
    assert!(status(&screen).contains("[y/N]"));
}

/// The message, close and stop keys do nothing with no session selected.
#[test]
fn test_the_hotkeys_need_a_selected_session() {
    let mut screen = Screen::new("this project", None);
    for key in ['m', 'c', 'x'] {
        assert_eq!(screen.key(Key::Char(key)), None);
        assert!(!screen.prompting());
        assert!(!status(&screen).contains("[y/N]"));
    }
}

/// The stop confirmation prompt carries the strong tone.
#[test]
fn test_the_confirmation_is_strong_toned() {
    let mut screen = selected_moth();
    screen.key(Key::Char('x'));
    let frame = screen.frame();
    let strong: Vec<String> = frame
        .status
        .iter()
        .zip(&frame.status_marks)
        .flat_map(|(line, marks)| painted_with(line, marks, Tone::Strong))
        .collect();
    assert_eq!(
        strong,
        ["stop brisk-copper-moth? [y/N]"],
        "{:?}",
        frame.status
    );
}

fn titled(harp: &str, title: &str, summary: &str) -> v1::Session {
    v1::Session {
        title: title.to_string(),
        summary: summary.to_string(),
        engine: "claude-code".to_string(),
        profiles: vec!["dev".to_string(), "rust".to_string()],
        tags: vec!["bundle-a".to_string()],
        ..session(harp, "amber-quiet-heron", "reviewer", 20)
    }
}

fn labelled() -> Screen {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![
            titled(
                "stevie-gates-dev",
                "building an MCP tool",
                "the first prompt",
            ),
            titled("brisk-copper-moth", "", "fix the flaky test please"),
            session("quiet-silver-fern", "", "", 5),
        ],
        vec![],
    ));
    screen
}

fn row_of<'a>(frame: &'a Frame, needle: &str) -> &'a String {
    frame
        .rows
        .iter()
        .find(|r| r.contains(needle))
        .unwrap_or_else(|| panic!("{needle} in {:?}", frame.rows))
}

use super::Frame;

/// A row's label is the session's title, else its first prompt, else its harp.
#[test]
fn test_a_sessions_title_is_the_rows_label_then_its_first_prompt_then_its_harp() {
    let frame = labelled().frame();
    assert!(
        row_of(&frame, "stevie-gates-dev").starts_with("building an MCP tool"),
        "{:?}",
        frame.rows
    );
    assert!(
        row_of(&frame, "brisk-copper-moth").starts_with("fix the flaky test please"),
        "{:?}",
        frame.rows
    );
    assert!(
        row_of(&frame, "quiet-silver-fern").starts_with("quiet-silver-fern"),
        "{:?}",
        frame.rows
    );
}

/// The harp gets its own quiet column only where the label is not already the harp.
#[test]
fn test_the_harp_is_a_quiet_column_of_its_own_only_where_the_label_is_not_the_harp() {
    let frame = labelled().frame();
    assert!(
        frame.columns.ends_with("HARP") || frame.columns.contains("HARP"),
        "{}",
        frame.columns
    );
    for (at, row) in frame.rows.iter().enumerate() {
        let quiet = painted_with(row, &frame.row_marks[at], Tone::Quiet);
        let harp = ["stevie-gates-dev", "brisk-copper-moth"]
            .into_iter()
            .find(|h| row.contains(h));
        if let Some(harp) = harp {
            assert!(quiet.iter().any(|q| q == harp), "{row:?} {quiet:?}");
        }
    }
    // The row whose label is its harp says it once.
    assert_eq!(
        row_of(&frame, "quiet-silver-fern")
            .matches("quiet-silver-fern")
            .count(),
        1
    );
}

/// Profiles, engine and owner are not table columns.
#[test]
fn test_profiles_engine_and_owner_are_no_longer_columns_of_the_table() {
    let frame = labelled().frame();
    for gone in ["PROFILES", "ENGINE", "OWNER"] {
        assert!(!frame.columns.contains(gone), "{}", frame.columns);
    }
    assert!(!row_of(&frame, "stevie-gates-dev").contains("claude-code"));
}

/// The `name=` filter matches a session's title, its first prompt and its harp.
#[test]
fn test_the_filter_name_matches_the_title_the_first_prompt_and_the_harp() {
    for (text, shown) in [
        ("mcp", "stevie-gates-dev"),
        ("flaky", "brisk-copper-moth"),
        ("silver", "quiet-silver-fern"),
    ] {
        let mut screen = labelled();
        screen.key(Key::Char('f'));
        screen.key(Key::Text(format!("name={text}")));
        let frame = screen.frame();
        assert_eq!(frame.rows.len(), 1, "{text}: {:?}", frame.rows);
        assert!(frame.rows[0].contains(shown), "{:?}", frame.rows);
    }
}

/// Sorting by name orders by the label the row shows, not by the harp.
#[test]
fn test_the_sort_by_name_orders_by_the_label_the_row_shows() {
    let mut screen = Screen::new("this project", Some(Sort::of(Some("name")).unwrap()));
    screen.apply(snapshot(
        vec![
            titled("aaa-first-harp", "zebra work", ""),
            titled("zzz-last-harp", "apple work", ""),
        ],
        vec![],
    ));
    let rows = screen.frame().rows;
    assert!(rows[0].starts_with("apple work"), "{rows:?}");
}

fn detailed() -> Screen {
    let mut screen = Screen::new("this project", None);
    let mut one = titled(
        "stevie-gates-dev",
        "building an MCP tool",
        "the first prompt",
    );
    one.native_session = "native-123".to_string();
    one.project_root = "/work/api".to_string();
    one.output_dir = "/work/api/out".to_string();
    one.children = vec!["projects/p/sessions/child-one-here".to_string()];
    one.grant = Some(v1::SessionGrant {
        mcp_servers: vec!["ctxloom".to_string(), "taskloom".to_string()],
        permissions: "{\"allow\":[\"Bash(ls)\"]}".to_string(),
        ..Default::default()
    });
    one.last_failure = Some(v1::SessionFailure {
        kind: "rate-limited".to_string(),
        detail: "slow down".to_string(),
        ..v1::SessionFailure::default()
    });
    one.title_failure = "run-credential-refused".to_string();
    screen.apply(snapshot(vec![one], vec![ask("ask-a", "stevie-gates-dev")]));
    screen
}

fn detail_text(screen: &Screen) -> String {
    screen.frame().details.join("\n")
}

/// Enter and `d` open the selected session's details in place of the log, and Esc closes them.
#[test]
fn test_enter_and_d_open_the_selected_sessions_details_and_escape_closes_them() {
    for key in [Key::Enter, Key::Char('d')] {
        let mut screen = detailed();
        assert!(!screen.frame().details_open);
        screen.key(key);
        let frame = screen.frame();
        assert!(frame.details_open);
        assert!(
            frame.text().contains("--- details of stevie-gates-dev"),
            "{}",
            frame.text()
        );
        // The details take the reading pane's place.
        assert!(!frame.text().contains("--- log of"), "{}", frame.text());
        screen.key(Key::Esc);
        assert!(!screen.frame().details_open);
    }
}

/// The details say the session as the daemon gives it, starting with the title.
#[test]
fn test_the_details_say_the_session_as_the_daemon_gives_it_the_title_first() {
    let mut screen = detailed();
    screen.key(Key::Char('d'));
    let text = detail_text(&screen);
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle} in {text}"))
    };
    assert!(at("building an MCP tool") < at("projects/p/sessions/stevie-gates-dev"));
    for needle in [
        "the first prompt",
        "reviewer",
        "claude-code",
        "dev, rust",
        "bundle-a",
        "amber-quiet-heron",
        "child-one-here",
        "native-123",
        "/work/api",
        "/work/api/out",
        "ctxloom, taskloom",
        "Bash(ls)",
        "rate-limited",
        "slow down",
        "run-credential-refused",
        "ask-a",
        "Bash",
    ] {
        at(needle);
    }
}

/// The details say the state with its age, and the start time.
#[test]
fn test_the_details_say_the_state_with_its_age_and_the_start_time() {
    let mut screen = detailed();
    screen.tick(100_000);
    screen.key(Key::Char('d'));
    let text = detail_text(&screen);
    assert!(text.contains("state") && text.contains("live"), "{text}");
    assert!(text.contains("started"), "{text}");
    assert!(text.contains("1970-01-01 00:00:20"), "{text}");
}

/// Esc with no details open does nothing, and open details follow the selection.
#[test]
fn test_escape_with_no_details_open_does_nothing_and_the_details_follow_the_selection() {
    let mut screen = labelled();
    assert_eq!(screen.key(Key::Esc), None);
    screen.key(Key::Char('d'));
    let first = screen.frame().details.join("\n");
    screen.key(Key::Down);
    assert_ne!(first, screen.frame().details.join("\n"));
    assert!(screen.frame().details_open);
}

/// Detail lines are plain text of one line each, with no control characters.
#[test]
fn test_the_detail_lines_are_plain_and_one_line_each() {
    let mut screen = detailed();
    screen.key(Key::Char('d'));
    for line in screen.frame().details {
        assert!(!line.chars().any(char::is_control), "{line:?}");
    }
}

/// The text seam names Enter.
#[test]
fn test_the_seam_names_enter() {
    assert_eq!(Key::named("enter"), Some(Key::Enter));
}

fn with_fields() -> Screen {
    let mut a = session("amber-quiet-heron", "", "reviewer", 10);
    a.engine = "opencode".to_string();
    a.tags = vec!["urgent".to_string()];
    a.profiles = vec!["strict".to_string()];
    let mut b = session("brisk-copper-moth", "amber-quiet-heron", "fixer", 20);
    b.tags = vec!["slow".to_string()];
    b.profiles = vec!["lax".to_string()];
    screen_of(vec![a, b], vec![])
}

fn filtered_by(line: &str) -> Vec<String> {
    let mut screen = with_fields();
    screen.key(Key::Char('f'));
    screen.key(Key::Text(line.to_string()));
    names(&screen)
}

/// Each filter field selects the sessions that have that value.
#[test]
fn test_each_filter_field_selects_the_sessions_that_have_it() {
    assert_eq!(filtered_by("agent=fixer"), ["brisk-copper-moth"]);
    assert_eq!(filtered_by("engine=opencode"), ["amber-quiet-heron"]);
    assert_eq!(filtered_by("engine=claude-code"), ["brisk-copper-moth"]);
    assert_eq!(filtered_by("profile=lax"), ["brisk-copper-moth"]);
    assert_eq!(filtered_by("tag=urgent"), ["amber-quiet-heron"]);
    assert_eq!(
        filtered_by("owner=amber-quiet-heron"),
        ["brisk-copper-moth"]
    );
}

/// A filter with a field and no value clears the filters.
#[test]
fn test_a_filter_with_a_field_and_no_value_clears_the_filters() {
    let mut screen = with_fields();
    screen.key(Key::Char('f'));
    screen.key(Key::Text("agent=fixer".to_string()));
    assert_eq!(names(&screen).len(), 1);
    screen.key(Key::Char('f'));
    screen.key(Key::Text("agent=".to_string()));
    assert_eq!(names(&screen).len(), 2);
    assert!(screen.frame().header.contains("none"));
}

/// A row label is cut with an ellipsis only past forty characters.
#[test]
fn test_a_label_is_cut_only_past_forty_characters() {
    let mut s = session("amber-quiet-heron", "", "", 10);
    s.title = "a".repeat(40);
    assert_eq!(super::label_of(&s), "a".repeat(40));
    s.title = "a".repeat(41);
    assert_eq!(super::label_of(&s), format!("{}\u{2026}", "a".repeat(40)));
}

/// A page of the log is a third of the terminal's height.
#[test]
fn test_a_page_of_the_log_is_a_third_of_the_terminal_height() {
    let mut screen = scrolling(60);
    screen.resize(80, 60);
    screen.key(Key::PageUp);
    assert!(
        last_log(&screen).contains("entry-039"),
        "{}",
        last_log(&screen)
    );
}

/// Page down moves one page toward the newest entry.
#[test]
fn test_page_down_moves_one_page_toward_the_newest() {
    let mut screen = scrolling(40);
    for _ in 0..3 {
        screen.key(Key::PageUp);
    }
    assert!(
        last_log(&screen).contains("entry-015"),
        "{}",
        last_log(&screen)
    );
    screen.key(Key::PageDown);
    assert!(
        last_log(&screen).contains("entry-023"),
        "{}",
        last_log(&screen)
    );
}

/// A wheel notch moves three entries.
#[test]
fn test_a_wheel_notch_down_moves_three_entries_toward_the_newest() {
    let mut screen = scrolling(40);
    for _ in 0..4 {
        screen.key(Key::WheelUp);
    }
    assert!(
        last_log(&screen).contains("entry-027"),
        "{}",
        last_log(&screen)
    );
    screen.key(Key::WheelDown);
    assert!(
        last_log(&screen).contains("entry-030"),
        "{}",
        last_log(&screen)
    );
}

/// Enter with nothing selected does not open details for a session that arrives later.
#[test]
fn test_enter_with_no_session_selected_opens_no_details_for_a_later_one() {
    let mut screen = screen_of(vec![], vec![]);
    screen.key(Key::Enter);
    screen.key(Key::Char('d'));
    screen.apply(snapshot(
        vec![session("amber-quiet-heron", "", "", 10)],
        vec![],
    ));
    assert!(!screen.frame().details_open);
}

/// A lingering selected row stays when other sessions are removed.
#[test]
fn test_a_lingering_row_stays_when_another_session_is_removed() {
    let mut screen = tree();
    screen.key(Key::Down);
    screen.apply(removed(
        "brisk-copper-moth",
        v1::top_session_removed::Reason::LeftFilter,
    ));
    screen.apply(removed(
        "quiet-silver-fern",
        v1::top_session_removed::Reason::Destroyed,
    ));
    screen.key(Key::Up);
    assert!(!names(&screen).contains(&"brisk-copper-moth".to_string()));
}

/// An ask input that is not a JSON object is shown as written.
#[test]
fn test_a_non_json_scalar_input_is_shown_as_written() {
    let asks = waiting_with("  42", "Bash").frame().asks;
    assert_eq!(asks[0], "> ask-a Bash   42", "{asks:?}");
}

/// An input of exactly the line cap has no marker, and one line over says one more line.
#[test]
fn test_an_input_of_exactly_the_cap_has_no_marker_and_one_over_counts_one() {
    let lines = |n: usize| {
        let input = (0..n)
            .map(|k| format!("l{k}"))
            .collect::<Vec<_>>()
            .join("\n");
        let json = serde_json::json!({ "command": input }).to_string();
        waiting_with(&json, "Bash").frame().asks
    };
    // The first line is on the ask's own line, so `n` lines leave `n - 1`.
    let at_cap = lines(31);
    assert!(
        !at_cap.iter().any(|l| l.contains("more lines")),
        "{at_cap:?}"
    );
    let over = lines(32);
    assert_eq!(
        over.last().unwrap(),
        "    \u{2026} (1 more lines)",
        "{over:?}"
    );
}

/// An ended session says `ended` whatever activity it last had.
#[test]
fn test_an_ended_session_says_ended_whatever_activity_it_last_had() {
    use v1::session::Activity;
    for activity in [Activity::Working, Activity::WaitingOnTool, Activity::Idle] {
        let mut ended = active(session("amber-quiet-heron", "", "", 10), activity);
        ended.state = v1::session::State::Ended as i32;
        let row = screen_of(vec![ended], vec![]).frame().rows[0].clone();
        assert!(row.contains("ended"), "{activity:?}: {row}");
        assert!(!row.contains("working") && !row.contains("idle") && !row.contains("waiting"));
    }
}

fn of_project(project: &str, harp: &str, started: i64) -> v1::Session {
    v1::Session {
        name: format!("projects/{project}/sessions/{harp}"),
        ..session(harp, "", "", started)
    }
}

/// A project's rows stay together, with projects ordered by their newest session.
#[test]
fn test_the_rows_of_one_project_stay_together_in_the_order_of_their_newest() {
    let screen = screen_of(
        vec![
            of_project("p", "amber-quiet-heron", 30),
            of_project("q", "brisk-copper-moth", 20),
            of_project("p", "quiet-silver-fern", 10),
        ],
        vec![],
    );
    assert_eq!(
        names(&screen),
        [
            "amber-quiet-heron",
            "quiet-silver-fern",
            "brisk-copper-moth"
        ]
    );
}

/// While the log has the focus, Up and Down scroll it one entry.
#[test]
fn test_up_and_down_scroll_the_log_one_entry_while_it_has_the_focus() {
    let mut screen = scrolling(40);
    screen.key(Key::Up);
    assert!(
        last_log(&screen).contains("entry-038"),
        "{}",
        last_log(&screen)
    );
    screen.key(Key::Up);
    assert!(
        last_log(&screen).contains("entry-037"),
        "{}",
        last_log(&screen)
    );
    screen.key(Key::Down);
    assert!(
        last_log(&screen).contains("entry-038"),
        "{}",
        last_log(&screen)
    );
}

/// A session's asks pane shows only its own asks, not another session's settled ones.
#[test]
fn test_the_settled_asks_of_another_session_are_not_shown_under_this_one() {
    let mut screen = tree();
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalSettled(
            v1::TopApprovalSettled {
                approval: Some(v1::Approval {
                    state: "answered".to_string(),
                    option: "deny".to_string(),
                    ..ask("ask-far", "quiet-silver-fern")
                }),
            },
        )),
    });
    screen.key(Key::Down);
    assert_eq!(screen.frame().asks_title, "--- asks of brisk-copper-moth");
    let asks = screen.frame().asks;
    assert!(asks.iter().all(|l| !l.contains("ask-far")), "{asks:?}");
    assert!(asks.iter().any(|l| l.contains("ask-a")), "{asks:?}");
}

/// A screen in `scope`, with something for each of its keys to act on.
fn in_scope(scope: crate::bindings::Scope) -> Screen {
    use crate::bindings::Scope;
    let mut screen = waiting_with("rm -rf build/", "Bash");
    screen.apply(snapshot(
        vec![
            session("brisk-copper-moth", "", "reviewer", 10),
            session("quiet-amber-owl", "", "", 20),
        ],
        vec![
            ask("ask-a", "brisk-copper-moth"),
            ask("ask-b", "brisk-copper-moth"),
        ],
    ));
    for n in 0..60 {
        screen.apply(said(n));
    }
    match scope {
        Scope::General | Scope::Table => {}
        Scope::Asks => {
            screen.key(Key::Tab);
        }
        Scope::Log => {
            screen.key(Key::Tab);
            screen.key(Key::Tab);
            screen.key(Key::PageUp);
        }
        Scope::Details => {
            screen.key(Key::Enter);
        }
    }
    screen
}

/// Every hinted key does something in the pane that names it, so the bar never advertises a dead key.
#[test]
fn test_every_hinted_key_does_something_in_the_scope_that_names_it() {
    use crate::bindings::{Scope, BINDINGS};
    for binding in BINDINGS {
        let scope = binding.scope;
        let does = binding.keys.iter().any(|key| {
            let mut screen = in_scope(scope);
            let before = format!("{:?}", screen.frame());
            let effect = screen.key(key.clone());
            effect.is_some() || before != format!("{:?}", screen.frame())
        });
        assert!(
            does,
            "{:?} {:?}: no key of it does anything",
            scope, binding.hint
        );
    }
    let _ = Scope::General;
}

/// Tab skips the asks pane while the selected session has none.
#[test]
fn test_tab_skips_the_asks_while_the_selected_session_has_none() {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 10)],
        vec![],
    ));
    screen.key(Key::Down);
    assert!(!screen.frame().asks_waiting);
    screen.key(Key::Tab);
    assert!(screen.frame().log_focused && !screen.frame().asks_focused);
    screen.key(Key::Tab);
    assert!(!screen.frame().log_focused && !screen.frame().asks_focused);
}

/// Tab visits the asks pane once an ask arrives.
#[test]
fn test_tab_visits_the_asks_once_one_arrives() {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 10)],
        vec![],
    ));
    screen.key(Key::Down);
    assert!(!screen.frame().asks_waiting);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 10)],
        vec![ask("ask-a", "brisk-copper-moth")],
    ));
    assert!(screen.frame().asks_waiting);
    screen.key(Key::Tab);
    assert!(screen.frame().asks_focused);
}

/// The focus leaves the asks pane when its last ask is gone.
#[test]
fn test_the_focus_leaves_the_asks_when_the_last_ask_is_gone() {
    let mut screen = waiting_with("rm -rf build/", "Bash");
    screen.key(Key::Tab);
    assert!(screen.frame().asks_focused);
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 10)],
        vec![],
    ));
    let frame = screen.frame();
    assert!(!frame.asks_focused && !frame.asks_waiting, "{frame:?}");
}

fn named(name: &str, owner: &str, started: i64) -> v1::Session {
    v1::Session {
        name: name.to_string(),
        owner: owner.to_string(),
        start_time: Some(daemon_proto::google::protobuf::Timestamp {
            seconds: started,
            nanos: 0,
        }),
        ..v1::Session::default()
    }
}

fn row_names(sessions: Vec<v1::Session>) -> Vec<(usize, String)> {
    let mut screen = Screen::new("this project", None);
    screen.apply(snapshot(sessions, vec![]));
    screen
        .rows()
        .into_iter()
        .map(|(depth, s)| (depth, s.name.clone()))
        .collect()
}

/// A session with no name and no owner is a root, not its own child, so the tree walk cannot loop.
#[test]
fn an_unnamed_ownerless_session_is_a_root_and_not_its_own_child() {
    let rows = row_names(vec![
        named("", "", 10),
        named("projects/p/sessions/other", "", 20),
    ]);
    assert_eq!(rows.len(), 2, "each session once: {rows:?}");
    assert!(rows.iter().all(|(depth, _)| *depth == 0), "{rows:?}");
}

/// Sessions that own each other are each shown once instead of looping.
#[test]
fn sessions_that_own_each_other_are_each_shown_once() {
    let a = "projects/p/sessions/a";
    let b = "projects/p/sessions/b";
    let rows = row_names(vec![named(a, b, 10), named(b, a, 20)]);
    let mut names: Vec<&str> = rows.iter().map(|(_, n)| n.as_str()).collect();
    names.sort();
    assert_eq!(names, vec![a, b], "{rows:?}");
}

/// A session that owns itself is shown once, as a root.
#[test]
fn a_session_that_owns_itself_is_shown_once_as_a_root() {
    let a = "projects/p/sessions/a";
    let rows = row_names(vec![named(a, a, 10)]);
    assert_eq!(rows, vec![(0, a.to_string())]);
}

fn outboxed(phase: v1::session_outbox::Phase, entries: u32) -> Screen {
    let mut screen = Screen::new("p", None);
    screen.apply(v1::TopEvent {
        event: Some(v1::top_event::Event::Snapshot(v1::TopSnapshot {
            sessions: vec![v1::Session {
                outbox: Some(v1::SessionOutbox {
                    phase: phase as i32,
                    entries,
                    oldest: None,
                }),
                ..session("brisk-copper-moth", "", "", 100)
            }],
            approvals: Vec::new(),
        })),
    });
    screen
}

/// A session whose records wait in its outbox says so on its row, with how
/// many wait, while the daemon is up and the session lives.
#[test]
fn test_a_row_says_how_many_records_its_queued_outbox_holds() {
    let screen = outboxed(v1::session_outbox::Phase::Queued, 3);
    let row = &screen.frame().rows[0];
    assert!(row.contains("queued 3"), "{row}");
}

/// A row says how many records its draining outbox took.
#[test]
fn test_a_row_says_how_many_records_its_draining_outbox_took() {
    let screen = outboxed(v1::session_outbox::Phase::Draining, 2);
    let row = &screen.frame().rows[0];
    assert!(row.contains("draining 2"), "{row}");
}

/// A clear outbox is the usual state of a session: its row says nothing of it.
#[test]
fn test_a_row_says_nothing_of_a_clear_outbox() {
    let screen = outboxed(v1::session_outbox::Phase::Clear, 0);
    let row = &screen.frame().rows[0];
    assert!(!row.contains("clear") && !row.contains("queued"), "{row}");
}

/// B1: the deck keys its asks by the ask's id, not the name it is listed
/// under: when the first of two same-named asks settles the second takes
/// its name, and the second's own settle (told under that name) must still
/// clear it from the waiting asks.
#[test]
fn test_asks_are_keyed_by_id_so_a_renumbered_ask_settles_where_it_stands() {
    let mut screen = Screen::new("this project", None);
    let with_uid = |name: &str, uid: &str| v1::Approval {
        uid: uid.to_string(),
        ..ask(name, "brisk-copper-moth")
    };
    screen.apply(snapshot(
        vec![session("brisk-copper-moth", "", "", 20)],
        vec![with_uid("ask-a", "run:1"), with_uid("ask-a-2", "run:2")],
    ));
    let settle = |ask: v1::Approval| v1::TopEvent {
        event: Some(v1::top_event::Event::ApprovalSettled(
            v1::TopApprovalSettled {
                approval: Some(v1::Approval {
                    state: "answered".to_string(),
                    ..ask
                }),
            },
        )),
    };
    screen.apply(settle(with_uid("ask-a", "run:1")));
    // The second now lists as `ask-a`; it settles under that name.
    screen.apply(settle(with_uid("ask-a", "run:2")));
    assert!(
        !screen.has_waiting_asks(),
        "the renumbered ask is settled, not left under its old name"
    );
}
