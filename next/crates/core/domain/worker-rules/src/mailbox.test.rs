use super::*;
use crate::lowered;
use std::collections::{BTreeMap, BTreeSet};

const ALL: [Way; 4] = [Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt];

fn id(s: &str) -> MessageId {
    MessageId::from(s)
}
fn ids(list: &[&str]) -> Vec<MessageId> {
    list.iter().map(|s| id(s)).collect()
}
fn give_all(mail: &mut Mailbox, turn: Turn, ways: &[Way]) -> Vec<MessageId> {
    let mut order = Vec::new();
    while let Some(offer) = mail.next(turn, ways) {
        assert!(mail.given(&offer.id));
        order.push(offer.id);
    }
    order
}

/// RUN-FEED-004: interrupt, urgent, steer, wake; the oldest first within a way.
#[test]
fn five_waiting_messages_go_in_the_order_of_their_urgency_and_age() {
    let mut mail = Mailbox::default();
    for (name, way) in [
        ("one", Way::Wake),
        ("two", Way::Wake),
        ("three", Way::Steer),
        ("four", Way::Urgent),
        ("five", Way::Interrupt),
    ] {
        assert_eq!(mail.accept(id(name), way, false), Accepted::New);
    }
    assert_eq!(
        mail.waiting(),
        ids(&["five", "four", "three", "one", "two"])
    );
    assert_eq!(
        give_all(&mut mail, Turn::None, &ALL),
        ids(&["five", "four", "three", "one", "two"])
    );
    assert!(mail.waiting().is_empty());
}

/// RUN-FEED-001: the same id twice is known, and the first stays as it was; the same words under two ids are two messages.
#[test]
fn the_same_id_is_known_and_the_same_words_under_two_ids_are_two() {
    let mut mail = Mailbox::default();
    assert_eq!(mail.accept(id("m1"), Way::Wake, false), Accepted::New);
    assert_eq!(mail.accept(id("m1"), Way::Interrupt, true), Accepted::Known);
    assert_eq!(mail.accept(id("m2"), Way::Wake, false), Accepted::New);
    assert_eq!(mail.waiting(), ids(&["m1", "m2"]));
    assert_eq!(
        mail.next(Turn::None, &ALL),
        Some(Offer {
            id: id("m1"),
            way: Way::Wake,
            retry: false
        })
    );
    // still known once given, once answered, and once cut
    let one = id("m1");
    assert!(mail.given(&one));
    assert_eq!(mail.accept(id("m1"), Way::Wake, false), Accepted::Known);
    mail.answered(&[one]);
    assert_eq!(mail.accept(id("m1"), Way::Wake, false), Accepted::Known);
    assert_eq!(mail.waiting(), ids(&["m2"]));
}

/// RUN-FEED-010/005: in a running turn a wake waits; the rest go at once, lowered to what the agent has; a list without a wake does not panic.
#[test]
fn a_running_turn_holds_a_wake_and_takes_the_rest_lowered() {
    let mut mail = Mailbox::default();
    mail.accept(id("w"), Way::Wake, false);
    assert_eq!(mail.next(Turn::Running, &ALL), None);
    assert_eq!(mail.next(Turn::None, &ALL).map(|o| o.way), Some(Way::Wake));
    mail.accept(id("u"), Way::Urgent, false);
    assert_eq!(
        mail.next(Turn::Running, &[Way::Wake, Way::Steer]),
        Some(Offer {
            id: id("u"),
            way: Way::Steer,
            retry: false
        })
    );
    // an agent that has only a wake: the urgent one waits, as a wake does
    assert_eq!(mail.next(Turn::Running, &[Way::Wake]), None);
    // no wake in the list, and no way at all: nothing panics, everything is a wake
    assert_eq!(
        mail.next(Turn::Running, &[Way::Steer]).map(|o| o.way),
        Some(Way::Steer)
    );
    assert_eq!(mail.next(Turn::Running, &[]), None);
    assert_eq!(mail.next(Turn::None, &[]).map(|o| o.way), Some(Way::Wake));
}

/// RUN-FEED-002: a message that the agent refuses is not offered until a turn ends, and then it is, once; it is not lost meanwhile.
#[test]
fn a_refused_message_is_offered_again_when_the_next_turn_is_taken() {
    let mut mail = Mailbox::default();
    mail.accept(id("docs"), Way::Steer, false);
    mail.accept(id("later"), Way::Wake, false);
    assert!(mail.given(&id("docs")));
    mail.refused(&id("docs"));
    assert!(mail.unanswered().is_empty());
    assert_eq!(mail.waiting(), ids(&["docs", "later"]));
    // while that turn runs it is not offered again, and does not stand in front of the others
    assert_eq!(mail.next(Turn::Running, &ALL), None);
    assert_eq!(mail.next(Turn::None, &ALL).map(|o| o.id), Some(id("later")));
    // the turn ends
    mail.answered(&[]);
    assert_eq!(mail.next(Turn::None, &ALL).map(|o| o.id), Some(id("docs")));
}

/// RUN-FEED-002 and WORKER-LOST: a crash gives again what was given and not answered, in the order given, marked as a retry, and not what a finished turn answered.
#[test]
fn a_crash_gives_again_what_no_turn_answered() {
    let mut mail = Mailbox::default();
    mail.accept(id("plan"), Way::Wake, false);
    mail.accept(id("tests"), Way::Wake, false);
    mail.accept(id("docs"), Way::Steer, false);
    mail.accept(id("fresh"), Way::Wake, false);
    assert!(mail.given(&id("plan")));
    mail.answered(&[id("plan")]);
    assert!(mail.given(&id("tests")));
    assert!(mail.given(&id("docs")));
    assert_eq!(mail.unanswered(), ids(&["tests", "docs"]));
    assert_eq!(mail.crashed(), ids(&["tests", "docs"]));
    assert!(mail.unanswered().is_empty());
    // the retried ones come, oldest first, before the one that was only waiting, and each is marked
    let offers: Vec<(MessageId, bool)> = std::iter::from_fn(|| {
        let o = mail.next(Turn::None, &ALL)?;
        mail.given(&o.id);
        Some((o.id, o.retry))
    })
    .collect();
    assert_eq!(
        offers,
        vec![
            (id("tests"), true),
            (id("docs"), true),
            (id("fresh"), false)
        ]
    );
}

/// RUN-FEED-002: a turn that was cut on purpose leaves nothing to give again; what only waited still waits.
#[test]
fn a_turn_cut_on_purpose_leaves_nothing_to_give_again() {
    let mut mail = Mailbox::default();
    mail.accept(id("tests"), Way::Wake, false);
    mail.accept(id("docs"), Way::Steer, false);
    mail.accept(id("waits"), Way::Wake, false);
    mail.refused(&id("docs")); // refused before it was given changes nothing
    assert!(mail.given(&id("tests")));
    assert!(mail.given(&id("docs")));
    mail.turn_cut();
    assert!(mail.unanswered().is_empty());
    assert!(mail.crashed().is_empty());
    assert_eq!(mail.waiting(), ids(&["waits"]));
    assert_eq!(mail.accept(id("tests"), Way::Wake, false), Accepted::Known);
}

/// A turn cut on purpose settles the messages of that turn only: an interrupt that was given before the cut turn's end was told is
/// not in the conversation yet, and is given again if its agent dies.
#[test]
fn a_cut_turn_settles_only_its_own_messages() {
    let mut mail = Mailbox::default();
    mail.accept(id("work"), Way::Wake, false);
    mail.accept(id("stop-it"), Way::Interrupt, false);
    assert!(mail.given(&id("work")));
    assert!(mail.given(&id("stop-it")));
    mail.turn_cut_of(&[id("work")]);
    assert_eq!(mail.unanswered(), ids(&["stop-it"]));
    assert_eq!(mail.crashed(), ids(&["stop-it"]));
}

/// Giving what is not waiting is refused: nothing is given twice in one run, nothing unknown or answered is given.
#[test]
fn only_a_waiting_message_can_be_given() {
    let mut mail = Mailbox::default();
    mail.accept(id("a"), Way::Wake, false);
    assert!(!mail.given(&id("nobody")));
    assert!(mail.given(&id("a")));
    assert!(!mail.given(&id("a")));
    mail.answered(&[id("a")]);
    assert!(!mail.given(&id("a")));
    mail.answered(&[id("a"), id("nobody")]);
}

/// An independent account of the same rules, kept in the simplest way, that the enumeration holds the Mailbox to.
#[derive(Clone, Default)]
struct Model {
    accepted: Vec<(MessageId, Way)>,
    waiting: Vec<MessageId>,
    held: BTreeSet<MessageId>,
    given_order: Vec<MessageId>,
    finished: BTreeSet<MessageId>,
    retried: BTreeSet<MessageId>,
    given_this_run: BTreeSet<MessageId>,
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Accept(usize),
    Offer,
    Answer,
    Refuse,
    Crash,
    Cut,
}

const OPS: [Op; 8] = [
    Op::Accept(0),
    Op::Accept(1),
    Op::Accept(2),
    Op::Offer,
    Op::Answer,
    Op::Refuse,
    Op::Crash,
    Op::Cut,
];

impl Model {
    fn way_of(&self, id: &MessageId) -> Way {
        self.accepted
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, w)| *w)
            .unwrap()
    }
    fn age(&self, id: &MessageId) -> usize {
        self.accepted.iter().position(|(i, _)| i == id).unwrap()
    }
    /// What the order says is first among those that wait and are not held.
    fn head(&self) -> Option<MessageId> {
        self.waiting
            .iter()
            .filter(|i| !self.held.contains(*i))
            .min_by_key(|i| (std::cmp::Reverse(self.sent_as(i)), self.age(i)))
            .cloned()
    }
    /// A retried message is a wake; the others keep the way they were sent in.
    fn sent_as(&self, id: &MessageId) -> Way {
        if self.retried.contains(id) {
            Way::Wake
        } else {
            self.way_of(id)
        }
    }
    fn release(&mut self) {
        self.held.clear();
    }
}

fn run(ops: &[Op], ways: &[Way]) {
    let names = ["a", "b", "c"];
    let kinds = [Way::Wake, Way::Interrupt, Way::Steer];
    let mut mail = Mailbox::default();
    let mut m = Model::default();
    for op in ops {
        let running = !m.given_order.is_empty();
        let turn = if running { Turn::Running } else { Turn::None };
        match *op {
            Op::Accept(n) => {
                let known = m.accepted.iter().any(|(i, _)| *i == id(names[n]));
                let got = mail.accept(id(names[n]), kinds[n], false);
                assert_eq!(
                    got,
                    if known {
                        Accepted::Known
                    } else {
                        Accepted::New
                    },
                    "{ops:?}"
                );
                if !known {
                    m.accepted.push((id(names[n]), kinds[n]));
                    m.waiting.push(id(names[n]));
                }
            }
            Op::Offer => {
                let offer = mail.next(turn, ways);
                let head = m.head();
                match (offer, head) {
                    (None, None) => {}
                    (None, Some(h)) => {
                        assert!(
                            running && lowered(m.sent_as(&h), ways) == Way::Wake,
                            "{ops:?}: withheld {h} without cause"
                        );
                    }
                    (Some(o), Some(h)) => {
                        assert_eq!(o.id, h, "{ops:?}: order");
                        assert_eq!(o.way, lowered(m.sent_as(&h), ways), "{ops:?}: way");
                        assert!(
                            !(running && o.way == Way::Wake),
                            "{ops:?}: a wake joined a running turn"
                        );
                        assert_eq!(o.retry, m.retried.contains(&h), "{ops:?}: retry mark");
                        assert!(!m.finished.contains(&o.id), "{ops:?}: finished given");
                        assert!(
                            m.given_this_run.insert(o.id.clone()),
                            "{ops:?}: given twice in one run"
                        );
                        assert!(mail.given(&o.id));
                        m.waiting.retain(|i| *i != o.id);
                        m.given_order.push(o.id);
                    }
                    (Some(o), None) => panic!("{ops:?}: offered {} though nothing may be", o.id),
                }
            }
            Op::Answer => {
                let ids = m.given_order.clone();
                mail.answered(&ids);
                m.finished.extend(ids);
                m.given_order.clear();
                m.release();
            }
            Op::Refuse => {
                if let Some(i) = m.given_order.pop() {
                    mail.refused(&i);
                    m.given_this_run.remove(&i);
                    m.held.insert(i.clone());
                    m.waiting.push(i);
                }
            }
            Op::Crash => {
                let again = mail.crashed();
                assert_eq!(
                    again, m.given_order,
                    "{ops:?}: crash gives again what was given, in order"
                );
                for i in m.given_order.drain(..) {
                    m.retried.insert(i.clone());
                    m.waiting.push(i);
                }
                m.given_this_run.clear();
                m.release();
            }
            Op::Cut => {
                mail.turn_cut();
                m.finished.extend(m.given_order.drain(..));
                m.release();
            }
        }
        check_state(&mail, &m, ops);
    }
}

/// After every step: the same account of what is where, and nothing lost.
fn check_state(mail: &Mailbox, m: &Model, ops: &[Op]) {
    assert_eq!(mail.unanswered(), m.given_order, "{ops:?}: unanswered");
    let mut want = m.waiting.clone();
    want.sort_by_key(|i| (std::cmp::Reverse(m.sent_as(i)), m.age(i)));
    assert_eq!(mail.waiting(), want, "{ops:?}: waiting");
    let mut seen: Vec<MessageId> = mail.waiting();
    seen.extend(mail.unanswered());
    seen.extend(m.finished.iter().cloned());
    seen.sort();
    let mut sent: Vec<MessageId> = m.accepted.iter().map(|(i, _)| i.clone()).collect();
    sent.sort();
    assert_eq!(seen, sent, "{ops:?}: something was lost or twice");
}

fn every_sequence(len: usize, ways: &[Way]) -> usize {
    let mut count = 0;
    let mut stack: Vec<Vec<Op>> = vec![Vec::new()];
    while let Some(seq) = stack.pop() {
        run(&seq, ways);
        count += 1;
        if seq.len() < len {
            for op in OPS {
                let mut next = seq.clone();
                next.push(op);
                stack.push(next);
            }
        }
    }
    count
}

/// Every sequence of up to five operations over three messages (a wake, an interrupt and a steer, each accepted more than once), for an agent with every way, one with a steer only, one with a wake only and one that lists none.
#[test]
fn every_short_sequence_keeps_the_rules() {
    assert_eq!(
        every_sequence(5, &ALL),
        (0..=5).map(|n| 8usize.pow(n)).sum::<usize>()
    );
}

#[test]
fn every_short_sequence_keeps_the_rules_for_an_agent_with_a_steer_only() {
    every_sequence(5, &[Way::Wake, Way::Steer]);
}

#[test]
fn every_short_sequence_keeps_the_rules_for_an_agent_with_a_wake_only() {
    every_sequence(5, &[Way::Wake]);
}

#[test]
fn every_short_sequence_keeps_the_rules_for_an_agent_that_lists_no_way() {
    every_sequence(5, &[]);
}

/// The messages need not be told apart by what they say: a message sent twice under two ids is two in the enumeration too.
#[test]
fn ids_not_words_tell_messages_apart() {
    let mut texts: BTreeMap<MessageId, &str> = BTreeMap::new();
    let mut mail = Mailbox::default();
    for (i, t) in [
        ("m1", "check the tests"),
        ("m2", "check the tests"),
        ("m3", "now the docs"),
    ] {
        texts.insert(id(i), t);
        mail.accept(id(i), Way::Wake, false);
    }
    let order: Vec<&str> = give_all(&mut mail, Turn::None, &ALL)
        .iter()
        .map(|i| texts[i])
        .collect();
    assert_eq!(
        order,
        ["check the tests", "check the tests", "now the docs"]
    );
}
