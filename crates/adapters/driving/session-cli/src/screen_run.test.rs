//! The screen's loop over a scripted watch and scripted keys: what the
//! frames come to, what is answered, and what the watch is asked for.

use std::cell::RefCell;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use clap::Parser;
use daemon_proto::v1;
use daemon_proto::v1::log_lifecycle::Kind;

use super::{drive, DeckAnswers, Display, Input, Looks, BATCH};
use crate::deck::{Deck, DeckFeed, DeckSource, Within};
use crate::screen::{Frame, Key};
use crate::Failure;

fn command(line: &[&str]) -> Deck {
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        deck: Deck,
    }
    Cli::parse_from(std::iter::once("deck").chain(line.iter().copied())).deck
}

fn session(harp: &str, agent: &str) -> v1::Session {
    v1::Session {
        name: format!("projects/p/sessions/{harp}"),
        agent: agent.to_string(),
        state: v1::session::State::Live as i32,
        ..v1::Session::default()
    }
}

fn ask() -> v1::Approval {
    v1::Approval {
        name: "projects/p/approvals/ask-a".to_string(),
        child: "projects/p/sessions/brisk-copper-moth".to_string(),
        tool_name: "Bash".to_string(),
        input_excerpt: "rm -rf build/".to_string(),
        state: "waiting".to_string(),
        options: ["allow-once", "allow-always"]
            .map(|id| v1::ApprovalOption {
                id: id.to_string(),
                kind: id.replace('-', "_"),
                label: String::new(),
                rule: "Bash(rm -rf build/)".to_string(),
            })
            .to_vec(),
        ..v1::Approval::default()
    }
}

fn snapshot() -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Snapshot(v1::TopSnapshot {
            sessions: vec![
                session("amber-quiet-heron", ""),
                session("brisk-copper-moth", "reviewer"),
            ],
            approvals: vec![ask()],
        })),
    }
}

/// A watch that says its snapshot once and then nothing.
struct Feed(Option<v1::TopEvent>);

/// A watch that says each event in turn, a `None` being a tick of silence.
struct Paced(std::collections::VecDeque<Option<v1::TopEvent>>);

impl DeckFeed for Paced {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        None
    }

    fn within(&mut self, _: Duration) -> Within {
        match self.0.pop_front() {
            Some(Some(event)) => Within::Event(Box::new(event)),
            _ => Within::Idle,
        }
    }
}

impl DeckFeed for Feed {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        self.0.take().map(Ok)
    }

    fn within(&mut self, _: Duration) -> Within {
        match self.0.take() {
            Some(event) => Within::Event(Box::new(event)),
            None => Within::Idle,
        }
    }
}

/// A daemon that serves every time, and remembers the logs asked for.
#[derive(Default)]
struct Source {
    logs: RefCell<Vec<bool>>,
    /// The `ended` of each watch opened.
    ended: RefCell<Vec<bool>>,
}

impl DeckSource for Source {
    fn open(
        &self,
        _: bool,
        make: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        let request = make("projects/p", "projects/p")?;
        self.logs.borrow_mut().push(request.all_logs);
        self.ended.borrow_mut().push(request.ended);
        Ok(Some(Box::new(Feed(Some(snapshot())))))
    }

    fn wait(&self) {}
    fn backoff(&self) -> daemon_api_client::Backoff {
        daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
    }
}

#[derive(Default)]
struct Answers {
    answered: RefCell<Vec<String>>,
    /// `send`, `close` and `stop` as they were asked.
    acted: RefCell<Vec<String>>,
}

impl DeckAnswers for Answers {
    fn answer(&self, _: &v1::Approval, option: &str) -> Result<String, String> {
        self.answered.borrow_mut().push(option.to_string());
        Ok(format!("answered {option}"))
    }

    fn send(&self, session: &str, delivery: &str, text: &str) -> Result<String, String> {
        self.acted
            .borrow_mut()
            .push(format!("send {session} {delivery} {text}"));
        Ok("m-1 recorded".to_string())
    }

    fn title(&self, session: &str, title: &str) -> Result<String, String> {
        self.acted
            .borrow_mut()
            .push(format!("title {session} {title}"));
        Ok("titled".to_string())
    }

    fn agent_descriptions(&self, project: &str) -> Result<Vec<(String, String)>, String> {
        self.acted.borrow_mut().push(format!("agents {project}"));
        Ok(vec![(
            "reviewer".to_string(),
            "Reviews a change".to_string(),
        )])
    }

    fn describe_agent(
        &self,
        project: &str,
        agent: &str,
        description: &str,
    ) -> Result<String, String> {
        self.acted
            .borrow_mut()
            .push(format!("describe {project} {agent} {description}"));
        Ok("described".to_string())
    }

    fn retitle(&self, session: &str) -> Result<String, String> {
        self.acted.borrow_mut().push(format!("retitle {session}"));
        Ok("retitle requested".to_string())
    }

    fn close(&self, session: &str) -> Result<String, String> {
        self.acted.borrow_mut().push(format!("close {session}"));
        Ok("closed".to_string())
    }

    fn stop(&self, session: &str) -> Result<String, String> {
        self.acted.borrow_mut().push(format!("stop {session}"));
        Err("brisk-copper-moth has no run to stop".to_string())
    }
}

/// Draws into a list, and after each frame sends the next scripted input,
/// so the keys come once the screen shows what they are for.
struct Scripted {
    frames: Vec<Frame>,
    script: std::vec::IntoIter<Vec<Input>>,
    send: Sender<Input>,
}

impl Display for Scripted {
    fn draw(&mut self, frame: &Frame) -> Result<(), Failure> {
        self.frames.push(Frame {
            header: frame.header.clone(),
            status: frame.status.clone(),
            columns: frame.columns.clone(),
            rows: frame.rows.clone(),
            selected: frame.selected,
            asks_title: frame.asks_title.clone(),
            asks: frame.asks.clone(),
            log_title: frame.log_title.clone(),
            log: frame.log.clone(),
            details: frame.details.clone(),
            alerts: frame.alerts.clone(),
            bell: frame.bell,
            small: frame.small.clone(),
            ..Frame::default()
        });
        if frame.rows.is_empty() {
            return Ok(());
        }
        if let Some(group) = self.script.next() {
            for input in group {
                let _ = self.send.send(input);
            }
        }
        Ok(())
    }
}

fn run(line: &[&str], script: Vec<Vec<Input>>) -> (Vec<Frame>, Source, Answers) {
    let (send, keys) = channel();
    let mut display = Scripted {
        frames: Vec::new(),
        script: script.into_iter(),
        send,
    };
    let source = Source::default();
    let answers = Answers::default();
    drive(&command(line), &source, &answers, &keys, &mut display).unwrap();
    (display.frames, source, answers)
}

fn key(key: Key) -> Input {
    Input::Key(key)
}

fn quit() -> Input {
    key(Key::Char('q'))
}

/// The screen draws nothing until the watch has spoken, so no empty inbox flashes before the first snapshot.
#[test]
fn it_draws_nothing_until_the_watch_has_spoken_and_then_the_rows() {
    let (frames, ..) = run(&[], vec![vec![quit()]]);
    // The first frame is the snapshot's: no empty inbox is drawn before it.
    assert_eq!(frames[0].rows.len(), 2, "{} frames", frames.len());
    assert!(frames[0].status.is_empty(), "{:?}", frames[0].status);
}

/// Moving the selection keeps the one open watch, which already carries every log, instead of reopening it.
#[test]
fn moving_the_selection_keeps_the_one_watch_that_carries_every_log() {
    let (_, source, _) = run(&[], vec![vec![key(Key::Down)], vec![quit()]]);
    let asked = source.logs.borrow();
    assert_eq!(*asked, [true], "the watch was opened again");
}

/// The ended sessions are left out of the watch unless `--ended` asks, and
/// `e` turns them on or off: each turn opens the watch again, asking for what
/// is now wanted, and the screen says which.
#[test]
fn the_ended_key_opens_the_watch_again_asking_for_the_ended_or_not() {
    let (frames, source, _) = run(
        &[],
        vec![
            vec![key(Key::Char('e'))],
            vec![key(Key::Char('e'))],
            vec![quit()],
        ],
    );
    assert_eq!(*source.ended.borrow(), [false, true, false]);
    assert!(
        frames
            .iter()
            .any(|f| f.status.iter().any(|l| l.contains("ended sessions shown"))),
        "shown is said"
    );
    assert!(
        frames
            .iter()
            .any(|f| f.status.iter().any(|l| l.contains("ended sessions hidden"))),
        "hidden is said"
    );
}

/// `--ended` opens the first watch asking for ended sessions, and `e` turns them off.
#[test]
fn the_ended_flag_starts_the_watch_asking_for_them_and_the_key_turns_them_off() {
    let (_, source, _) = run(&["--ended"], vec![vec![key(Key::Char('e'))], vec![quit()]]);
    assert_eq!(*source.ended.borrow(), [true, false]);
}

/// A digit in the asks pane answers the ask with that option, as the user, and the screen says so.
#[test]
fn a_digit_in_the_asks_answers_as_the_user_and_the_screen_says_so() {
    let script = vec![
        vec![
            Input::Line("down".to_string()),
            Input::Line("tab".to_string()),
            Input::Line("1".to_string()),
        ],
        vec![quit()],
    ];
    let (frames, _, answers) = run(&[], script);
    assert_eq!(*answers.answered.borrow(), ["allow-once".to_string()]);
    let last = frames.last().unwrap();
    assert!(
        last.status.iter().any(|l| l == "answered allow-once"),
        "{:?}",
        last.status
    );
}

/// An `allow-always` option is sent at once, with no confirmation prompt first.
#[test]
fn an_allow_always_is_answered_at_once_and_never_asked_first() {
    let script = vec![vec![key(Key::Down), key(Key::Digit(2))], vec![quit()]];
    let (frames, _, answers) = run(&[], script);
    assert!(frames
        .iter()
        .all(|f| f.status.iter().all(|l| !l.contains("[y/N]"))));
    assert_eq!(*answers.answered.borrow(), ["allow-always".to_string()]);
}

/// A filter typed on a line narrows the table to the matching sessions and names the filter in the header.
#[test]
fn a_filter_typed_on_a_line_narrows_the_table() {
    let script = vec![
        vec![key(Key::Char('f'))],
        vec![Input::Line("agent=reviewer".to_string())],
        vec![quit()],
    ];
    let (frames, ..) = run(&[], script);
    let narrowed = frames
        .iter()
        .rev()
        .find(|f| f.header.contains("agent=reviewer"))
        .unwrap();
    assert_eq!(narrowed.rows.len(), 1);
}

/// When the watch ends the screen loop returns instead of hanging.
#[test]
fn a_watch_that_ends_ends_the_screen() {
    struct Ends;
    impl DeckFeed for Ends {
        fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
            None
        }
    }
    struct Gone;
    impl DeckSource for Gone {
        fn open(
            &self,
            _: bool,
            _: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
        ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
            Ok(Some(Box::new(Ends)))
        }
        fn wait(&self) {}
        fn backoff(&self) -> daemon_api_client::Backoff {
            daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
        }
    }
    let (_send, keys) = channel();
    let mut display = Scripted {
        frames: Vec::new(),
        script: Vec::new().into_iter(),
        send: _send,
    };
    drive(
        &command(&[]),
        &Gone,
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
}

/// A new ask arriving after the snapshot rings the bell on exactly the frame that shows it, and the snapshot's own asks ring nothing.
#[test]
fn test_a_new_ask_is_drawn_with_the_bell_once_and_no_other_frame_rings() {
    struct Asked;
    impl DeckSource for Asked {
        fn open(
            &self,
            _: bool,
            _: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
        ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
            let mut second = ask();
            second.name = "projects/p/approvals/ask-b".to_string();
            let asked = v1::TopEvent {
                event: Some(v1::top_event::Event::ApprovalAsked(v1::TopApprovalAsked {
                    approval: Some(second),
                })),
            };
            // The ask comes in a later pass than the snapshot: what the watch
            // holds together is one frame.
            Ok(Some(Box::new(Paced(
                vec![Some(snapshot()), None, Some(asked)].into(),
            ))))
        }
        fn wait(&self) {}
        fn backoff(&self) -> daemon_api_client::Backoff {
            daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
        }
    }
    let (send, keys) = channel();
    let mut display = Scripted {
        frames: Vec::new(),
        script: vec![vec![], vec![quit()]].into_iter(),
        send,
    };
    drive(
        &command(&[]),
        &Asked,
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
    let bells: Vec<bool> = display.frames.iter().map(|f| f.bell).collect();
    assert_eq!(
        bells,
        [true, true],
        "the snapshot's ask rings at open, the new ask rings once"
    );
}

/// A display whose clock a test sets, drawing into a list.
struct Clocked {
    now: i64,
    frames: Vec<Frame>,
    quit: Sender<Input>,
}

impl Display for Clocked {
    fn now(&self) -> i64 {
        self.now
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), Failure> {
        self.frames.push(Frame {
            header: frame.header.clone(),
            status: frame.status.clone(),
            columns: frame.columns.clone(),
            rows: frame.rows.clone(),
            selected: frame.selected,
            asks_title: frame.asks_title.clone(),
            asks: frame.asks.clone(),
            log_title: frame.log_title.clone(),
            log: frame.log.clone(),
            alerts: frame.alerts.clone(),
            bell: frame.bell,
            ..Frame::default()
        });
        let _ = self.quit.send(quit());
        Ok(())
    }
}

/// A daemon whose one session changed state at second 1000.
struct Aged;

impl DeckSource for Aged {
    fn open(
        &self,
        _: bool,
        _: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        let mut aged = session("amber-quiet-heron", "");
        aged.state_change_time = Some(daemon_proto::google::protobuf::Timestamp {
            seconds: 1_000,
            nanos: 0,
        });
        Ok(Some(Box::new(Feed(Some(v1::TopEvent {
            event: Some(v1::top_event::Event::Snapshot(v1::TopSnapshot {
                sessions: vec![aged],
                approvals: vec![],
            })),
        })))))
    }

    fn wait(&self) {}
    fn backoff(&self) -> daemon_api_client::Backoff {
        daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
    }
}

/// A row's state timer counts from the display's clock, not the system's.
#[test]
fn test_the_loop_counts_a_rows_timer_by_the_displays_clock() {
    let (send, keys) = channel();
    let mut display = Clocked {
        now: 1_000 + 7 * 3600,
        frames: Vec::new(),
        quit: send,
    };
    drive(
        &command(&[]),
        &Aged,
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
    let row = &display.frames[0].rows[0];
    assert!(row.contains("live 7h"), "{row}");
}

/// A watch holding its snapshot and then `backlog` log events (all of them
/// at once, or for ever when `None`), counting what was taken.
struct Backlog {
    snapshot: Option<v1::TopEvent>,
    left: Option<usize>,
    taken: std::rc::Rc<std::cell::Cell<usize>>,
}

impl DeckFeed for Backlog {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        None
    }

    fn within(&mut self, _: Duration) -> Within {
        if let Some(event) = self.snapshot.take() {
            self.taken.set(self.taken.get() + 1);
            return Within::Event(Box::new(event));
        }
        match self.left.as_mut() {
            Some(0) => Within::Idle,
            left => {
                if let Some(n) = left {
                    *n -= 1;
                }
                self.taken.set(self.taken.get() + 1);
                Within::Event(Box::new(lifecycle_log("amber-quiet-heron", Kind::Started)))
            }
        }
    }
}

struct Backlogged {
    left: Option<usize>,
    taken: std::rc::Rc<std::cell::Cell<usize>>,
}

impl DeckSource for Backlogged {
    fn open(
        &self,
        _: bool,
        _: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        Ok(Some(Box::new(Backlog {
            snapshot: Some(snapshot()),
            left: self.left,
            taken: self.taken.clone(),
        })))
    }

    fn wait(&self) {}
    fn backoff(&self) -> daemon_api_client::Backoff {
        daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
    }
}

/// Records how many events the watch had given when each frame was drawn,
/// and quits at the first.
struct Counting {
    taken: std::rc::Rc<std::cell::Cell<usize>>,
    at_frames: Vec<usize>,
    quit: Sender<Input>,
}

impl Display for Counting {
    fn draw(&mut self, _: &Frame) -> Result<(), Failure> {
        self.at_frames.push(self.taken.get());
        let _ = self.quit.send(quit());
        Ok(())
    }
}

fn counted(left: Option<usize>) -> Vec<usize> {
    let taken = std::rc::Rc::new(std::cell::Cell::new(0));
    let (send, keys) = channel();
    let mut display = Counting {
        taken: taken.clone(),
        at_frames: Vec::new(),
        quit: send,
    };
    drive(
        &command(&[]),
        &Backlogged { left, taken },
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
    display.at_frames
}

/// A backlog already waiting is applied before the first frame is drawn, so the screen never shows a half-replayed state.
#[test]
fn a_backlog_already_waiting_is_applied_before_the_first_frame() {
    let at = counted(Some(200));
    assert_eq!(at[0], 201, "the first frame was drawn mid-replay: {at:?}");
}

/// A watch that never runs dry still lets the loop draw and read keys, since each pass takes a bounded batch.
#[test]
fn a_watch_that_never_runs_dry_still_draws_and_hears_the_keys() {
    let at = counted(None);
    // The loop returned (the key was heard) and the frame was drawn after a
    // bounded batch, not after the whole of an endless backlog.
    assert!(at[0] > 1 && at[0] <= BATCH + 1, "{at:?}");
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

/// A display that wraps the text seam and sends its scripted input after the
/// first frame, keeping what the seam wrote.
struct Seamed<'a> {
    seam: super::Frames<'a>,
    send: Sender<Input>,
    frames: usize,
}

impl Display for Seamed<'_> {
    fn consumed(&mut self, lines: usize) {
        self.seam.consumed(lines);
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), Failure> {
        self.seam.draw(frame)?;
        self.frames += 1;
        if self.frames == 1 {
            // A line that names no key changes nothing on the screen.
            let _ = self.send.send(Input::Line("nonsense".to_string()));
        } else {
            let _ = self.send.send(Input::Key(Key::Char('q')));
        }
        Ok(())
    }
}

/// The text seam closes every frame with a count of input lines consumed, so a script knows which of its lines have taken effect.
#[test]
fn the_text_seam_says_in_every_frame_how_many_input_lines_were_consumed() {
    let (send, keys) = channel();
    let mut out = Vec::new();
    let mut display = Seamed {
        seam: super::Frames(&mut out, 0, 0),
        send,
        frames: 0,
    };
    drive(
        &command(&[]),
        &Source::default(),
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    let counts: Vec<&str> = text.lines().filter(|l| l.starts_with("keys: ")).collect();
    assert_eq!(counts.first(), Some(&"keys: 0"), "{text}");
    // The unnamed line was read and said so in a frame of its own.
    assert!(counts.contains(&"keys: 1"), "{text}");
    assert!(
        text.contains("keys: 1\n---\n"),
        "keys closes its frame: {text}"
    );
}

/// Answers that are all refused, so what the screen says of a refusal is seen.
struct Refusing;

impl DeckAnswers for Refusing {
    fn answer(&self, _: &v1::Approval, _: &str) -> Result<String, String> {
        Err("ask-a is not answerable here".to_string())
    }
}

/// The refusal of an answer is drawn even when a key typed meanwhile would have cleared the status.
#[test]
fn a_refused_answer_is_drawn_even_when_a_key_was_typed_while_it_was_made() {
    let (send, keys) = channel();
    let mut display = Scripted {
        frames: Vec::new(),
        // After the first frame: the answering digit and, behind it in the
        // same breath, a key that would clear what the answer said.
        script: vec![
            vec![
                key(Key::Down),
                key(Key::Tab),
                key(Key::Digit(1)),
                key(Key::Tab),
            ],
            vec![quit()],
        ]
        .into_iter(),
        send,
    };
    drive(
        &command(&[]),
        &Source::default(),
        &Refusing,
        &keys,
        &mut display,
    )
    .unwrap();
    assert!(
        display
            .frames
            .iter()
            .any(|f| f.status.iter().any(|l| l == "ask-a is not answerable here")),
        "{:?}",
        display.frames.iter().map(|f| &f.status).collect::<Vec<_>>()
    );
}

fn small_said() -> Option<String> {
    Some("terminal too small (needs 40x10)".to_string())
}

/// A resize is drawn at once even when the frame's content is unchanged.
#[test]
fn test_a_resize_is_drawn_at_once_though_the_screen_says_the_same() {
    let script = vec![
        vec![Input::Resize(100, 30)],
        vec![Input::Resize(101, 30)],
        vec![quit()],
    ];
    let (frames, ..) = run(&[], script);
    // The snapshot's frame, then one for each resize: none waits for news.
    assert_eq!(frames.len(), 3, "{} frames", frames.len());
}

/// A terminal made too small says so, and growing it again draws the whole table.
#[test]
fn test_a_terminal_made_too_small_and_big_again_says_so_and_then_draws_all() {
    let script = vec![
        vec![Input::Resize(100, 30)],
        vec![Input::Resize(30, 8)],
        vec![Input::Resize(100, 30)],
        vec![quit()],
    ];
    let (frames, ..) = run(&[], script);
    assert_eq!(frames[0].small, None);
    assert_eq!(frames[1].small, None);
    assert_eq!(frames[2].small, small_said());
    assert_eq!(frames[3].small, None);
    assert_eq!(frames[3].rows.len(), 2, "the table is back");
}

/// A `resize WxH` line on the text seam resizes the screen.
#[test]
fn test_a_seam_line_names_a_resize() {
    let script = vec![
        vec![Input::Line("resize 20x5".to_string())],
        vec![Input::Line("resize 80x24".to_string())],
        vec![quit()],
    ];
    let (frames, ..) = run(&[], script);
    assert_eq!(frames[1].small, small_said());
    assert_eq!(frames[2].small, None);
}

/// A prompt open during a resize stays open, so what was being typed is not lost.
#[test]
fn test_a_prompt_open_while_the_terminal_is_resized_is_still_open_after() {
    let script = vec![
        vec![key(Key::Char('f'))],
        vec![Input::Line("resize 20x5".to_string())],
        vec![Input::Line("resize 80x24".to_string())],
        vec![Input::Line("agent=reviewer".to_string())],
        vec![quit()],
    ];
    let (frames, ..) = run(&[], script);
    let filtered = frames.last().expect("a frame");
    assert_eq!(filtered.rows.len(), 1, "{:?}", filtered.rows);
    assert!(
        filtered.header.contains("agent=reviewer"),
        "{}",
        filtered.header
    );
}

/// A scripted display that has a size of its own from the start.
struct Sized(Scripted, (u16, u16));

impl Display for Sized {
    fn size(&self) -> Option<(u16, u16)> {
        Some(self.1)
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), Failure> {
        self.0.draw(frame)
    }
}

/// A display that starts below the minimum size draws the too-small message as its first frame.
#[test]
fn test_a_display_that_starts_too_small_draws_the_message_first() {
    let (send, keys) = channel();
    let scripted = Scripted {
        frames: Vec::new(),
        script: vec![vec![quit()]].into_iter(),
        send,
    };
    let mut display = Sized(scripted, (10, 3));
    drive(
        &command(&[]),
        &Source::default(),
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
    assert_eq!(display.0.frames[0].small, small_said());
}

/// Only a well-formed `resize WxH` line within range is a resize; anything else is not.
#[test]
fn test_resize_lines_are_not_mistaken_for_malformed_ones() {
    use super::resized;
    assert_eq!(resized("resize 80x24"), Some((80, 24)));
    assert_eq!(resized("resize 80"), None);
    assert_eq!(resized("resize axb"), None);
    assert_eq!(resized("80x24"), None);
    assert_eq!(resized("resize 70000x24"), None);
}

/// With the details open the screen reads the agent's description from the
/// daemon (`DeckAnswers::agent_descriptions`), shows it, and `a` writes the
/// one typed through the call `agent edit --description` makes
/// (`DeckAnswers::describe_agent`); the description is then read again.
#[test]
fn test_the_agent_description_is_read_shown_and_written_from_the_details() {
    let script = vec![
        vec![key(Key::Down), key(Key::Char('d'))],
        vec![
            key(Key::Char('a')),
            Input::Line("Reviews a Rust change".to_string()),
        ],
        vec![quit()],
    ];
    let (frames, _, answers) = run(&[], script);
    let acted = answers.acted.borrow();
    assert!(
        acted.contains(&"describe projects/p reviewer Reviews a Rust change".to_string()),
        "{acted:?}"
    );
    let reads = acted.iter().filter(|a| a.starts_with("agents ")).count();
    assert_eq!(
        reads, 2,
        "read once to show, once more after the write: {acted:?}"
    );
    assert!(
        frames
            .iter()
            .any(|f| f.details.join("\n").contains("Reviews a change")),
        "the description was shown"
    );
}

/// The deck's title edit and retitle make the same client calls as `session title`, and Esc writes no title.
#[test]
fn test_title_and_retitle_are_asked_of_the_daemon_and_cancelled_by_esc() {
    let script = vec![
        vec![
            key(Key::Down),
            key(Key::Char('t')),
            Input::Line("the auth refactor".to_string()),
        ],
        vec![key(Key::Char('t')), key(Key::Char('z')), key(Key::Esc)],
        vec![key(Key::Char('g'))],
        vec![quit()],
    ];
    let (_, _, answers) = run(&[], script);
    let acted = answers.acted.borrow();
    assert_eq!(acted.len(), 2, "{acted:?}");
    assert!(
        acted[0].starts_with("title projects/p/sessions/")
            && acted[0].ends_with(" the auth refactor"),
        "{acted:?}"
    );
    assert!(
        acted[1].starts_with("retitle projects/p/sessions/"),
        "{acted:?}"
    );
}

/// Message, close and stop are asked of the daemon and its answer or refusal is said in the status line.
#[test]
fn test_message_close_and_stop_are_asked_of_the_daemon_and_said_as_the_status() {
    let script = vec![
        vec![
            key(Key::Down),
            key(Key::Char('m')),
            Input::Line("hello".to_string()),
            Input::Line("wake".to_string()),
        ],
        vec![key(Key::Char('c')), key(Key::Char('y'))],
        vec![key(Key::Char('x')), key(Key::Char('y'))],
        vec![quit()],
    ];
    let (frames, _, answers) = run(&[], script);
    let acted = answers.acted.borrow();
    assert_eq!(acted.len(), 3, "{acted:?}");
    assert!(
        acted[0].starts_with("send projects/p/sessions/") && acted[0].ends_with(" wake hello"),
        "{acted:?}"
    );
    assert!(
        acted[1].starts_with("close projects/p/sessions/"),
        "{acted:?}"
    );
    assert!(
        acted[2].starts_with("stop projects/p/sessions/"),
        "{acted:?}"
    );
    let said: Vec<&str> = frames
        .iter()
        .flat_map(|f| f.status.iter().map(String::as_str))
        .collect();
    for line in [
        "m-1 recorded",
        "closed",
        "brisk-copper-moth has no run to stop",
    ] {
        assert!(said.contains(&line), "{line} in {said:?}");
    }
}

fn scope_in_header(line: &[&str]) -> String {
    let (frames, ..) = run(line, vec![vec![quit()]]);
    let header = &frames[0].header;
    let after = header
        .split("scope: ")
        .nth(1)
        .expect("a scope in the header");
    after.split("  filter").next().unwrap().to_string()
}

/// The header names the scope the command watches: every project, this project or the one session.
#[test]
fn test_the_header_names_the_scope_the_command_watches() {
    assert_eq!(scope_in_header(&[]), "every project");
    assert_eq!(scope_in_header(&["--here"]), "this project");
    assert_eq!(
        scope_in_header(&["projects/p/sessions/brisk-copper-moth"]),
        "brisk-copper-moth"
    );
}

/// A display that gives only what it must, so the trait's defaults stand.
struct Plain;

impl Display for Plain {
    fn draw(&mut self, _: &Frame) -> Result<(), Failure> {
        Ok(())
    }
}

/// A display that overrides nothing draws ASCII icons and reports no size of its own.
#[test]
fn test_a_display_with_no_opinion_draws_ascii_icons_and_has_no_size_of_its_own() {
    assert_eq!(Plain.icon(), crate::screen::ICON_ASCII);
    assert_eq!(Plain.fault_icon(), crate::screen::FAULT_ASCII);
    assert!(!Plain.icon().is_empty());
    assert!(!Plain.fault_icon().is_empty());
    assert_eq!(Plain.size(), None);
}

/// The default display clock is the system's, and the text seam's clock runs ahead of it by its configured offset.
#[test]
fn test_the_default_clock_is_the_systems_and_the_seams_runs_ahead_by_its_offset() {
    let before = super::system_now();
    assert!(before > 1_700_000_000, "{before}");
    let now = Plain.now();
    assert!((before..before + 5).contains(&now), "{now} vs {before}");
    let mut out = Vec::new();
    let ahead = super::Frames(&mut out, 3600, 0).now();
    assert!(
        (before + 3600..before + 3605).contains(&ahead),
        "{ahead} vs {before}"
    );
}

/// An answers source that implements only `answer` refuses message, close and stop rather than pretending to act.
#[test]
fn test_the_default_answers_refuse_a_message_a_close_and_a_stop() {
    struct Bare;
    impl DeckAnswers for Bare {
        fn answer(&self, _: &v1::Approval, _: &str) -> Result<String, String> {
            Ok(String::new())
        }
    }
    assert!(Bare.send("s", "inform", "hi").is_err());
    assert!(Bare.close("s").is_err());
    assert!(Bare.stop("s").is_err());
}

struct Silent {
    reopens: bool,
}

impl DeckFeed for Silent {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        None
    }
    fn within(&mut self, _: Duration) -> Within {
        Within::Idle
    }
    fn reopened_when_idle(&self) -> bool {
        self.reopens
    }
}

fn pass(reopens: bool, idle: u32) -> (bool, u32) {
    let mut screen = crate::screen::Screen::new("this project", None);
    let mut idle = idle;
    let drained = super::drained(&mut Silent { reopens }, &mut screen, &mut idle);
    (matches!(drained, super::Drained::Reopen), idle)
}

/// An idle watch counts ticks and is reopened after ten only if it asks to be.
#[test]
fn test_an_idle_watch_counts_ticks_and_is_reopened_only_when_it_asks_after_ten() {
    assert_eq!(pass(true, 0), (false, 1));
    assert_eq!(pass(true, 8), (false, 9));
    assert_eq!(pass(true, 9), (true, 0));
    assert_eq!(pass(false, 50), (false, 51));
}

/// An idle reading after an event in the same pass is the end of a backlog, not idleness, so the idle count resets.
#[test]
fn test_an_idle_after_an_event_in_one_pass_is_the_backlogs_end_not_idleness() {
    struct OneThenIdle(Option<v1::TopEvent>);
    impl DeckFeed for OneThenIdle {
        fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
            None
        }
        fn within(&mut self, _: Duration) -> Within {
            match self.0.take() {
                Some(event) => Within::Event(Box::new(event)),
                None => Within::Idle,
            }
        }
        fn reopened_when_idle(&self) -> bool {
            true
        }
    }
    let mut screen = crate::screen::Screen::new("this project", None);
    let mut idle = 9;
    let drained = super::drained(&mut OneThenIdle(Some(snapshot())), &mut screen, &mut idle);
    assert!(matches!(drained, super::Drained::Open));
    assert_eq!(idle, 0);
}

/// With no daemon serving, the screen looks again at backed-off intervals rather than on every input tick.
#[test]
fn test_with_no_daemon_serving_it_looks_again_only_every_half_second() {
    struct Absent(std::cell::Cell<usize>);
    impl DeckSource for Absent {
        fn open(
            &self,
            _: bool,
            _: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
        ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
            self.0.set(self.0.get() + 1);
            Ok(None)
        }
        fn wait(&self) {}
        fn backoff(&self) -> daemon_api_client::Backoff {
            daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
        }
    }
    let (send, keys) = channel();
    let quitter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1300));
        let _ = send.send(quit());
    });
    let (dead, _unused) = channel();
    let mut display = Scripted {
        frames: Vec::new(),
        script: Vec::new().into_iter(),
        send: dead,
    };
    let source = Absent(std::cell::Cell::new(0));
    drive(
        &command(&[]),
        &source,
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
    quitter.join().unwrap();
    // Looks at about 0, 0.5 and 1.0 seconds; a look on every 50 ms tick
    // would be over twenty.
    assert!((2..=5).contains(&source.0.get()), "{}", source.0.get());
}

/// The screen looks for a daemon after the shared backoff: a short wait, then
/// each wait twice the last up to the cap; a daemon found starts it over, and
/// a person asking to reopen looks at once.
#[test]
fn the_screen_looks_for_a_daemon_at_growing_delays_and_starts_over_when_one_is_found() {
    let t0 = std::time::Instant::now();
    let ms = Duration::from_millis;
    let mut looks = Looks::new(daemon_api_client::Backoff::for_deadline(
        daemon_api_client::backoff::DEFAULT_WAIT,
    ));
    assert!(looks.due(t0), "the first look is at once");
    looks.took(t0);
    assert!(!looks.due(t0 + ms(49)));
    assert!(looks.due(t0 + ms(50)));
    looks.took(t0 + ms(50));
    assert!(!looks.due(t0 + ms(50 + 99)));
    assert!(looks.due(t0 + ms(50 + 100)));
    looks.took(t0 + ms(150));
    assert!(!looks.due(t0 + ms(150 + 199)));
    assert!(looks.due(t0 + ms(150 + 200)));
    // A daemon found: the next one lost is looked for quickly again.
    looks.found();
    looks.took(t0 + ms(1000));
    assert!(looks.due(t0 + ms(1050)));
    // A person who asks to reopen is not made to wait.
    looks.took(t0 + ms(2000));
    looks.at_once();
    assert!(looks.due(t0 + ms(2000)));
}

/// A watch that says its snapshot, is silent for `idles` ticks, says
/// `after` (if any), is silent again for `idles` ticks and then quits.
struct Quiet {
    snapshot: Option<v1::TopEvent>,
    idles: usize,
    after: Option<v1::TopEvent>,
    quit: Sender<Input>,
}

impl DeckFeed for Quiet {
    fn next(&mut self) -> Option<Result<v1::TopEvent, Failure>> {
        None
    }

    fn within(&mut self, _: Duration) -> Within {
        if let Some(event) = self.snapshot.take() {
            return Within::Event(Box::new(event));
        }
        if self.idles == 0 {
            match self.after.take() {
                Some(event) => {
                    self.idles = 100;
                    return Within::Event(Box::new(event));
                }
                None => {
                    let _ = self.quit.send(quit());
                    return Within::Idle;
                }
            }
        }
        self.idles -= 1;
        Within::Idle
    }
}

struct Quietly {
    feed: RefCell<Option<Quiet>>,
}

impl DeckSource for Quietly {
    fn open(
        &self,
        _: bool,
        _: &dyn Fn(&str, &str) -> Result<v1::WatchTopRequest, Failure>,
    ) -> Result<Option<Box<dyn DeckFeed>>, Failure> {
        Ok(self.feed.borrow_mut().take().map(|f| Box::new(f) as _))
    }

    fn wait(&self) {}
    fn backoff(&self) -> daemon_api_client::Backoff {
        daemon_api_client::Backoff::for_deadline(daemon_api_client::backoff::DEFAULT_WAIT)
    }
}

/// A display on a paused clock that counts the frames drawn.
struct Paused {
    drawn: usize,
}

impl Display for Paused {
    fn now(&self) -> i64 {
        1_000
    }

    fn draw(&mut self, _: &Frame) -> Result<(), Failure> {
        self.drawn += 1;
        Ok(())
    }
}

/// The frames built and drawn by a loop over `idles` silent ticks with the
/// clock paused, and again when `after` arrives.
fn built_over(idles: usize, after: Option<v1::TopEvent>) -> (usize, usize) {
    let (send, keys) = channel();
    let source = Quietly {
        feed: RefCell::new(Some(Quiet {
            snapshot: Some(snapshot()),
            idles,
            after,
            quit: send,
        })),
    };
    let mut display = Paused { drawn: 0 };
    let before = crate::screen::FRAMES_BUILT.with(std::cell::Cell::get);
    drive(
        &command(&[]),
        &source,
        &Answers::default(),
        &keys,
        &mut display,
    )
    .unwrap();
    let built = crate::screen::FRAMES_BUILT.with(std::cell::Cell::get) - before;
    (built, display.drawn)
}

/// Idle ticks on a paused clock build no new frames, so an idle screen costs no repainting.
#[test]
fn test_an_idle_loop_on_a_paused_clock_builds_no_frame_as_ticks_pass() {
    let (few, _) = built_over(5, None);
    let (many, _) = built_over(500, None);
    assert_eq!(many, few, "idle ticks built frames: {few} then {many}");
}

/// A change arriving after idle ticks is built into a frame and drawn.
#[test]
fn test_a_change_after_idle_ticks_is_built_and_drawn() {
    let (built, drawn) = built_over(50, Some(lifecycle_log("amber-quiet-heron", Kind::Started)));
    let (idle_built, idle_drawn) = built_over(50, None);
    assert!(built > idle_built, "the event built no frame");
    assert!(drawn >= idle_drawn);
}
