//! The steps of `cli/primary_loop.feature`: a primary session on a terminal, the child it launches
//! and messages, what the child's turn ends tell it, and a post its engine's socket refuses.
//!
//! The primary's engine is the daemon spec's terminal stand-in (`terminal_stub`): a stub `claude`
//! that binds the messaging socket its launch names and records every post in `posted.jsonl`, which
//! the run's own client feeds. These steps read that record; they never wait on a clock, only on a
//! fact the scenario made happen (a post recorded, a refusal recorded).

use super::*;

/// What each post on her engine's socket said, oldest first.
fn posts(w: &World) -> Vec<String> {
    let (_, posted) = w.daemon_spec.wake_socket.as_ref().expect("her socket");
    files::read(posted)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["type"] == "user")
        .filter_map(|line| line["message"]["content"].as_str().map(str::to_string))
        .collect()
}

/// `count` posts have been recorded, and no more are recorded at the moment of looking: what a
/// scenario that has made a later event happen (so any repeat of an earlier post would be in
/// front of it) reads.
fn posts_when(w: &World, count: usize) -> Vec<String> {
    let posts = until(
        w,
        &format!("{count} posts on her socket"),
        DAEMON_WAIT,
        |w| {
            let posts = posts(w);
            (posts.len() >= count).then_some(posts)
        },
    );
    assert_eq!(posts.len(), count, "her socket was posted: {posts:?}");
    posts
}

#[then(expr = "her engine's socket was posted {int} wakes in all, the last holding {string}")]
fn posted_in_all(w: &mut World, count: usize, text: String) {
    let posts = posts_when(w, count);
    assert!(
        posts.last().is_some_and(|last| last.contains(&text)),
        "the last post holds {text:?}: {posts:?}"
    );
}

#[then(expr = "her engine's socket was posted {string} once, and {string} once after it")]
fn posted_once_then(w: &mut World, first: String, then: String) {
    let posts = posts_when(w, 2);
    assert!(posts[0].contains(&first), "{first:?} first: {posts:?}");
    assert!(posts[1].contains(&then), "{then:?} second: {posts:?}");
}

#[when(expr = "{string} reports {string} to {string}")]
fn reports_to(w: &mut World, child: String, text: String, owner: String) {
    let name = session_name(w, &child);
    let mut env = env_of(w);
    env.push(("CTXLOOM_SESSION".to_string(), name));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let sent = w.common.project.run_with(
        &env,
        &[
            "session",
            "send",
            "--session",
            &owner,
            "wake",
            &text,
            "--id",
            "report-1",
        ],
    );
    assert_eq!(sent.code, 0, "{}", sent.said());
}

#[then(expr = "her engine's socket was posted {string} in exactly one of its posts")]
fn posted_in_one(w: &mut World, text: String) {
    let holding = posts(w).iter().filter(|post| post.contains(&text)).count();
    assert_eq!(holding, 1, "{:?}", posts(w));
}

/// Send `signal` to the process of her terminal's `ctxloom run`, which holds the run's client.
fn signal_her_run(w: &World, signal: &str) {
    let pid = w
        .daemon_spec
        .run
        .as_ref()
        .expect("her terminal's ctxloom run")
        .id();
    let sent = Command::new("kill")
        .args([&format!("-{signal}"), &pid.to_string()])
        .status()
        .expect("kill runs");
    assert!(
        sent.success(),
        "the SIG{signal} was sent to her ctxloom run"
    );
}

#[given("her run's client is held, so that nothing feeds her terminal")]
fn her_client_held(w: &mut World) {
    // SIGSTOP: the process that follows her run's feed takes nothing until it is let go.
    signal_her_run(w, "STOP");
}

#[when("her run's client is let go")]
fn her_client_let_go(w: &mut World) {
    signal_her_run(w, "CONT");
}

#[then(expr = "{string} lists {string} as pending")]
fn lists_as_pending(w: &mut World, harp: String, text: String) {
    until(w, &format!("{text:?} listed pending"), DAEMON_WAIT, |w| {
        shown(w, &harp)["pending"]
            .as_array()
            .is_some_and(|pending| pending.iter().any(|m| m["text"] == text.as_str()))
            .then_some(())
    });
}

#[then(
    expr = "her engine's socket was posted {string}, {string} and {string} in that order, and no more"
)]
fn posted_three_in_order(w: &mut World, first: String, second: String, third: String) {
    let posts = posts_when(w, 3);
    for (post, text) in posts.iter().zip([&first, &second, &third]) {
        assert!(
            post.contains(text.as_str()),
            "{text:?} in its place: {posts:?}"
        );
    }
}

#[then(expr = "nothing was posted on her engine's socket")]
fn nothing_posted(w: &mut World) {
    let posts = posts(w);
    assert!(posts.is_empty(), "her socket was posted: {posts:?}");
}

/// The stand-in of a terminal whose engine takes no post: it binds its socket, as claude does,
/// and then dies, leaving the socket file nothing listens on (a connect is refused).
fn refusing_terminal_stub(child: &str) -> String {
    let take = terminal_stub(child);
    let bound = "  printf '%s' \"$sock\" > \"$here/socket\"\n";
    assert!(take.contains(bound), "the stand-in's shape changed");
    take.replace(
        bound,
        &format!("  kill -9 \"$pid\"; wait \"$pid\" 2>/dev/null\n{bound}"),
    )
}

#[given(
    expr = "Alice's session {string} is idle in her terminal, whose engine's socket refuses every post"
)]
fn idle_on_a_refusing_terminal(w: &mut World, harp: String) {
    end_seeded_run(w, &harp);
    resume_on_a_terminal(w, harp, &refusing_terminal_stub(&child_stub()));
}

#[given(expr = "Alice's session {string} has ended, and was sent the wake {string}")]
fn ended_and_sent(w: &mut World, harp: String, text: String) {
    end_seeded_run(w, &harp);
    let sent = run_now(w, &["session", "send", "--session", &harp, "wake", &text]);
    assert_eq!(sent.code, 0, "{}", sent.said());
}

#[when(
    expr = "Alice resumes {string} on her terminal, the ctxloom MCP server its engine started watching it"
)]
fn resumes_on_her_terminal(w: &mut World, harp: String) {
    resume_on_a_terminal(w, harp, &terminal_stub(&child_stub()));
}

/// How many times the engine's refusal of a post is on the record of the primary's terminal run.
fn refusals(w: &World, harp: &str) -> usize {
    let record = record(w);
    let root = session_root(&record, harp).expect("her session is recorded");
    // Her terminal run is the second incarnation, her seeded run having ended.
    run_events_of(&record, &root, 2)
        .iter()
        .filter(|event| event["type"] == "FeedRefused")
        .count()
}

#[then(expr = "her engine refused the wake once, and {string} holds it")]
fn refused_once(w: &mut World, harp: String) {
    refused_times(w, 1, harp);
}

#[then(expr = "her engine refused the wake {int} times, and {string} holds it")]
fn refused_times(w: &mut World, times: usize, harp: String) {
    until(w, "the refusals recorded", DAEMON_WAIT, |w| {
        (refusals(w, &harp) >= times).then_some(())
    });
    assert_eq!(refusals(w, &harp), times);
}

#[when("her engine's socket takes posts again")]
fn socket_takes_posts(w: &mut World) {
    let (_, posted) = w.daemon_spec.wake_socket.take().expect("her socket");
    let dir = posted.parent().expect("beside the stand-in").to_path_buf();
    let socket = files::read(dir.join("socket")).expect("where it bound");
    files::remove(&socket);
    let listening = Command::new(dir.join("recorder"))
        .args([socket.as_str(), posted.to_str().expect("a path")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the socket's listener starts");
    w.daemon_spec.wake_socket = Some((Some(listening), posted));
    until(w, "her engine's socket listens", DAEMON_WAIT, |_| {
        files::exists(&socket).then_some(())
    });
}

#[when(expr = "her engine ends its turn, as its Stop hook tells {string}")]
fn her_turn_ends(w: &mut World, harp: String) {
    turn_ends(w, harp, STOP);
}

/// The prompt the fixture's Stop hook names: one turn end is one fact per prompt.
const FIXTURE_PROMPT: &str = "6f73c98d-c5b4-4d59-b470-6bfaa2590443";

#[when(expr = "her engine ends its turn on the prompt {string}, as its Stop hook tells {string}")]
fn her_turn_on_a_prompt_ends(w: &mut World, prompt: String, harp: String) {
    turn_ends(w, harp, &STOP.replace(FIXTURE_PROMPT, &prompt));
}

fn turn_ends(w: &mut World, harp: String, payload: &str) {
    let name = session_name(w, &harp);
    let mut env = env_of(w);
    env.push(("CTXLOOM_SESSION".to_string(), name.clone()));
    let uid = sessions::SessionName::parse(&name)
        .expect("a session name")
        .uid();
    // The terminal run is the session's second incarnation: the seeded run ended first.
    env.push(("CTXLOOM_RUN".to_string(), runs::run_text(&uid, 2)));
    env.push(("CTXLOOM_INCARNATION".to_string(), "2".to_string()));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut child = w
        .common
        .project
        .start_talking(&env, &["hook", "claude-code", "execute", "Stop"]);
    crate::tests::feed(child.stdin.take().expect("stdin"), payload);
    let ran = crate::tests::Ran::of(child.wait_with_output().expect("the hook finishes"));
    assert_eq!(ran.code, 0, "{}", ran.said());
    // The turn's end is a fact on the run's stream once the daemon took it.
    let record = record(w);
    let root = session_root(&record, &harp).expect("her session is recorded");
    let types: Vec<String> = run_events_of(&record, &root, 2)
        .iter()
        .filter_map(|event| event["type"].as_str().map(str::to_string))
        .collect();
    assert!(
        types.iter().any(|kind| kind == "TurnEnded"),
        "the hook's turn end is on her run: {types:?}; the hook said: {}",
        ran.said()
    );
}
