use super::*;

/// A steer that Claude read inside a running tool may have no hook: its message is written and no turn is said to run. An urgent
/// that comes then, on an idle terminal, asks for no cut; a crash right after must not look like a cut on purpose.
#[test]
fn on_a_terminal_a_written_message_is_no_turn_and_only_the_hooks_say_one_runs() {
    let mut ledger = Ledger::default();
    ledger.begin("u1", &MessageId::from("m1"));
    ledger.written("u1");
    assert!(ledger.turn_runs(), "the ledger counts a written message");
    assert!(!a_turn_runs(WorkerAt::Terminal, &ledger));
    assert!(
        a_turn_runs(WorkerAt::Pipes, &ledger),
        "a pipe knows its messages"
    );
    let (first, _) = ledger.prompted(&[MessageId::from("m1")]);
    assert!(first);
    assert!(
        a_turn_runs(WorkerAt::Terminal, &ledger),
        "the hook said a turn began"
    );
    ledger.stopped();
    assert!(!a_turn_runs(WorkerAt::Terminal, &ledger));
}
