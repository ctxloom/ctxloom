//! Check 2, the messages of the pages against the protos' descriptors. The fixtures break it and are seen red; the real tree is held to
//! its exceptions.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use next_gates::messages::{findings, outgoing, tabulated, Kind};
use next_gates::model::{decode, linked, Aggregate, Model};
use next_gates::parts::parse;

const PAGE: &str = "
## The domain `door`

### Commands
| Command | From | Carries | Records | Refused as |
|---|---|---|---|---|
| **OpenDoor** | the person | who | DoorOpened, BellRung? | Locked |
| **LockDoor**, **BoltDoor** | the person | | DoorLocked | |

### Facts
| Fact | From | Carries | Records |
|---|---|---|---|
| **RecordKnock** | reactor `knocker` | who | Knocked |
| the alarms `late` | angzarr's scheduler | which | DoorLocked |

### Events
| Event | Carries | What the fold does with it | Who acts on it |
|---|---|---|---|
| **DoorOpened** | who | open | |
| **BellRung** | | | |
| **Knocked** | | | |
| **DoorLocked** | | | |

### Out
| Policy | Event here | becomes | in |
|---|---|---|---|
| `ToHall` | Knocked | command OpenDoor, LockDoor | door |
| | DoorLocked | fact RecordKnock, to this door | door |
";

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn door() -> Aggregate {
    let mut door = Aggregate {
        krate: "doors".into(),
        name: "door".into(),
        ..Aggregate::default()
    };
    door.commands
        .insert("OpenDoor".into(), set(&["DoorOpened", "BellRung"]));
    door.commands
        .insert("LockDoor".into(), set(&["DoorLocked"]));
    door.commands
        .insert("BoltDoor".into(), set(&["DoorLocked"]));
    door.facts.insert("RecordKnock".into(), set(&["Knocked"]));
    door.events = set(&["DoorOpened", "BellRung", "Knocked", "DoorLocked"]);
    door
}

fn run(page: &str, aggregate: Aggregate) -> BTreeMap<String, String> {
    let parts = parse("domain | doors | door | doors\n");
    let model = Model {
        aggregates: vec![aggregate],
        components: Vec::new(),
    };
    findings(&parts, &support::pages(&[("doors", page)]), &model)
}

#[test]
fn the_page_is_read_by_its_headers() {
    let page = tabulated(PAGE);
    assert_eq!(
        page.names(Kind::Command),
        set(&["OpenDoor", "LockDoor", "BoltDoor"])
    );
    assert_eq!(page.names(Kind::Fact), set(&["RecordKnock"]));
    assert_eq!(page.names(Kind::Event).len(), 4);
    let out = outgoing(PAGE);
    assert_eq!(out.len(), 2);
    assert_eq!(out[1].policy, "ToHall");
    assert_eq!(out[1].becomes, vec![(Kind::Fact, "RecordKnock".to_owned())]);
}

#[test]
fn a_page_and_protos_that_agree_have_no_finding() {
    let found = run(PAGE, door());
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_command_that_the_protos_lack_is_a_finding() {
    let mut aggregate = door();
    aggregate.commands.remove("OpenDoor");
    let found = run(PAGE, aggregate);
    assert!(
        found.contains_key("doors: command OpenDoor: not in the protos"),
        "{found:#?}"
    );
}

#[test]
fn a_message_that_the_page_lacks_is_a_finding() {
    let mut aggregate = door();
    aggregate
        .commands
        .insert("SlamDoor".into(), BTreeSet::new());
    aggregate.events.insert("DoorSlammed".into());
    let found = run(PAGE, aggregate);
    assert!(
        found.contains_key("doors: command SlamDoor: not on the page"),
        "{found:#?}"
    );
    assert!(
        found.contains_key("doors: event DoorSlammed: not on the page"),
        "{found:#?}"
    );
}

#[test]
fn a_kind_that_differs_is_a_finding() {
    let mut aggregate = door();
    let emits = aggregate.facts.remove("RecordKnock").unwrap_or_default();
    aggregate.commands.insert("RecordKnock".into(), emits);
    let found = run(PAGE, aggregate);
    assert!(
        found.contains_key("doors: fact RecordKnock: is a command in the protos"),
        "{found:#?}"
    );
}

#[test]
fn an_event_that_a_command_may_not_record_in_the_protos_is_a_finding() {
    let mut aggregate = door();
    aggregate
        .commands
        .insert("OpenDoor".into(), set(&["DoorOpened"]));
    let found = run(PAGE, aggregate);
    let why = found
        .get("doors: command OpenDoor: records")
        .expect("a finding");
    assert!(why.contains("BellRung"), "{why}");
}

#[test]
fn an_event_that_nothing_records_is_a_finding() {
    let page = PAGE.replace(
        "| **RecordKnock** | reactor `knocker` | who | Knocked |",
        "| **RecordKnock** | reactor `knocker` | who | |",
    );
    let found = run(&page, door());
    assert!(
        found.contains_key("doors: event Knocked: recorded by nothing"),
        "{found:#?}"
    );
}

#[test]
fn a_row_that_arrives_at_nothing_is_a_finding() {
    let page = PAGE.replace(
        "fact RecordKnock, to this door",
        "fact RecordWhistle, to this door",
    );
    let found = run(&page, door());
    assert!(
        found.contains_key(
            "doors: policy ToHall becomes fact RecordWhistle: no such fact on any page"
        ),
        "{found:#?}"
    );
}

#[test]
fn the_real_pages_are_read() {
    let pages = support::real_pages();
    let workers = tabulated(&pages["workers"]);
    assert!(
        workers.names(Kind::Command).contains("OpenWorker"),
        "{:?}",
        workers.names(Kind::Command)
    );
    assert!(!outgoing(&pages["sessions"]).is_empty());
    assert!(tabulated(&pages["library"])
        .names(Kind::Event)
        .contains("ChangeRecorded"));
}

fn real() -> BTreeMap<String, String> {
    let model = linked().expect("descriptors");
    findings(&support::real_parts(), &support::real_pages(), &model)
}

#[test]
fn the_descriptors_of_every_crate_decode() {
    let model = decode("worker-v2", worker_v2::descriptors::DESCRIPTORS).expect("decode");
    assert!(model
        .aggregates
        .iter()
        .any(|a| a.commands.contains_key("OpenWorker")));
}

#[test]
fn the_tree_holds_to_its_exceptions() {
    support::hold("messages", &real());
}

/// Writes next/gates/messages.exceptions afresh for a person to read.
#[test]
#[ignore = "writes next/gates/messages.exceptions"]
fn write_the_exceptions() {
    support::write("messages", &real());
}
