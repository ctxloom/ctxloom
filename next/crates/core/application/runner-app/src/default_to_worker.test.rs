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

/// What a policy of this process sent, as the facts of the worker it sends: the names of their types and the payloads.
fn sent(said: Said) -> Vec<angzarr_embedded::angzarr_router::cpb::Output> {
    said.expect("no bug").into_outputs().expect("roots")
}

fn context_of(run: &RunId) -> PolicyContext {
    let trigger = angzarr_embedded::v1::EventRef {
        stream: Some(angzarr_embedded::v1::Cover {
            aggregate: "run".to_owned(),
            root: Some(ids::run_uuid(run)),
            edition: None,
        }),
        ..Default::default()
    };
    PolicyContext::new(
        trigger,
        Uuid::from_bytes([0xcc; 16]),
        angzarr_embedded::Timestamp::constant(77, 0),
    )
}

fn known() -> (DefaultToWorker, RunId) {
    let policy = DefaultToWorker::default();
    let run = RunId::from("amber-quiet-heron.1");
    policy
        .names
        .add(WorkerName::from("amber-quiet-heron"), run.clone());
    (policy, run)
}

fn fact_of<T: angzarr_embedded::markup::DomainMessage>(
    output: &angzarr_embedded::angzarr_router::cpb::Output,
) -> T {
    use angzarr_embedded::angzarr_router::cpb::output::Body;
    let Some(Body::Fact(any)) = &output.body else {
        panic!("not a fact: {output:?}")
    };
    (*angzarr_embedded::markup::decode_message::<T>(any)
        .expect("decodes")
        .expect("of this type"))
    .clone()
}

/// The run has taken the stop that was asked: its worker is told, as a fact of the run, which the daemon waits for. The moment is the
/// process's clock's.
#[test]
fn a_stop_that_the_run_recorded_is_told_to_the_worker_as_taken() {
    let (policy, run) = known();
    let out = sent(policy.stop_asked(&run::domain::StopAsked {}, &context_of(&run)));
    assert_eq!(out.len(), 1);
    let fact: RecordStopTaken = fact_of(&out[0]);
    assert_eq!(fact.run, run.to_string());
    assert_eq!(fact.at, angzarr_embedded::Timestamp::constant(77, 0));
}

#[test]
fn a_clear_that_the_run_recorded_is_told_to_the_worker_as_taken() {
    let (policy, run) = known();
    let out = sent(policy.clear_asked(&run::domain::ClearAsked {}, &context_of(&run)));
    assert_eq!(out.len(), 1);
    let fact: RecordClearTaken = fact_of(&out[0]);
    assert_eq!(fact.run, run.to_string());
}

/// A run that this process did not begin is not its to report.
#[test]
fn a_stop_or_a_clear_of_a_run_that_this_process_does_not_hold_is_told_to_nobody() {
    let policy = DefaultToWorker::default();
    let run = RunId::from("amber-quiet-heron.1");
    assert!(sent(policy.stop_asked(&run::domain::StopAsked {}, &context_of(&run))).is_empty());
    assert!(sent(policy.clear_asked(&run::domain::ClearAsked {}, &context_of(&run))).is_empty());
}
