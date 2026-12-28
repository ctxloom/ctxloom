use super::*;

/// A finished turn's text above the limit is cut in the worker's copy at a character, and the copy says so.
#[test]
fn a_text_above_the_limit_is_cut_at_a_character_and_says_so() {
    let text = "\u{e9}".repeat(WORKER_TEXT_LIMIT);
    let copy = worker_copy(&text);
    assert!(copy.len() < text.len());
    assert!(copy.starts_with("\u{e9}"));
    assert!(copy.contains("cut here"));
    assert!(copy.contains(&text.len().to_string()));
}

#[test]
fn a_text_within_the_limit_is_kept_whole() {
    let text = "x".repeat(WORKER_TEXT_LIMIT);
    assert_eq!(worker_copy(&text), text);
}

/// A usage limit that lifts at a time is read from the end's detail.
#[test]
fn the_time_a_limit_lifts_is_read_from_the_detail() {
    assert!(limit_until("limit-until:1798761600 the program said").is_some());
    assert!(limit_until("the program exited").is_none());
}

/// The run's end is stamped by the clock that the process was given (ctxloom's, which a scenario moves), not by the machine's: the
/// restarts that follow are planned on it.
#[test]
fn the_time_of_a_runs_end_is_the_given_clocks() {
    struct Fixed;
    impl worker_ports::Clock for Fixed {
        fn now(&self) -> worker_ports::At {
            worker_ports::At::from_unix(std::time::Duration::from_secs(42))
        }
        fn sleep_until(&self, _: worker_ports::At) -> futures::future::BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }
    let names = Names::default().with_clock(Arc::new(Fixed));
    let machine =
        angzarr_embedded::Timestamp::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    assert_eq!(
        names.stamp(machine),
        angzarr_embedded::Timestamp::UNIX_EPOCH + std::time::Duration::from_secs(42)
    );
    assert_eq!(
        Names::default().stamp(machine),
        machine,
        "no clock given: the event's own"
    );
}

/// What an ask would do is cut for the worker above the limit of a text, and says so; below it, it is the program's bytes.
#[test]
fn what_an_ask_would_do_is_cut_for_the_worker_and_says_so() {
    let small = br#"{"command":"rm -rf build/"}"#;
    assert_eq!(ask_copy(small), small);
    let big = format!("{{\"command\":\"{}\"}}", "x".repeat(2 * WORKER_TEXT_LIMIT));
    let copy = String::from_utf8(ask_copy(big.as_bytes())).expect("text");
    assert!(copy.len() < big.len());
    assert!(copy.contains("cut here"), "{}", &copy[copy.len() - 120..]);
}
