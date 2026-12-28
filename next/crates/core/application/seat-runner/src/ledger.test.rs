use super::*;

/// What can be recorded, by whichever thread. The hand-over thread records `Begin`, then `Written` or `Refused`; the watcher
/// records `Began` and `Ended` in the order the agent said them, and `Exit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ev {
    Begin(u8),
    Written(u8),
    Refused(u8),
    Began(u8),
    Ended(u8),
    Exit,
}

fn uuid(m: u8) -> String {
    format!("u{m}")
}

fn apply(ledger: &mut Ledger, ev: Ev) {
    match ev {
        Ev::Begin(m) => ledger.begin(&uuid(m), &MessageId::from(format!("m{m}"))),
        Ev::Written(m) => ledger.written(&uuid(m)),
        Ev::Refused(m) => ledger.forget(&uuid(m)),
        Ev::Began(_) => ledger.turn_began(),
        Ev::Ended(m) => {
            ledger.turn_ended(&[uuid(m)]);
        }
        Ev::Exit => ledger.exited(),
    }
}

/// Every order of `events` that keeps each pair of `before` in its order.
fn orders(events: &[Ev], before: &[(Ev, Ev)]) -> Vec<Vec<Ev>> {
    fn go(left: &mut Vec<Ev>, before: &[(Ev, Ev)], done: &mut Vec<Ev>, into: &mut Vec<Vec<Ev>>) {
        if left.is_empty() {
            into.push(done.clone());
            return;
        }
        for at in 0..left.len() {
            let next = left[at];
            if before.iter().any(|(a, b)| *b == next && left.contains(a)) {
                continue;
            }
            left.remove(at);
            done.push(next);
            go(left, before, done, into);
            done.pop();
            left.insert(at, next);
        }
    }
    let mut into = Vec::new();
    go(&mut events.to_vec(), before, &mut Vec::new(), &mut into);
    into
}

/// What is true of the run after `seen`, whatever order the threads recorded it in: a wake is taken when no message that was
/// begun, and not refused, is unanswered, and the agent has not exited.
fn takes_a_wake(seen: &[Ev]) -> bool {
    let began = |m| seen.contains(&Ev::Begin(m)) && !seen.contains(&Ev::Refused(m));
    let unanswered = |m| began(m) && !seen.contains(&Ev::Ended(m));
    !seen.contains(&Ev::Exit) && !(0..4).any(unanswered)
}

/// Each order of the facts of a run: a later wake is taken exactly when no turn runs, a message once begun is never new
/// again (so nothing is given twice), and one that was refused is new again.
fn all_orders_agree(events: &[Ev], before: &[(Ev, Ev)]) -> usize {
    let all = orders(events, before);
    for order in &all {
        let mut ledger = Ledger::default();
        let mut exited = false;
        for (n, ev) in order.iter().enumerate() {
            apply(&mut ledger, *ev);
            exited |= *ev == Ev::Exit;
            let seen = &order[..=n];
            assert_eq!(
                !exited && !ledger.turn_runs(),
                takes_a_wake(seen),
                "after {seen:?}"
            );
            for m in 0..4u8 {
                let begun = seen.contains(&Ev::Begin(m)) && !seen.contains(&Ev::Refused(m));
                assert_eq!(
                    ledger.answer(&uuid(m)).is_some(),
                    begun,
                    "message {m} after {seen:?}"
                );
            }
        }
    }
    all.len()
}

/// A wake is written, its turn begins and ends; the order in which the hand-over's note of the write and the agent's two
/// words are recorded is every order there is.
#[test]
fn a_wakes_turn_in_every_order_of_the_two_threads() {
    use Ev::*;
    let n = all_orders_agree(
        &[Begin(1), Written(1), Began(1), Ended(1)],
        &[
            (Begin(1), Written(1)),
            (Begin(1), Began(1)),
            (Began(1), Ended(1)),
        ],
    );
    assert_eq!(n, 3);
}

/// An interrupt is written while the first turn runs; its own turn begins after the cut turn ended. A wake waits for both, in
/// every order of the four threads' facts.
#[test]
fn an_interrupts_turn_in_every_order_of_the_two_threads() {
    use Ev::*;
    let n = all_orders_agree(
        &[
            Begin(1),
            Written(1),
            Began(1),
            Ended(1),
            Begin(2),
            Written(2),
            Began(2),
            Ended(2),
        ],
        &[
            (Begin(1), Written(1)),
            (Begin(1), Began(1)),
            (Began(1), Ended(1)),
            (Begin(2), Written(2)),
            (Begin(2), Began(2)),
            (Began(2), Ended(2)),
            (Ended(1), Began(2)),
            (Written(1), Begin(2)),
        ],
    );
    assert!(n > 10, "{n}");
}

/// A message that was refused leaves nothing behind, and a message written after it is a turn of its own.
#[test]
fn a_refusal_changes_nothing_in_every_order() {
    use Ev::*;
    all_orders_agree(
        &[
            Begin(1),
            Refused(1),
            Begin(2),
            Written(2),
            Began(2),
            Ended(2),
        ],
        &[
            (Begin(1), Refused(1)),
            (Begin(2), Written(2)),
            (Begin(2), Began(2)),
            (Began(2), Ended(2)),
        ],
    );
}

/// An exit at any moment leaves no turn that a wake would wait for.
#[test]
fn an_exit_in_every_order_ends_every_wait() {
    use Ev::*;
    all_orders_agree(
        &[Begin(1), Written(1), Began(1), Ended(1), Exit],
        &[
            (Begin(1), Written(1)),
            (Begin(1), Began(1)),
            (Began(1), Ended(1)),
            (Ended(1), Exit),
        ],
    );
    all_orders_agree(&[Begin(1), Written(1), Exit], &[(Begin(1), Written(1))]);
}

/// A message that is given again, before, while and after it was written, is told what it is and never begun again.
#[test]
fn a_message_handed_over_again_is_answered_and_not_new() {
    let mut ledger = Ledger::default();
    assert!(ledger.answer("u").is_none());
    ledger.begin("u", &MessageId::from("m"));
    assert!(matches!(
        ledger.answer("u"),
        Some(Err(NotGiven::MaybeGiven(_)))
    ));
    ledger.written("u");
    assert_eq!(ledger.answer("u"), Some(Ok(())));
    ledger.turn_ended(&["u".to_string()]);
    assert_eq!(ledger.answer("u"), Some(Ok(())));
    // A message that may have reached the program stays maybe until a turn names it.
    ledger.begin("v", &MessageId::from("n"));
    ledger.maybe("v", "held".to_string());
    assert!(matches!(
        ledger.answer("v"),
        Some(Err(NotGiven::MaybeGiven(_)))
    ));
    assert!(!ledger.turn_runs());
}

/// A terminal's prompt names the messages it holds by the ids of their tags: those are taken by the turn, and the stop that ends the turn
/// answers them. A prompt that the person typed holds none and takes none; an id that no message has is ignored.
#[test]
fn a_terminals_prompt_takes_the_messages_it_names_and_a_stop_answers_them() {
    let mut ledger = Ledger::default();
    for (uuid, name) in [("u1", "m1"), ("u2", "m2"), ("u3", "m3")] {
        ledger.begin(uuid, &MessageId::from(name));
        ledger.written(uuid);
    }
    let (first, taken) = ledger.prompted(&[MessageId::from("m1")]);
    assert!(first, "the first prompt begins a turn");
    assert_eq!(taken, vec![MessageId::from("m1")]);
    assert!(ledger.turn_runs());
    // Another prompt of the same turn; an id that no message has is ignored.
    let (first, taken) = ledger.prompted(&[MessageId::from("m2"), MessageId::from("unknown")]);
    assert!(!first);
    assert_eq!(taken, vec![MessageId::from("m2")]);
    assert_eq!(
        ledger.stopped(),
        vec![MessageId::from("m1"), MessageId::from("m2")]
    );
    // m3 was never in a prompt: it is not known to be answered, and the agent may be given it again after a crash.
    assert_eq!(ledger.answer("u3"), Some(Ok(())));
    assert!(
        ledger.turn_runs(),
        "m3 is written and no turn has answered it"
    );
    // A prompt that the person typed takes no message, though one waits.
    let (first, taken) = ledger.prompted(&[]);
    assert!(first && taken.is_empty());
    assert!(ledger.stopped().is_empty());
    assert!(ledger.turn_runs(), "m3 is still not answered");
}

/// A message that was refused after it was begun is not taken by a prompt that names it.
#[test]
fn a_refused_message_is_not_taken_by_a_terminals_prompt() {
    let mut ledger = Ledger::default();
    ledger.begin("u1", &MessageId::from("m1"));
    ledger.forget("u1");
    assert!(ledger.prompted(&[MessageId::from("m1")]).1.is_empty());
}

/// What the agent took up before it was started is written and unanswered: a turn runs, a message of that id is not written again,
/// and the first turn that ends answers it, whether it names a message (a steer joined it) or none.
#[test]
fn messages_taken_up_at_the_start_are_answered_by_the_first_turn_that_ends() {
    for named in [Vec::new(), vec![uuid(9)]] {
        let mut ledger = Ledger::default();
        ledger.took("held-1", &MessageId::from("m1"));
        ledger.took("held-2", &MessageId::from("m2"));
        ledger.begin(&uuid(9), &MessageId::from("m9"));
        ledger.written(&uuid(9));
        assert!(ledger.turn_runs());
        assert!(
            matches!(ledger.answer("held-1"), Some(Ok(()))),
            "a message that is held is never written again"
        );
        let answered = ledger.turn_ended(&named);
        let mut names: Vec<String> = answered.iter().map(ToString::to_string).collect();
        names.sort();
        let mut want = vec!["m1".to_owned(), "m2".to_owned()];
        if !named.is_empty() {
            want.push("m9".to_owned());
        }
        assert_eq!(names, want);
        ledger.written(&uuid(9));
        assert!(
            !ledger.turn_runs() || named.is_empty(),
            "nothing is left that a turn runs for, unless a message was written and not named"
        );
        // Only the first turn answers them.
        assert!(ledger.turn_ended(&[]).is_empty());
    }
}

/// RUN-FEED-004: a message that the run decided to hand over and no call has begun yet is a turn that goes on, though it is no
/// turn that runs (a wake is not refused for it, an interrupt cuts nothing for it). It never undoes what is further on.
#[test]
fn a_message_decided_on_keeps_a_turn_going_until_it_is_begun_or_given_up() {
    let mut ledger = Ledger::default();
    let m = MessageId::from("m1");
    assert!(!ledger.turn_goes_on());
    ledger.decide(&uuid(1), &m);
    assert!(ledger.turn_goes_on(), "decided on, and not begun");
    assert!(!ledger.turn_runs(), "but no turn runs for it");
    assert!(
        ledger.answer(&uuid(1)).is_none(),
        "it is new to the call that begins it"
    );
    ledger.begin(&uuid(1), &m);
    ledger.written(&uuid(1));
    ledger.decide(&uuid(1), &m);
    assert!(
        ledger.answer(&uuid(1)).is_some(),
        "deciding again changes what is written"
    );
    ledger.turn_ended(&[uuid(1)]);
    assert!(!ledger.turn_goes_on());
    ledger.decide(&uuid(2), &MessageId::from("m2"));
    ledger.forget(&uuid(2));
    assert!(!ledger.turn_goes_on(), "given up before it was begun");
}
