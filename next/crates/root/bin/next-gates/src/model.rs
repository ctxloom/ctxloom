//! What the protos declare, read from the descriptors that each crate's build generated (`<crate>::descriptors::DESCRIPTORS`, angzarr's
//! own `ComponentDescriptor`), never from the text of the protos.

use std::collections::{BTreeMap, BTreeSet};

use angzarr_proto::v1::{component_descriptor::Kind, ComponentDescriptor};
use prost::Message;

/// What a component is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentKind {
    Policy,
    Reactor,
    Projector,
}

impl ComponentKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::Reactor => "reactor",
            Self::Projector => "projector",
        }
    }
}

/// An aggregate: its commands and facts, each with the events it may record (short names), and its events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aggregate {
    pub krate: String,
    pub name: String,
    pub commands: BTreeMap<String, BTreeSet<String>>,
    pub facts: BTreeMap<String, BTreeSet<String>>,
    pub events: BTreeSet<String>,
}

/// A policy, a reactor or a projector, by the name its proto gives it (`reactor-post-to-run`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub krate: String,
    pub name: String,
    pub kind: ComponentKind,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub aggregates: Vec<Aggregate>,
    pub components: Vec<Component>,
}

/// The last segment of a full proto name.
fn short(full: &str) -> String {
    full.rsplit('.').next().unwrap_or(full).to_owned()
}

fn shorts(names: &[String]) -> BTreeSet<String> {
    names.iter().map(|name| short(name)).collect()
}

/// What the descriptors of one crate declare. A descriptor that does not decode is a bug of the build, and is reported by its name.
pub fn decode(krate: &str, descriptors: &[(&str, &[u8])]) -> Result<Model, String> {
    let mut model = Model::default();
    for (name, bytes) in descriptors {
        let descriptor = ComponentDescriptor::decode(*bytes).map_err(|why| {
            format!("the descriptor of `{name}` in `{krate}` does not decode: {why}")
        })?;
        let kind = match descriptor.kind {
            Some(Kind::Aggregate(aggregate)) => {
                model
                    .aggregates
                    .push(aggregate_of(krate, &descriptor.name, &aggregate));
                continue;
            }
            Some(Kind::Policy(_)) => ComponentKind::Policy,
            Some(Kind::Reactor(_)) => ComponentKind::Reactor,
            Some(Kind::Projector(_)) => ComponentKind::Projector,
            _ => continue,
        };
        model.components.push(Component {
            krate: krate.to_owned(),
            name: descriptor.name,
            kind,
        });
    }
    Ok(model)
}

fn aggregate_of(
    krate: &str,
    name: &str,
    aggregate: &angzarr_proto::v1::AggregateDescriptor,
) -> Aggregate {
    Aggregate {
        krate: krate.to_owned(),
        name: name.to_owned(),
        commands: (aggregate.commands.iter())
            .map(|command| (short(&command.type_name), shorts(&command.emits)))
            .collect(),
        facts: (aggregate.facts.iter())
            .map(|fact| (short(&fact.type_name), shorts(&fact.emits)))
            .collect(),
        events: (aggregate.events.iter())
            .map(|event| short(&event.type_name))
            .collect(),
    }
}

/// The generated descriptors of a crate: each component's name and its encoded `ComponentDescriptor`.
type Descriptors = &'static [(&'static str, &'static [u8])];

/// Every crate of the workspace that declares a component, by its cargo name. A crate with protos that is not here is found by
/// `crates_with_components`, which a test holds this list to.
pub fn linked() -> Result<Model, String> {
    let sets: [(&str, Descriptors); 18] = [
        ("daemon-app", daemon_app::descriptors::DESCRIPTORS),
        ("library-changes", library_changes::descriptors::DESCRIPTORS),
        ("pin-proof", pin_proof::descriptors::DESCRIPTORS),
        ("pin-proof-alarm", pin_proof_alarm::descriptors::DESCRIPTORS),
        ("run", run::descriptors::DESCRIPTORS),
        ("run-v2", run_v2::descriptors::DESCRIPTORS),
        ("run-app", run_app::descriptors::DESCRIPTORS),
        ("runner-app", runner_app::descriptors::DESCRIPTORS),
        ("session", session::descriptors::DESCRIPTORS),
        ("session-alarms", session_alarms::descriptors::DESCRIPTORS),
        ("session-app", session_app::descriptors::DESCRIPTORS),
        ("session-views", session_views::descriptors::DESCRIPTORS),
        ("worker", worker::descriptors::DESCRIPTORS),
        ("worker-v2", worker_v2::descriptors::DESCRIPTORS),
        ("worker-alarms", worker_alarms::descriptors::DESCRIPTORS),
        (
            "worker-alarms-v2",
            worker_alarms_v2::descriptors::DESCRIPTORS,
        ),
        ("worker-app", worker_app::descriptors::DESCRIPTORS),
        ("worker-list", worker_list::descriptors::DESCRIPTORS),
    ];
    let mut all = Model::default();
    for (krate, descriptors) in sets {
        let one = decode(krate, descriptors)?;
        all.aggregates.extend(one.aggregates);
        all.components.extend(one.components);
    }
    Ok(all)
}

/// The crates that `linked` reads.
pub const LINKED: [&str; 18] = [
    "daemon-app",
    "library-changes",
    "pin-proof",
    "pin-proof-alarm",
    "run",
    "run-app",
    "run-v2",
    "runner-app",
    "session",
    "session-alarms",
    "session-app",
    "session-views",
    "worker",
    "worker-v2",
    "worker-alarms",
    "worker-alarms-v2",
    "worker-app",
    "worker-list",
];
