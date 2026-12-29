//! What a run decides and how its events fold, on the state alone: no store, no bus. Each test names the rule it holds.

use super::*;
use words::domain::{Ending, Loadout, TurnEnd, Way};

fn text(id: &str, way: Way) -> Text {
    Text {
        id: id.to_owned(),
        text: format!("words of {id}"),
        way,
        from: "alice".to_owned(),
        retry: false,
    }
}

fn loadout(ways: &[Way]) -> Loadout {
    Loadout {
        role: "worker".to_owned(),
        program: "claude".to_owned(),
        model: "m".to_owned(),
        effort: "e".to_owned(),
        settings: "{}".to_owned(),
        guidance: "be kind".to_owned(),
        place: "host".to_owned(),
        folder: "/work".to_owned(),
        branch: "b".to_owned(),
        prompts_on: true,
        ways: ways.to_vec(),
        fragments: Vec::new(),
        library_folder: String::new(),
        library_home: String::new(),
        items: Vec::new(),
        trusted: false,
        notes: Vec::new(),
    }
}

const ALL: &[Way] = &[Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt];

fn begin(texts: Vec<Text>, ways: &[Way]) -> BeginRun {
    BeginRun {
        worker: "amber-quiet-heron".to_owned(),
        loadout: loadout(ways),
        resume: String::new(),
        texts,
        protocol: 1,
        taken: Vec::new(),
        answered: Vec::new(),
    }
}
fn post(t: Text) -> PostMessage {
    PostMessage { text: t }
}
fn started() -> RecordAgentStarted {
    RecordAgentStarted {
        conversation: "c1".to_owned(),
        pid: 7,
        process_started: "t".to_owned(),
    }
}
fn turn_started(ids: &[&str]) -> RecordTurnStarted {
    RecordTurnStarted {
        messages: ids.iter().map(|s| (*s).to_owned()).collect(),
    }
}
fn turn_ended(ids: &[&str], how: TurnEnd) -> RecordTurnEnded {
    RecordTurnEnded {
        messages: ids.iter().map(|s| (*s).to_owned()).collect(),
        how,
        text: "said".to_owned(),
        goes_on: false,
    }
}
fn refused(id: &str) -> RecordMessageRefused {
    RecordMessageRefused {
        message: id.to_owned(),
        why: "busy".to_owned(),
    }
}
fn maybe(id: &str) -> RecordMessageMaybeGiven {
    RecordMessageMaybeGiven {
        message: id.to_owned(),
        why: "pipe broke".to_owned(),
    }
}
fn over(ending: Ending) -> RecordRunOver {
    RecordRunOver {
        ending,
        code: 0,
        signal: 0,
        detail: String::new(),
    }
}

/// A run and what happened to it: every decision is folded as the store would fold it.
struct Scene(DefaultRun);

impl Scene {
    fn new() -> Self {
        Scene(DefaultRun::default())
    }
    /// A run begun with `ways` and nothing posted.
    fn begun(ways: &[Way]) -> Self {
        let mut s = Self::new();
        s.take(s.0.begin(&begin(vec![], ways)).expect("begins"));
        s
    }
    /// A run whose agent is ready.
    fn ready(ways: &[Way]) -> Self {
        let mut s = Self::begun(ways);
        s.agent_started();
        s
    }
    fn take(&mut self, events: Vec<RunEvent>) -> Vec<RunEvent> {
        for e in &events {
            self.0.fold(e);
        }
        events
    }
    /// A message posted, and the runner ready for a hand-over at once, as it is when nothing holds it.
    fn post(&mut self, t: Text) -> Vec<RunEvent> {
        let mut events = self.post_only(t);
        events.extend(self.ready_for_hand_over());
        events
    }
    /// A message posted and nothing more: the runner has not said that it can take a hand-over.
    fn post_only(&mut self, t: Text) -> Vec<RunEvent> {
        let events = self.0.post(&post(t)).expect("accepted");
        self.take(events)
    }
    fn ready_for_hand_over(&mut self) -> Vec<RunEvent> {
        let events = self.0.ready_for_hand_over();
        self.take(events)
    }
    fn agent_started(&mut self) -> Vec<RunEvent> {
        let events = self.0.agent_started(&started());
        self.take(events)
    }
    fn turn_started(&mut self, ids: &[&str]) -> Vec<RunEvent> {
        let events = self.0.turn_started(&turn_started(ids));
        self.take(events)
    }
    fn turn_ended(&mut self, ids: &[&str], how: TurnEnd) -> Vec<RunEvent> {
        let events = self.0.turn_ended(&turn_ended(ids, how));
        self.take(events)
    }
    /// A turn that ends while the program goes on with a turn of its own for what it did not name.
    fn turn_ended_going_on(&mut self, ids: &[&str]) -> Vec<RunEvent> {
        let mut fact = turn_ended(ids, TurnEnd::Answered);
        fact.goes_on = true;
        let events = self.0.turn_ended(&fact);
        self.take(events)
    }
    fn refused(&mut self, id: &str) -> Vec<RunEvent> {
        let events = self.0.message_refused(&refused(id));
        self.take(events)
    }
    fn maybe(&mut self, id: &str) -> Vec<RunEvent> {
        let events = self.0.message_maybe_given(&maybe(id));
        self.take(events)
    }
    fn stop(&mut self) -> Vec<RunEvent> {
        let events = self.0.stop();
        self.take(events)
    }
    fn clear(&mut self) -> Vec<RunEvent> {
        let events = self.0.clear();
        self.take(events)
    }
    fn over(&mut self, ending: Ending) -> Vec<RunEvent> {
        let events = self.0.run_over(&over(ending));
        self.take(events)
    }
}

fn handed(events: &[RunEvent]) -> Vec<MessageHandedOver> {
    events
        .iter()
        .filter_map(|e| match e {
            RunEvent::MessageHandedOver(h) => Some(h.clone()),
            _ => None,
        })
        .collect()
}
fn ids(events: &[RunEvent]) -> Vec<String> {
    handed(events).into_iter().map(|h| h.message).collect()
}
fn id(s: &str) -> MessageId {
    MessageId::from(s)
}

// ---- what the run was launched with ----

/// RUN-LIFE-001: what the run was launched with is the first thing on record, whole, before anything is started.
#[test]
fn a_run_records_what_it_was_launched_with_first() {
    let cmd = begin(vec![], ALL);
    let events = DefaultRun::default().begin(&cmd).expect("begins");
    let [RunEvent::RunBegun(begun)] = events.as_slice() else {
        panic!("one RunBegun, not {events:?}");
    };
    assert_eq!(begun.loadout, cmd.loadout);
    assert_eq!(begun.worker, "amber-quiet-heron");
    assert_eq!(begun.protocol, 1);
}

/// A run begins once: a second begin is refused and records nothing.
#[test]
fn a_run_begins_once() {
    let s = Scene::begun(ALL);
    assert_eq!(s.0.begin(&begin(vec![], ALL)), Err(AlreadyBegun {}));
}

/// Texts that a run begins with (given again after a crash) wait and go in the order they came; a mark that an older record carries is
/// read and kept in the record, and changes nothing.
#[test]
fn the_texts_a_run_begins_with_wait_for_the_agent_and_an_old_retry_mark_is_only_read() {
    let mut a = text("m1", Way::Wake);
    a.retry = true;
    let mut s = Scene::new();
    let begun =
        s.0.begin(&begin(vec![a, text("m2", Way::Wake)], ALL))
            .expect("begins");
    assert!(
        matches!(&begun[..], [RunEvent::RunBegun(b)] if b.texts[0].retry),
        "an old mark is read from the record"
    );
    s.take(begun);
    assert_eq!(s.0.waiting(), [id("m1"), id("m2")]);
    let events = s.agent_started();
    let given = handed(&events);
    assert_eq!(
        given.len(),
        1,
        "one at a time: the second waits for the turn"
    );
    assert_eq!(given[0].message, "m1");
    assert_eq!(s.0.unanswered(), [id("m1")]);
}

// ---- handing over ----

/// RUN-LIFE-004: a message is recorded as posted, and as handed over only when its turn has come; nothing is handed to
/// an agent that is not ready.
#[test]
fn a_message_waits_until_the_agent_is_ready_and_is_then_handed_over_once() {
    let mut s = Scene::begun(ALL);
    let events = s.post(text("m1", Way::Wake));
    assert!(
        matches!(events.as_slice(), [RunEvent::MessagePosted(_)]),
        "{events:?}"
    );
    let events = s.agent_started();
    assert!(matches!(
        events.as_slice(),
        [RunEvent::AgentStarted(_), RunEvent::MessageHandedOver(_)]
    ));
    assert_eq!(ids(&events), ["m1"]);
    assert!(s.0.waiting().is_empty());
}

/// RUN-FEED-004: what waits waits in the run, and what goes next is decided when the runner can take it: a later message of a more
/// urgent way passes one that waits, and a way's own messages go oldest first. The runner held at "one", with "five" posted
/// last, hands over five, four and three, and the wakes wait for the turn to end.
#[test]
fn what_is_posted_while_the_runner_is_held_goes_by_urgency_when_it_is_ready() {
    let mut s = Scene::ready(ALL);
    for (id, way) in [
        ("one", Way::Wake),
        ("two", Way::Wake),
        ("three", Way::Steer),
        ("four", Way::Urgent),
        ("five", Way::Interrupt),
    ] {
        let events = s.post_only(text(id, way));
        assert!(
            matches!(events.as_slice(), [RunEvent::MessagePosted(_)]),
            "a post alone hands nothing over: {events:?}"
        );
    }
    assert_eq!(
        s.0.waiting(),
        [id("five"), id("four"), id("three"), id("one"), id("two")]
    );
    let events = s.ready_for_hand_over();
    // The interrupt goes first; what joins its turn follows at once, and the wakes wait for the turn to end.
    assert_eq!(ids(&events), ["five", "four", "three"], "{events:?}");
    let mut given = ids(&events);
    given.extend(ids(
        &s.turn_ended(&["five", "four", "three"], TurnEnd::Answered)
    ));
    given.extend(ids(&s.turn_ended(&["one"], TurnEnd::Answered)));
    assert_eq!(given, ["five", "four", "three", "one", "two"]);
}

/// RUN-FEED-004: a decision that hands several messages over says, with each, which of them follow, so that whoever acts on the
/// first knows of the rest at once: the agent may end its turn for the first before the others have been looked at, and the turn
/// that ends must then be known to go on for them.
#[test]
fn each_hand_over_of_one_decision_names_those_that_follow_it() {
    let mut s = Scene::ready(ALL);
    for (id, way) in [
        ("one", Way::Wake),
        ("three", Way::Steer),
        ("four", Way::Urgent),
        ("five", Way::Interrupt),
    ] {
        s.post_only(text(id, way));
    }
    let events = s.ready_for_hand_over();
    let after: Vec<(String, Vec<String>)> = handed(&events)
        .into_iter()
        .map(|h| (h.message, h.following))
        .collect();
    assert_eq!(
        after,
        [
            (
                "five".to_owned(),
                vec!["four".to_owned(), "three".to_owned()]
            ),
            ("four".to_owned(), vec!["three".to_owned()]),
            ("three".to_owned(), Vec::new()),
        ]
    );
}

/// A ready fact that comes before the begin (a message was posted to a run that is only wished) hands nothing over: the message is
/// kept, and given once when the run has begun and its agent is up.
#[test]
fn a_ready_runner_before_the_begin_hands_nothing_over() {
    let mut s = Scene::new();
    s.post_only(text("m1", Way::Wake));
    assert_eq!(s.ready_for_hand_over(), []);
    let begun = s.0.begin(&begin(vec![], ALL)).expect("begins");
    s.take(begun);
    assert_eq!(s.ready_for_hand_over(), []);
    assert_eq!(ids(&s.agent_started()), ["m1"]);
}

/// RUN-FEED-004, seen in the record: a program that takes each message in a turn of its own ends the first one's turn before it
/// begins the next, and says so (`goes_on`). What was given with it is still in a turn, so a wake is not handed over between the
/// two, and the wakes go in the order of their age.
#[test]
fn a_turn_goes_on_while_the_program_says_that_it_goes_on_for_what_was_given_with_it() {
    let mut s = Scene::ready(ALL);
    for (id, way) in [
        ("one", Way::Wake),
        ("three", Way::Steer),
        ("five", Way::Interrupt),
    ] {
        s.post_only(text(id, way));
    }
    assert_eq!(ids(&s.ready_for_hand_over()), ["five", "three"]);
    let events = s.turn_ended_going_on(&["five"]);
    assert_eq!(ids(&events), [] as [&str; 0], "{events:?}");
    assert_eq!(s.0.turn(), Turn::Running);
    s.turn_started(&["three"]);
    assert_eq!(ids(&s.turn_ended(&["three"], TurnEnd::Answered)), ["one"]);
}

/// A turn that names some of what was given and says nothing of going on ends: a program that is idle says so, and what it did not
/// name is not known to be answered (a terminal's steer that was read inside a tool has no hook), which must not keep a turn alive for
/// ever.
#[test]
fn a_turn_that_names_some_of_what_was_given_ends_when_the_program_does_not_go_on() {
    let mut s = Scene::ready(ALL);
    for (id, way) in [("three", Way::Steer), ("five", Way::Interrupt)] {
        s.post_only(text(id, way));
    }
    assert_eq!(ids(&s.ready_for_hand_over()), ["five", "three"]);
    s.turn_ended(&["five"], TurnEnd::Answered);
    assert_eq!(s.0.turn(), Turn::None);
    assert_eq!(ids(&s.post(text("one", Way::Wake))), ["one"]);
}

/// A refusal that is recorded after a turn started or ended (it was told late) is offered again at once: nothing later would
/// let it go, and an idle agent takes a prompt now.
#[test]
fn a_refusal_told_after_the_turn_moved_on_is_offered_again_at_once() {
    let mut s = Scene::ready(ALL);
    assert_eq!(ids(&s.post(text("m1", Way::Wake))), ["m1"]);
    // The agent's own turn ends before the refusal of m1 is told.
    s.turn_ended(&[], TurnEnd::Answered);
    assert_eq!(ids(&s.refused("m1")), ["m1"]);
    // A refusal told at once is held until a turn ends.
    assert_eq!(ids(&s.refused("m1")), [] as [&str; 0]);
    assert_eq!(ids(&s.turn_ended(&[], TurnEnd::Answered)), ["m1"]);
}

/// The runner that is ready with nothing waiting records nothing, and a second try finds nothing left to hand over.
#[test]
fn a_ready_runner_with_nothing_waiting_records_nothing_and_a_hand_over_is_decided_once() {
    let mut s = Scene::ready(ALL);
    assert_eq!(s.ready_for_hand_over(), []);
    s.post_only(text("m1", Way::Wake));
    assert_eq!(ids(&s.ready_for_hand_over()), ["m1"]);
    assert_eq!(s.ready_for_hand_over(), []);
}

/// The same id is the same message: sent twice, it is posted and handed over once.
#[test]
fn the_same_id_posted_again_records_nothing() {
    let mut s = Scene::ready(ALL);
    assert_eq!(ids(&s.post(text("m1", Way::Wake))), ["m1"]);
    assert_eq!(s.post(text("m1", Way::Wake)), []);
    s.turn_ended(&["m1"], TurnEnd::Answered);
    assert_eq!(s.post(text("m1", Way::Wake)), [], "also once answered");
}

/// A wake does not join a running turn: it waits, and goes when the turn ends. The same words under another id are another
/// message.
#[test]
fn a_wake_waits_for_the_end_of_the_running_turn() {
    let mut s = Scene::ready(ALL);
    assert_eq!(ids(&s.post(text("m1", Way::Wake))), ["m1"]);
    let events = s.post(text("m2", Way::Wake));
    assert!(matches!(events.as_slice(), [RunEvent::MessagePosted(_)]));
    assert_eq!(s.0.waiting(), [id("m2")]);
    let events = s.turn_ended(&["m1"], TurnEnd::Answered);
    assert_eq!(ids(&events), ["m2"]);
}

/// The more urgent goes first, then the oldest: the order is the mailbox's.
#[test]
fn the_more_urgent_goes_first_then_the_oldest() {
    let mut s = Scene::begun(ALL);
    for (i, way) in [(1, Way::Wake), (2, Way::Steer), (3, Way::Wake)] {
        s.post(text(&format!("m{i}"), way));
    }
    assert_eq!(ids(&s.agent_started()), ["m2"]);
    assert_eq!(ids(&s.turn_ended(&["m2"], TurnEnd::Answered)), ["m1"]);
    assert_eq!(ids(&s.turn_ended(&["m1"], TurnEnd::Answered)), ["m3"]);
}

/// A way that the agent does not have is lowered to the nearest it has, and the hand-over says the lowered way.
#[test]
fn the_way_handed_over_is_the_lowered_one() {
    let mut s = Scene::ready(&[Way::Wake, Way::Steer]);
    let events = s.post(text("m1", Way::Interrupt));
    assert_eq!(handed(&events)[0].way, Way::Steer);
}

/// A steer joins the turn that runs and is handed over at once.
#[test]
fn a_steer_joins_the_running_turn() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    assert_eq!(ids(&s.post(text("m2", Way::Steer))), ["m2"]);
}

/// An interrupt cuts the turn: what that turn was given is not given again, and the end of the cut turn, which comes
/// late, does not end the turn that the interrupt began.
#[test]
fn an_interrupt_cuts_the_turn_and_its_late_end_does_not_end_the_new_one() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    assert_eq!(ids(&s.post(text("m2", Way::Interrupt))), ["m2"]);
    assert_eq!(
        s.0.unanswered(),
        [id("m2")],
        "the cut turn's message is done, not lost"
    );
    s.post(text("m3", Way::Wake));
    let late = s.turn_ended(&["m1"], TurnEnd::Cut);
    assert_eq!(
        ids(&late),
        [] as [&str; 0],
        "the interrupt's turn still runs"
    );
    assert_eq!(s.0.turn(), Turn::Running);
    assert_eq!(ids(&s.turn_ended(&["m2"], TurnEnd::Answered)), ["m3"]);
}

/// Nothing is handed over after a stop was asked: it waits, and goes to the worker's next run.
#[test]
fn nothing_is_handed_over_after_a_stop_was_asked() {
    let mut s = Scene::begun(ALL);
    s.post(text("m1", Way::Wake));
    s.stop();
    assert_eq!(ids(&s.agent_started()), [] as [&str; 0]);
    assert_eq!(s.0.waiting(), [id("m1")]);
}

/// Every message that may join the running turn is handed over at once, in the mailbox's order: two steers that wait when
/// the agent starts both go, and a wake behind them waits for the end of the turn.
#[test]
fn every_message_that_may_join_is_handed_over_when_the_agent_starts() {
    let mut s = Scene::begun(ALL);
    for (i, way) in [(1, Way::Steer), (2, Way::Steer), (3, Way::Wake)] {
        s.post(text(&format!("m{i}"), way));
    }
    assert_eq!(ids(&s.agent_started()), ["m1", "m2"]);
    assert_eq!(s.0.waiting(), [id("m3")]);
}

/// The same when a turn starts that the agent began itself: what was refused and waits as steers all joins it.
#[test]
fn every_message_that_may_join_is_handed_over_when_a_turn_starts() {
    let mut s = Scene::ready(ALL);
    s.post(text("s1", Way::Steer));
    s.refused("s1");
    s.post(text("s2", Way::Steer));
    s.refused("s2");
    assert_eq!(ids(&s.turn_started(&["typed"])), ["s1", "s2"]);
}

/// At most one message begins or cuts a turn before the agent has said that the turn began: a second interrupt would
/// cut the first before the agent saw it. It goes when the turn is confirmed, and what may join goes with it.
#[test]
fn a_second_interrupt_does_not_cut_the_first_before_it_was_seen() {
    let mut s = Scene::begun(ALL);
    for (i, way) in [(1, Way::Interrupt), (2, Way::Interrupt), (3, Way::Steer)] {
        s.post(text(&format!("m{i}"), way));
    }
    assert_eq!(ids(&s.agent_started()), ["m1"]);
    assert_eq!(ids(&s.turn_started(&["m1"])), ["m2", "m3"]);
}

/// A refusal that leaves no turn lets the next message begin one.
#[test]
fn a_refusal_that_leaves_no_turn_lets_the_next_message_begin_one() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Interrupt));
    s.post(text("m2", Way::Interrupt));
    assert_eq!(s.0.waiting(), [id("m2")]);
    assert_eq!(ids(&s.refused("m1")), ["m2"]);
}

/// After a run's end only what somebody still needs is recorded: a late turn end (its text is the transcript's), a late
/// refusal or doubt (the worker must not take the message for lost), and a late start (it names the conversation). A late
/// turn start tells nobody anything.
#[test]
fn after_the_end_only_what_is_still_needed_is_recorded() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.over(Ending::Exited);
    assert_eq!(s.turn_started(&["m1"]), []);
    assert_eq!(s.turn_ended(&["m1"], TurnEnd::Cut).len(), 1);
    assert_eq!(s.refused("m1").len(), 1);
    assert_eq!(s.maybe("m1").len(), 1);
    assert_eq!(s.agent_started().len(), 1);
}

// ---- feeding that does not end in "given" ----

/// RUN-FEED-002: a message that the agent certainly did not take is offered again when the agent next takes a prompt,
/// which the end of a turn is.
#[test]
fn a_message_certainly_not_given_is_offered_again_when_a_turn_ends() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.refused("m1");
    assert_eq!(s.0.waiting(), [id("m1")]);
    assert_eq!(
        s.0.turn(),
        Turn::None,
        "no turn began from a message that was not taken"
    );
    assert_eq!(s.0.unanswered(), []);
    assert_eq!(
        ids(&s.turn_started(&["x"])),
        [] as [&str; 0],
        "a wake does not join a turn"
    );
    let events = s.turn_ended(&["x"], TurnEnd::Answered);
    assert_eq!(
        ids(&events),
        ["m1"],
        "offered again, once, first by its age"
    );
}

/// The same, when the agent takes a prompt of its own: a turn that starts releases what was refused.
#[test]
fn a_turn_that_starts_releases_what_was_refused() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Steer));
    s.refused("m1");
    let events = s.turn_started(&["typed"]);
    assert_eq!(ids(&events), ["m1"], "a steer joins the turn that began");
}

/// RUN-FEED-003 and plan-b: a message that was perhaps given stays given and is not offered again in this run.
#[test]
fn a_message_perhaps_given_stays_given_and_is_not_offered_again() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    let events = s.maybe("m1");
    assert!(matches!(
        events.as_slice(),
        [RunEvent::MessageMaybeGiven(_)]
    ));
    assert_eq!(s.0.unanswered(), [id("m1")]);
    assert!(s.0.waiting().is_empty());
    assert_eq!(s.0.turn(), Turn::None, "nothing says that a turn began");
    s.turn_started(&["y"]);
    let events = s.turn_ended(&["y"], TurnEnd::Answered);
    assert_eq!(ids(&events), [] as [&str; 0]);
    assert_eq!(
        s.0.unanswered(),
        [id("m1")],
        "it may have been lost, and only a crash gives it again"
    );
}

/// What a crash gives again: everything given and not answered, perhaps-given ones too, in the order given.
#[test]
fn the_end_of_a_run_says_what_was_given_and_not_answered() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.maybe("m1");
    s.post(text("m2", Way::Steer));
    s.post(text("m3", Way::Wake));
    let events = s.over(Ending::Killed);
    assert!(matches!(events.as_slice(), [RunEvent::RunOver(_)]));
    assert_eq!(
        s.0.unanswered(),
        [id("m1"), id("m2")],
        "the fold holds what a crash gives again"
    );
}

/// A turn that a usage limit ended answers nothing: its messages stay unanswered.
#[test]
fn a_turn_ended_by_a_limit_answers_nothing() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_ended(&["m1"], TurnEnd::Limit);
    assert_eq!(s.0.unanswered(), [id("m1")]);
    assert_eq!(s.0.turn(), Turn::None);
}

/// An agent that does not wait out its usage limit is about to end: what comes in after the limit waits for the next run, and is not
/// handed to an agent that cannot take it.
#[test]
fn nothing_is_given_to_an_agent_after_a_turn_that_met_a_limit() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    s.turn_ended(&["m1"], TurnEnd::Limit);
    let events = s.post(text("m2", Way::Wake));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, RunEvent::MessageHandedOver(_))),
        "{events:?}"
    );
}

/// A failed turn and a cut one are over: the messages are not given again.
#[test]
fn a_failed_or_cut_turn_leaves_its_messages_done() {
    for how in [TurnEnd::Failed, TurnEnd::Cut, TurnEnd::Answered] {
        let mut s = Scene::ready(ALL);
        s.post(text("m1", Way::Wake));
        s.turn_ended(&["m1"], how);
        assert_eq!(s.0.unanswered(), [], "{how:?}");
    }
}

/// A limit that the program waits out is recorded once for each time it names, leaves the turn running and the messages as they
/// are, and is forgotten when the turn goes on to its end; a run that is over records none.
#[test]
fn a_limit_that_is_waited_out_is_recorded_once_for_each_time_and_changes_nothing_else() {
    let waiting = |until: i64| RecordLimitWaiting { until };
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    let first = s.0.limit_waiting(&waiting(900));
    assert!(matches!(first.as_slice(), [RunEvent::LimitWaiting(e)] if e.until == 900));
    s.take(first);
    assert_eq!(s.0.turn(), Turn::Running, "the turn goes on by itself");
    assert_eq!(s.0.unanswered(), [id("m1")]);
    assert_eq!(
        s.0.limit_waiting(&waiting(900)),
        [],
        "told twice, recorded once"
    );
    assert_eq!(
        s.0.limit_waiting(&waiting(1_800)).len(),
        1,
        "the provider moved the time"
    );
    s.turn_ended(&["m1"], TurnEnd::Answered);
    assert_eq!(
        s.0.limit_waiting(&waiting(900)).len(),
        1,
        "a later limit is another"
    );
    s.over(Ending::Exited);
    assert_eq!(s.0.limit_waiting(&waiting(2_700)), []);
}

// ---- the end ----

/// RUN-LIFE-002: the end is recorded once; a second records nothing, whatever it says.
#[test]
fn the_end_is_recorded_once() {
    let mut s = Scene::ready(ALL);
    let first = s.over(Ending::Exited);
    assert!(matches!(first.as_slice(), [RunEvent::RunOver(o)] if o.ending == Ending::Exited));
    assert_eq!(s.over(Ending::Killed), []);
    assert_eq!(s.over(Ending::Exited), []);
    assert_eq!(s.0.ending(), Some(Ending::Exited));
}

/// After a stop was asked, the end is a stop: an exit, a kill or a loss that follows is the stop's, and what the program
/// said is kept as the detail of it.
#[test]
fn after_a_stop_was_asked_the_end_is_a_stop() {
    for how in [
        Ending::Exited,
        Ending::Killed,
        Ending::Lost,
        Ending::CouldNotStart,
        Ending::Limit,
    ] {
        let mut s = Scene::ready(ALL);
        assert!(matches!(s.stop().as_slice(), [RunEvent::StopAsked(_)]));
        let mut fact = over(how);
        fact.signal = 9;
        fact.detail = "killed".to_owned();
        let events = s.0.run_over(&fact);
        let [RunEvent::RunOver(o)] = events.as_slice() else {
            panic!("{events:?}")
        };
        assert_eq!(
            (o.ending, o.signal, o.detail.as_str()),
            (Ending::Stopped, 9, "killed"),
            "{how:?}"
        );
    }
}

/// When a stop and an exit cross, what was recorded first stands (both orders).
#[test]
fn what_was_recorded_first_stands_when_a_stop_and_an_exit_cross() {
    let mut exit_first = Scene::ready(ALL);
    exit_first.over(Ending::Exited);
    assert_eq!(
        exit_first.stop(),
        [],
        "a stop of an ended run records nothing"
    );
    assert_eq!(exit_first.0.ending(), Some(Ending::Exited));

    let mut stop_first = Scene::ready(ALL);
    stop_first.stop();
    stop_first.over(Ending::Exited);
    assert_eq!(stop_first.0.ending(), Some(Ending::Stopped));
}

/// A second stop of a run that is stopping records nothing, nor does a stop of an ended run: the worker has the end.
#[test]
fn a_stop_is_asked_once_and_one_of_an_ended_run_records_nothing() {
    let mut s = Scene::ready(ALL);
    assert!(matches!(s.stop().as_slice(), [RunEvent::StopAsked(_)]));
    assert_eq!(s.stop(), []);
    s.over(Ending::Exited);
    assert_eq!(s.stop(), []);
}

/// A message to an ended run is refused and says how the run ended; before the end it is accepted, also after a stop.
#[test]
fn a_message_to_an_ended_run_is_refused() {
    let mut s = Scene::ready(ALL);
    s.over(Ending::Killed);
    assert_eq!(
        s.0.post(&post(text("m1", Way::Wake))),
        Err(RunIsOver {
            ending: Ending::Killed
        })
    );
    let mut s = Scene::ready(ALL);
    s.stop();
    let events = s.post(text("m1", Way::Wake));
    assert!(matches!(events.as_slice(), [RunEvent::MessagePosted(_)]));
}

/// A run that could not start ends before its agent was ready: no hand-over follows, and its texts wait for the next run.
#[test]
fn an_end_before_the_agent_was_ready_hands_nothing_over() {
    let mut s = Scene::begun(ALL);
    s.post(text("m1", Way::Wake));
    s.over(Ending::CouldNotStart);
    assert_eq!(
        ids(&s.agent_started()),
        [] as [&str; 0],
        "a late start fact is recorded and hands nothing over"
    );
    assert_eq!(s.0.waiting(), [id("m1")]);
}

// ---- facts that come late, twice or out of order ----

/// A fact is never refused: a turn's end without its start, twice, and before the agent was ready, each leaves a sound
/// state in which the next message is still handed over once.
#[test]
fn late_twice_and_out_of_order_facts_leave_a_sound_state() {
    let mut s = Scene::begun(ALL);
    s.turn_ended(&["ghost"], TurnEnd::Answered);
    s.turn_ended(&["ghost"], TurnEnd::Answered);
    s.refused("ghost");
    s.maybe("ghost");
    assert_eq!(s.0.turn(), Turn::None);
    s.agent_started();
    s.agent_started();
    assert_eq!(ids(&s.post(text("m1", Way::Wake))), ["m1"]);
    assert_eq!(s.turn_ended(&["m1"], TurnEnd::Answered).len(), 1);
    assert_eq!(
        s.turn_ended(&["m1"], TurnEnd::Answered).len(),
        1,
        "told twice, recorded, nothing else changes"
    );
    assert_eq!(ids(&s.post(text("m2", Way::Wake))), ["m2"]);
}

/// Facts that arrive after the end are recorded and change no ending and hand nothing over.
#[test]
fn facts_after_the_end_leave_the_end_alone() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.over(Ending::Exited);
    s.turn_started(&["m1"]);
    s.turn_ended(&["m1"], TurnEnd::Cut);
    s.refused("m1");
    s.maybe("m1");
    assert_eq!(s.0.ending(), Some(Ending::Exited));
    assert_eq!(s.stop(), []);
}

// ---- generated orders ----

/// A small deterministic generator: the same seed is the same sequence.
struct Lcg(u64);
impl Lcg {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

/// Whatever order commands and facts come in, the record keeps its rules: a message is handed over at most once and after
/// it was posted, never before the agent was ready or after a stop or the end; the end is recorded once and is a stop when
/// a stop was asked first; and the run a crash would give again is exactly what was given and not answered.
#[test]
fn any_order_of_commands_and_facts_keeps_the_rules_of_the_record() {
    for seed in 0..400u64 {
        let mut rng = Lcg(seed);
        let mut s = Scene::new();
        let mut record: Vec<RunEvent> = Vec::new();
        for step in 0..40 {
            let n = rng.below(6);
            let m = format!("m{}", rng.below(5));
            let way = [Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt][rng.below(4) as usize];
            let how = [
                TurnEnd::Answered,
                TurnEnd::Failed,
                TurnEnd::Cut,
                TurnEnd::Limit,
            ][rng.below(4) as usize];
            let ending = [
                Ending::Exited,
                Ending::Killed,
                Ending::Lost,
                Ending::CouldNotStart,
                Ending::Limit,
            ][rng.below(5) as usize];
            let mut posted = false;
            let events = match rng.below(12) {
                0 if step % 7 == 0 => {
                    s.0.begin(&begin(
                        vec![text("b1", Way::Wake)],
                        &ALL[..1 + (n as usize % 4)],
                    ))
                    .unwrap_or_default()
                }
                1 | 2 => {
                    posted = true;
                    s.0.post(&post(text(&m, way))).unwrap_or_default()
                }
                10 => s.0.ready_for_hand_over(),
                3 => s.0.agent_started(&started()),
                4 => s.0.turn_started(&turn_started(&[&m])),
                5 | 6 => s.0.turn_ended(&turn_ended(&[&m], how)),
                7 => s.0.message_refused(&refused(&m)),
                8 => s.0.message_maybe_given(&maybe(&m)),
                9 if rng.below(3) == 0 => s.0.run_over(&over(ending)),
                9 => s.0.stop(),
                _ => s.0.stop(),
            };
            s.take(events.clone());
            // A post alone decides nothing: what may be given waits until the runner is ready, and then all of it goes.
            if !posted {
                assert_eq!(
                    s.0.next_hand_over(),
                    None,
                    "seed {seed}: a message that may be given now waits"
                );
            }
            record.extend(events);
        }
        check_record(&record, seed);
        let refolded = DefaultRun::folded(record.clone());
        assert_eq!(
            refolded.unanswered(),
            s.0.unanswered(),
            "seed {seed}: a fold from the record is the live state"
        );
        assert_eq!(refolded.ending(), s.0.ending(), "seed {seed}");
    }
}

fn check_record(record: &[RunEvent], seed: u64) {
    let mut posted: Vec<String> = Vec::new();
    let mut given: Vec<String> = Vec::new();
    let (mut ready, mut stopping, mut ended) = (false, false, false);
    for e in record {
        match e {
            RunEvent::RunBegun(b) => posted.extend(b.texts.iter().map(|t| t.id.clone())),
            RunEvent::MessagePosted(p) => posted.push(p.text.id.clone()),
            RunEvent::AgentStarted(_) | RunEvent::TurnStarted(_) | RunEvent::TurnEnded(_) => {
                ready = true
            }
            RunEvent::StopAsked(_) => stopping = true,
            RunEvent::MessageRefused(r) => given.retain(|m| *m != r.message),
            RunEvent::MessageHandedOver(h) => {
                assert!(ready, "seed {seed}: handed over before the agent was ready");
                assert!(
                    !stopping && !ended,
                    "seed {seed}: handed over after a stop or the end"
                );
                assert!(
                    posted.contains(&h.message),
                    "seed {seed}: handed over before it was posted"
                );
                assert!(
                    !given.contains(&h.message),
                    "seed {seed}: {} handed over twice",
                    h.message
                );
                given.push(h.message.clone());
            }
            RunEvent::RunOver(o) => {
                assert!(!ended, "seed {seed}: two ends");
                if stopping {
                    assert_eq!(o.ending, Ending::Stopped, "seed {seed}");
                }
                ended = true;
            }
            _ => {}
        }
    }
}

// ---- what an event holds ----

/// No secret has a field: no message of the run's proto or of the words has a field that could hold a login, a key or a
/// password. A login is passed on by the environment and never recorded.
#[test]
fn no_message_has_a_field_for_a_secret() {
    let protos = [
        include_str!("../proto/ctxloom/next/run/v1/run.proto"),
        include_str!("../../../wire/words/proto/ctxloom/next/words/v1/words.proto"),
    ];
    for proto in protos {
        for line in proto.lines().filter(|l| !l.trim_start().starts_with("//")) {
            let lower = line.to_lowercase();
            for word in [
                "secret",
                "token",
                "password",
                "credential",
                "api_key",
                "login",
                "bearer",
            ] {
                assert!(!lower.contains(word), "a field named for a secret: {line}");
            }
        }
    }
}

// ---- a message accepted between the worker's wish and the run's start ----

/// The worker posts a message to a run that is wished and has not begun; the runner began it with the texts it fetched, which
/// may or may not hold that message, in whichever order the two reached the run: the agent has it once.
#[test]
fn a_message_posted_to_a_run_that_has_not_begun_reaches_the_agent_once_in_any_order() {
    let m1 = || text("m1", Way::Wake);
    let m2 = || text("m2", Way::Wake);
    // (texts the run began with, posted before it began, posted after it began)
    let cases: Vec<(Vec<Text>, Vec<Text>, Vec<Text>)> = vec![
        (vec![], vec![m1()], vec![]),
        (vec![m1()], vec![m1()], vec![]),
        (vec![m1()], vec![], vec![m1()]),
        (vec![m1(), m2()], vec![m2()], vec![m1()]),
        (vec![m2()], vec![m1()], vec![m2()]),
    ];
    for (texts, before, after) in cases {
        let mut s = Scene::new();
        let mut all = Vec::new();
        for t in before {
            all.extend(s.post(t));
        }
        let begun = s.0.begin(&begin(texts, ALL)).expect("begins");
        all.extend(s.take(begun));
        all.extend(s.agent_started());
        for t in after {
            all.extend(s.post(t));
        }
        // Two wakes do not go together: the second waits for the end of the first one's turn, and is still there once.
        let mut given = ids(&all);
        let handed_once = given.len();
        given.extend(s.0.waiting().iter().map(ToString::to_string));
        given.sort();
        given.dedup();
        assert_eq!(
            given.len(),
            handed_once + s.0.waiting().len(),
            "nothing is both handed over and waiting: {all:?}"
        );
        let mut wanted: Vec<String> = all
            .iter()
            .filter_map(|e| match e {
                RunEvent::MessagePosted(p) => Some(p.text.id.clone()),
                _ => None,
            })
            .collect();
        for e in &all {
            if let RunEvent::RunBegun(b) = e {
                wanted.extend(b.texts.iter().map(|t| t.id.clone()));
            }
        }
        wanted.sort();
        wanted.dedup();
        assert_eq!(given, wanted, "each message once: {all:?}");
    }
}

// ---- RUN-FEED-001: what the agent's own conversation holds is not given again ----

fn retried(id: &str) -> Text {
    Text {
        retry: true,
        ..text(id, Way::Wake)
    }
}

fn begin_taken(texts: Vec<Text>, taken: &[&str], over: bool) -> BeginRun {
    let ids: Vec<String> = taken.iter().map(|t| (*t).to_owned()).collect();
    let (taken, answered) = if over {
        (
            Vec::new(),
            vec![Answered {
                messages: ids,
                text: "the docs are done".to_owned(),
            }],
        )
    } else {
        (ids, Vec::new())
    };
    BeginRun {
        taken,
        answered,
        ..begin(texts, ALL)
    }
}

fn handed_over(events: &[RunEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            RunEvent::MessageHandedOver(h) => Some(h.message.clone()),
            _ => None,
        })
        .collect()
}

/// The agent holds the cut turn's messages and goes on with the turn by itself: they are given and the turn is running from
/// the begin, nothing is handed over to the agent for them, and the end of that turn answers them.
#[test]
fn a_cut_turn_that_the_agent_goes_on_with_holds_its_messages_and_is_answered_by_its_end() {
    let mut s = Scene::new();
    let begun =
        s.0.begin(&begin_taken(
            vec![retried("m1"), retried("m2"), text("m3", Way::Wake)],
            &["m1", "m2"],
            false,
        ))
        .unwrap();
    assert!(matches!(begun.as_slice(), [RunEvent::RunBegun(e)] if e.taken == ["m1", "m2"]));
    s.take(begun);
    assert_eq!(s.0.turn(), Turn::Running);
    assert_eq!(
        s.0.unanswered(),
        vec![MessageId::from("m1"), MessageId::from("m2")]
    );
    // The agent is up: the new message waits for the turn that goes on, and the held ones are not offered.
    let up = s.agent_started();
    assert!(handed_over(&up).is_empty(), "{up:?}");
    assert_eq!(s.0.waiting(), vec![MessageId::from("m3")]);
    // The turn ends, naming no message, as a turn that the agent took up by itself does: the new one is given then, once.
    let ended = s.turn_ended(&[], TurnEnd::Answered);
    assert_eq!(handed_over(&ended), ["m3"]);
    // What the body says of it names the messages it answers, and those are answered.
    let mut s2 = Scene::new();
    let begun =
        s2.0.begin(&begin_taken(vec![retried("m1")], &["m1"], false))
            .unwrap();
    s2.take(begun);
    s2.agent_started();
    s2.turn_ended(&["m1"], TurnEnd::Answered);
    assert!(s2.0.unanswered().is_empty());
    assert_eq!(s2.0.turn(), Turn::None);
}

/// A message that the conversation holds is known: the same id sent again is no new message.
#[test]
fn a_taken_message_sent_again_is_known() {
    let mut s = Scene::new();
    let begun =
        s.0.begin(&begin_taken(vec![retried("m1")], &["m1"], false))
            .unwrap();
    s.take(begun);
    assert!(s.0.post(&post(text("m1", Way::Wake))).unwrap().is_empty());
}

/// The conversation shows the turn over, or a person's worker leaves it behind: the messages are answered by the begin itself, and
/// no turn runs; what is new goes to the agent as soon as it is up, and not before.
#[test]
fn a_turn_that_is_over_answers_the_messages_the_conversation_holds_at_the_begin() {
    let mut s = Scene::new();
    let begun =
        s.0.begin(&begin_taken(
            vec![retried("m1"), text("m2", Way::Wake)],
            &["m1"],
            true,
        ))
        .unwrap();
    assert!(handed_over(&begun).is_empty(), "no agent is up: {begun:?}");
    s.take(begun);
    assert_eq!(s.0.turn(), Turn::None);
    assert!(s.0.unanswered().is_empty());
    let up = s.agent_started();
    assert_eq!(handed_over(&up), ["m2"]);
}

/// A message that the conversation does not hold is given as new, in its order, with no mark that it was given before; one that
/// it cannot say anything of keeps its mark. Nothing is taken for them.
#[test]
fn what_the_conversation_does_not_hold_is_given_when_the_agent_is_up() {
    let mut s = Scene::new();
    let mut unmarked = text("m1", Way::Wake);
    unmarked.retry = false;
    let begun =
        s.0.begin(&begin_taken(vec![unmarked, retried("m2")], &[], false))
            .unwrap();
    assert_eq!(
        handed_over(&begun),
        Vec::<String>::new(),
        "the agent is not up"
    );
    s.take(begun);
    assert_eq!(s.0.turn(), Turn::None);
    let up = s.agent_started();
    assert_eq!(
        handed_over(&up),
        ["m1"],
        "a wake at a time, the oldest first"
    );
}

/// A name that is no text of the order takes nothing.
#[test]
fn a_taken_name_that_is_no_text_of_the_order_is_no_message() {
    let s = Scene::new();
    let begun =
        s.0.begin(&begin_taken(vec![retried("m1")], &["nope"], false))
            .unwrap();
    assert!(matches!(begun.as_slice(), [RunEvent::RunBegun(e)] if e.taken.is_empty()));
}

/// Every order of the same events folds to the same run, whether the store replays them or the decision folds as it goes.
#[test]
fn the_events_of_a_begin_that_took_messages_fold_the_same_way_replayed() {
    let s = Scene::new();
    let begun =
        s.0.begin(&begin_taken(vec![retried("m1")], &["m1"], false))
            .unwrap();
    let mut replayed = Scene::new();
    replayed.take(begun.clone());
    let mut folded = DefaultRun::default();
    for e in &begun {
        folded.fold(e);
    }
    assert_eq!(replayed.0, folded);
}

/// An agent that dies in its turn records no end of it: the run's end is what ends the turn, and what was given in it stays
/// unanswered, for the worker to give back.
#[test]
fn the_end_of_a_run_ends_the_turn_it_was_in_and_leaves_its_messages_unanswered() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    assert_eq!(s.0.turn(), Turn::Running);
    s.over(Ending::Killed);
    assert_eq!(s.0.turn(), Turn::None);
    assert_eq!(s.0.unanswered(), vec![MessageId::from("m1")]);
}

// --- the text of a turn while it is written (RUN-WATCH-001, RUN-PLACE-002) ---------------------------------------------------

fn wrote(s: &mut Scene, piece: &str) -> Vec<RunEvent> {
    let events = s.0.text_written(&RecordText {
        text: piece.to_owned(),
    });
    s.take(events)
}

/// Each piece is one event that says which turn it is in and where in that turn's text it begins, so that a reader that holds
/// part of the text knows what it lacks and a repeat is seen to be one.
#[test]
fn a_piece_is_recorded_with_its_turn_and_its_offset() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    let first = wrote(&mut s, "two of ");
    let second = wrote(&mut s, "the tests");
    assert_eq!(
        first,
        vec![TextWritten {
            turn: 1,
            offset: 0,
            text: "two of ".into()
        }
        .into()]
    );
    assert_eq!(
        second,
        vec![TextWritten {
            turn: 1,
            offset: 7,
            text: "the tests".into()
        }
        .into()]
    );
}

/// The end of a turn says how many bytes of it were recorded as pieces, and the next turn's pieces begin again at nothing.
#[test]
fn a_turns_end_counts_its_pieces_and_the_next_turn_begins_at_zero() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    wrote(&mut s, "abc");
    let ended = s.turn_ended(&["m1"], TurnEnd::Answered);
    let RunEvent::TurnEnded(ended) = &ended[0] else {
        panic!("a turn end first, got {ended:?}");
    };
    assert_eq!((ended.turn, ended.pieces), (1, 3));
    s.post(text("m2", Way::Wake));
    s.turn_started(&["m2"]);
    let next = wrote(&mut s, "d");
    assert_eq!(
        next,
        vec![TextWritten {
            turn: 2,
            offset: 0,
            text: "d".into()
        }
        .into()]
    );
}

/// The record does not grow without need: the whole text of a turn comes with its end, so what a turn writes beyond the limit
/// is no longer kept piece by piece, and the end says how much was.
#[test]
fn the_pieces_of_one_turn_stop_at_the_limit_and_the_end_says_how_much_was_kept() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    let big = "x".repeat(PIECE_LIMIT);
    assert_eq!(wrote(&mut s, &big).len(), 1);
    assert!(wrote(&mut s, "one more").is_empty());
    let ended = s.turn_ended(&["m1"], TurnEnd::Answered);
    let RunEvent::TurnEnded(ended) = &ended[0] else {
        panic!("a turn end first");
    };
    assert_eq!(ended.pieces, PIECE_LIMIT as u64);
}

/// A run that is over has no turn: a piece that comes after the end is not recorded.
#[test]
fn a_piece_after_the_end_of_the_run_is_not_recorded() {
    let mut s = Scene::ready(ALL);
    s.over(Ending::Exited);
    assert!(wrote(&mut s, "late").is_empty());
}

// ---- permission asks (RUN-ASK-001, -002) ----

fn ask(call: &str) -> AskPermission {
    AskPermission {
        call: call.to_owned(),
        tool: "Bash".to_owned(),
        input: br#"{"command":"rm -rf build/"}"#.to_vec(),
        options: vec!["allow-once".to_owned(), "deny".to_owned()],
        at: angzarr_embedded::Timestamp::UNIX_EPOCH,
        until: angzarr_embedded::Timestamp::UNIX_EPOCH,
    }
}
fn answer(call: &str, option: &str) -> AnswerPermission {
    AnswerPermission {
        call: call.to_owned(),
        option: option.to_owned(),
    }
}
fn decline(call: &str) -> DeclinePermission {
    DeclinePermission {
        call: call.to_owned(),
    }
}
fn ended_of(events: &[RunEvent]) -> Vec<(String, AskEnd, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            RunEvent::PermissionEnded(e) => Some((e.call.clone(), e.how, e.option.clone())),
            _ => None,
        })
        .collect()
}
impl Scene {
    fn ask(&mut self, call: &str) -> Vec<RunEvent> {
        let events = self.0.ask(&ask(call)).expect("asked");
        self.take(events)
    }
    fn answer(
        &mut self,
        call: &str,
        option: &str,
    ) -> Result<Vec<RunEvent>, AnswerPermissionRefuses> {
        let events = self.0.answer(&answer(call, option))?;
        Ok(self.take(events))
    }
    fn decline(&mut self, call: &str) -> Vec<RunEvent> {
        let events = self.0.decline(&decline(call)).expect("a known ask");
        self.take(events)
    }
    /// A run whose agent works on `m1`, and has asked once under "c1".
    fn asking() -> Self {
        let mut s = Self::ready(ALL);
        s.post(text("m1", Way::Wake));
        s.turn_started(&["m1"]);
        s.ask("c1");
        s
    }
}

/// RUN-ASK-001: an ask is recorded once for each call; the same call again is the same ask.
#[test]
fn an_ask_is_recorded_once_for_each_call() {
    let mut s = Scene::ready(ALL);
    let first = s.ask("c1");
    assert!(
        matches!(first.as_slice(), [RunEvent::PermissionAsked(a)] if a.call == "c1" && a.tool == "Bash")
    );
    assert!(s.ask("c1").is_empty(), "a repeated call records nothing");
    assert_eq!(s.ask("c2").len(), 1, "another call is another ask");
}

/// RUN-ASK-001: the answer ends the ask, with the option that was given, and a repeat of that answer is no second answer.
#[test]
fn an_answer_ends_the_ask_once() {
    let mut s = Scene::asking();
    let ended = s.answer("c1", "allow-once").expect("answered");
    assert_eq!(
        ended_of(&ended),
        [("c1".to_owned(), AskEnd::Answered, "allow-once".to_owned())]
    );
    assert!(s
        .answer("c1", "allow-once")
        .expect("the same answer")
        .is_empty());
    assert_eq!(
        s.answer("c1", "deny").unwrap_err(),
        AskEnded {
            call: "c1".into(),
            how: AskEnd::Answered
        }
        .into(),
        "another answer to an ask that ended is refused, and says how it ended"
    );
}

/// RUN-ASK-001: only an option that the program offered answers an ask, and a call the run does not know has no ask.
#[test]
fn only_an_offered_option_answers_a_known_ask() {
    let mut s = Scene::asking();
    assert_eq!(
        s.answer("c1", "always").unwrap_err(),
        NotAnOption {
            call: "c1".into(),
            option: "always".into()
        }
        .into()
    );
    assert_eq!(
        s.answer("nope", "deny").unwrap_err(),
        NoSuchAsk {
            call: "nope".into()
        }
        .into()
    );
    assert_eq!(
        s.0.asks(),
        [("c1".to_owned(), None)],
        "the ask is still open"
    );
}

/// RUN-ASK-002: when its time is over an ask is declined; a decline that comes after the answer changes nothing, and an answer
/// that comes after the decline is refused: the run decides which comes first.
#[test]
fn the_run_decides_which_comes_first_the_answer_or_the_decline() {
    let mut s = Scene::asking();
    let declined = s.decline("c1");
    assert_eq!(
        ended_of(&declined),
        [("c1".to_owned(), AskEnd::Declined, String::new())]
    );
    assert!(s.decline("c1").is_empty(), "declined once");
    assert_eq!(
        s.answer("c1", "allow-once").unwrap_err(),
        AskEnded {
            call: "c1".into(),
            how: AskEnd::Declined
        }
        .into(),
        "a yes that comes too late allows nothing"
    );
    let mut t = Scene::asking();
    t.answer("c1", "deny").expect("answered first");
    assert!(
        t.decline("c1").is_empty(),
        "a decline after the answer changes nothing"
    );
}

/// RUN-ASK-001: the ask closes with its turn, however the turn ends, and once.
#[test]
fn an_ask_is_closed_with_the_turn() {
    let mut s = Scene::asking();
    let events = s.turn_ended(&["m1"], TurnEnd::Cut);
    assert_eq!(
        ended_of(&events),
        [("c1".to_owned(), AskEnd::Closed, String::new())]
    );
    assert!(s
        .turn_ended(&["m1"], TurnEnd::Cut)
        .iter()
        .all(|e| !matches!(e, RunEvent::PermissionEnded(_))));
    assert_eq!(
        s.answer("c1", "deny").unwrap_err(),
        AskEnded {
            call: "c1".into(),
            how: AskEnd::Closed
        }
        .into()
    );
}

/// An ask that was answered is not closed again, and one that is open when the run ends is closed before the end.
#[test]
fn an_answered_ask_stays_answered_and_the_end_of_the_run_closes_an_open_one() {
    let mut s = Scene::asking();
    s.ask("c2");
    s.answer("c1", "deny").expect("answered");
    let over = s.over(Ending::Killed);
    assert_eq!(
        ended_of(&over),
        [("c2".to_owned(), AskEnd::Closed, String::new())]
    );
    assert!(
        matches!(over.last(), Some(RunEvent::RunOver(_))),
        "the end of the run is the last record"
    );
    assert!(
        s.0.ask(&ask("c3")).is_err(),
        "a run that is over holds no ask"
    );
}

/// An interrupt that cuts the turn closes the ask that waited in it, before the interrupting message is handed over.
#[test]
fn an_interrupt_closes_the_ask_of_the_turn_it_cuts() {
    let mut s = Scene::asking();
    let events = s.post(text("now", Way::Interrupt));
    let names: Vec<_> = events
        .iter()
        .map(|e| match e {
            RunEvent::MessagePosted(_) => "posted",
            RunEvent::PermissionEnded(_) => "closed",
            RunEvent::MessageHandedOver(_) => "handed",
            _ => "other",
        })
        .collect();
    assert_eq!(names, ["posted", "closed", "handed"]);
    assert_eq!(s.0.asks(), [("c1".to_owned(), Some(AskEnd::Closed))]);
}

// ---- what the daemon sends before the run is begun ----
//
// The runner's store serves the daemon's commands from the moment the process listens, and the run is begun a moment later: a stop,
// a message or an answer can be recorded first. What comes first is not lost, and does not start anything.

/// A stop that is recorded before the run is begun is not lost: the run that is begun after it starts no agent and is over as stopped.
#[test]
fn a_run_begun_after_a_stop_starts_no_agent_and_is_over_as_stopped() {
    let mut s = Scene::new();
    s.take(s.0.stop());
    let events =
        s.0.begin(&begin(vec![text("m1", Way::Wake)], ALL))
            .expect("begins");
    let [RunEvent::RunBegun(begun), RunEvent::RunOver(over)] = events.as_slice() else {
        panic!("a begin and an end, not {events:?}");
    };
    assert!(
        begun.stopped,
        "the begin says that a stop came first: no agent is started for it"
    );
    assert_eq!(over.ending, Ending::Stopped);
    assert!(
        handed(&events).is_empty(),
        "nothing is given to an agent that is not started"
    );
    s.take(events);
    assert_eq!(s.0.ending(), Some(Ending::Stopped));
    // Asked again, it records nothing.
    assert!(s.0.stop().is_empty());
}

/// A stop after the begin is what it was: the begin says nothing of one.
#[test]
fn a_run_begun_before_any_stop_is_not_stopped_by_its_begin() {
    let events = DefaultRun::default()
        .begin(&begin(vec![], ALL))
        .expect("begins");
    assert!(matches!(events.as_slice(), [RunEvent::RunBegun(b)] if !b.stopped));
}

/// A message that is posted before the run is begun is kept, and is handed over once: the order of the begin holds the same text.
#[test]
fn a_message_posted_before_the_begin_is_kept_and_handed_over_once() {
    let mut s = Scene::new();
    let posted = s.0.post(&post(text("m1", Way::Wake))).expect("kept");
    assert!(
        handed(&posted).is_empty(),
        "no agent is ready to be given it"
    );
    s.take(posted);
    s.take(
        s.0.begin(&begin(
            vec![text("m1", Way::Wake), text("m2", Way::Wake)],
            ALL,
        ))
        .expect("begins"),
    );
    assert_eq!(
        s.0.waiting(),
        [id("m1"), id("m2")],
        "kept once, in the order it came"
    );
    let given = s.agent_started();
    assert_eq!(
        ids(&given),
        ["m1"],
        "handed over once, and the other waits for the turn"
    );
    assert_eq!(s.0.unanswered(), [id("m1")]);
}

/// An answer to an ask that is not on record is refused as no ask: an ask is put by an agent, which starts after the begin.
#[test]
fn an_answer_before_the_begin_is_for_no_ask() {
    let s = Scene::new();
    assert_eq!(
        s.0.answer(&answer("c1", "allow-once")).unwrap_err(),
        NoSuchAsk { call: "c1".into() }.into()
    );
}

// ---- permission asks and a usage limit ----

/// A turn that ends at the provider's limit closes the asks that waited in it, as any end of a turn does.
#[test]
fn a_turn_that_ends_at_a_limit_closes_its_open_asks() {
    let mut s = Scene::asking();
    let events = s.turn_ended(&["m1"], TurnEnd::Limit);
    assert_eq!(
        ended_of(&events),
        [("c1".to_owned(), AskEnd::Closed, String::new())]
    );
}

/// An ask that is open while the program waits out its limit stays open: the limit ends no turn. It is declined in its time, and
/// the answer that comes first stands.
#[test]
fn an_ask_that_is_open_while_the_program_waits_out_its_limit_stays_open_and_is_declined_in_its_time(
) {
    let mut s = Scene::asking();
    let events = s.take(s.0.limit_waiting(&RecordLimitWaiting { until: 900 }));
    assert_eq!(ended_of(&events), [], "the limit closes no ask");
    assert_eq!(s.0.asks(), [("c1".to_owned(), None)]);
    let declined = s.decline("c1");
    assert_eq!(
        ended_of(&declined),
        [("c1".to_owned(), AskEnd::Declined, String::new())]
    );
}

// ---- a clear ----

fn kinds(events: &[RunEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|e| match e {
            RunEvent::ClearAsked(_) => "ClearAsked",
            RunEvent::ClearDue(_) => "ClearDue",
            RunEvent::MessageHandedOver(_) => "MessageHandedOver",
            RunEvent::TurnEnded(_) => "TurnEnded",
            RunEvent::RunOver(_) => "RunOver",
            _ => "other",
        })
        .collect()
}

/// RUN-FEED-009: a clear of a run that has no turn is due at once, and its end is the clear.
#[test]
fn a_clear_of_an_idle_run_is_due_at_once_and_its_end_is_the_clear() {
    let mut s = Scene::ready(ALL);
    assert_eq!(kinds(&s.clear()), ["ClearAsked", "ClearDue"]);
    let over = s.over(Ending::Killed);
    assert!(matches!(&over[..], [RunEvent::RunOver(o)] if o.ending == Ending::Cleared));
}

/// RUN-FEED-009: a clear waits for the turn that runs, and cuts nothing.
#[test]
fn a_clear_waits_for_the_turn_that_runs() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    assert_eq!(
        kinds(&s.clear()),
        ["ClearAsked"],
        "not due while the turn runs"
    );
    assert_eq!(
        kinds(&s.turn_ended(&["m1"], TurnEnd::Answered)),
        ["TurnEnded", "ClearDue"]
    );
    assert_eq!(
        kinds(&s.turn_ended(&["m1"], TurnEnd::Answered)),
        ["TurnEnded"],
        "due once"
    );
}

/// RUN-FEED-004: nothing is handed over after a clear was asked, an interrupt included: it waits for the next conversation.
#[test]
fn nothing_is_handed_over_once_a_clear_is_asked() {
    let mut s = Scene::ready(ALL);
    s.clear();
    for way in [Way::Wake, Way::Interrupt] {
        let events = s.post(text("m", way));
        assert!(ids(&events).is_empty(), "{way:?} was given: {events:?}");
    }
    assert_eq!(
        s.0.waiting().len(),
        1,
        "it waits, to be told to the worker's next run"
    );
}

/// A clear is asked once, and a run that is stopping or over has none to ask.
#[test]
fn a_clear_is_asked_once_and_not_of_a_run_that_stops_or_is_over() {
    let mut s = Scene::ready(ALL);
    s.clear();
    assert!(s.clear().is_empty());
    let mut stopping = Scene::ready(ALL);
    stopping.stop();
    assert!(stopping.clear().is_empty());
    let mut done = Scene::ready(ALL);
    done.over(Ending::Exited);
    assert!(done.clear().is_empty());
}

/// A stop that crosses a clear is a stop, and an agent that ended before the clear was due did not end for it.
#[test]
fn a_stop_wins_over_a_clear_and_a_crash_before_it_is_due_is_a_crash() {
    let mut s = Scene::ready(ALL);
    s.post(text("m1", Way::Wake));
    s.turn_started(&["m1"]);
    s.clear();
    s.stop();
    assert!(
        matches!(&s.over(Ending::Killed)[..], [RunEvent::RunOver(o)] if o.ending == Ending::Stopped)
    );
    let mut crashed = Scene::ready(ALL);
    crashed.post(text("m1", Way::Wake));
    crashed.turn_started(&["m1"]);
    crashed.clear();
    assert!(
        matches!(&crashed.over(Ending::Killed)[..], [RunEvent::RunOver(o)] if o.ending == Ending::Killed)
    );
}

/// A run is in a turn from the hand-over to the turn's end, and not before or after: what an end for an upgrade waits for.
#[test]
fn a_run_is_in_a_turn_from_the_hand_over_to_the_end_of_the_turn() {
    let mut s = Scene::ready(ALL);
    assert!(
        !s.0.in_a_turn(),
        "an agent that is ready and has nothing is idle"
    );
    s.post(text("m1", Way::Wake));
    assert!(s.0.in_a_turn(), "given, and no turn has answered it");
    s.turn_started(&["m1"]);
    assert!(s.0.in_a_turn());
    s.turn_ended(&["m1"], TurnEnd::Answered);
    assert!(!s.0.in_a_turn(), "answered: idle again");
}

/// An end for an upgrade that comes while a clear waits for the turn is an upgrade, and the clear is the worker's to finish; once the
/// clear is due, the agent's end is the clear whatever it was.
#[test]
fn an_end_for_an_upgrade_while_a_clear_waits_is_an_upgrade_and_after_the_clear_is_due_it_is_the_clear(
) {
    let mut waits = Scene::ready(ALL);
    waits.post(text("m1", Way::Wake));
    waits.turn_started(&["m1"]);
    waits.clear();
    assert!(
        matches!(&waits.over(Ending::Upgrade)[..], [RunEvent::RunOver(o)] if o.ending == Ending::Upgrade)
    );
    let mut due = Scene::ready(ALL);
    due.clear();
    assert!(
        matches!(&due.over(Ending::Upgrade)[..], [RunEvent::RunOver(o)] if o.ending == Ending::Cleared)
    );
}

// ---- commands that reach a run between its opening and its begin (review of 28 December, finding 1) ----

/// A clear that reaches a run before `RunBegun` is asked (recorded) but not due: nothing is begun, so the clear would be handled for
/// good with no agent to end, and the agent that the begin starts would never be given anything. It is due with the begin.
#[test]
fn a_clear_before_the_begin_is_due_with_the_begin_and_not_before() {
    let mut s = Scene::new();
    assert_eq!(kinds(&s.clear()), ["ClearAsked"]);
    let begun = s.0.begin(&begin(vec![], ALL)).expect("begins");
    assert!(matches!(begun[0], RunEvent::RunBegun(_)));
    assert_eq!(kinds(&begun), ["other", "ClearDue"]);
    s.take(begun);
    // The agent that ends for it ends as cleared.
    let over = s.over(Ending::Killed);
    assert!(matches!(&over[..], [RunEvent::RunOver(o)] if o.ending == Ending::Cleared));
}

/// A clear and then a stop before the begin: the stop wins, the run begins over as stopped and no clear is due for an agent that
/// is never started.
#[test]
fn a_clear_and_a_stop_before_the_begin_end_as_a_stop() {
    let mut s = Scene::new();
    s.clear();
    s.stop();
    let begun = s.0.begin(&begin(vec![], ALL)).expect("begins");
    assert_eq!(kinds(&begun), ["other", "RunOver"]);
    assert!(matches!(&begun[1], RunEvent::RunOver(o) if o.ending == Ending::Stopped));
}

/// An interrupt that reaches a run before its begin waits: nothing is handed over to an agent that is not there, and it is given
/// once, when the agent has started.
#[test]
fn an_interrupt_before_the_begin_is_given_once_when_the_agent_is_up() {
    let mut s = Scene::new();
    assert_eq!(
        ids(&s.post(text("i1", Way::Interrupt))),
        Vec::<String>::new()
    );
    let begun = s.0.begin(&begin(vec![], ALL)).expect("begins");
    assert_eq!(kinds(&begun), ["other"]);
    s.take(begun);
    assert_eq!(ids(&s.agent_started()), ["i1"]);
    assert_eq!(ids(&s.ready_for_hand_over()), Vec::<String>::new());
}

/// An ask that reaches a run before its begin is kept, and the person's answer to it is decided by the run as at any time.
#[test]
fn an_ask_and_its_answer_before_the_begin_are_decided_by_the_run() {
    let mut s = Scene::new();
    s.ask("c1");
    let answered = s.answer("c1", "allow-once").expect("answered");
    assert_eq!(ended_of(&answered).len(), 1);
    let begun = s.0.begin(&begin(vec![], ALL)).expect("begins");
    s.take(begun);
    assert!(s.answer("c1", "allow-once").expect("again").is_empty());
}

// ---- the guidance that hooks gave (review of 28 December, finding 4) ----

/// What hooks gave is recorded as the whole that the conversation holds from them; the same again records nothing, and a run that is over
/// takes none.
#[test]
fn what_hooks_gave_is_recorded_once_for_each_change_and_not_after_the_end() {
    let mut s = Scene::ready(ALL);
    let given = |held: &[&str]| RecordGuidanceGiven {
        held: held.iter().map(|h| (*h).to_owned()).collect(),
    };
    let events = s.0.guidance_given(&given(&["a"]));
    assert!(matches!(&events[..], [RunEvent::GuidanceGiven(g)] if g.held == ["a"]));
    s.take(events);
    assert!(s.0.guidance_given(&given(&["a"])).is_empty());
    // A clear or a compaction took it all: recorded as empty.
    let events = s.0.guidance_given(&given(&[]));
    assert!(matches!(&events[..], [RunEvent::GuidanceGiven(g)] if g.held.is_empty()));
    s.take(events);
    s.over(Ending::Exited);
    assert!(s.0.guidance_given(&given(&["b"])).is_empty());
}
