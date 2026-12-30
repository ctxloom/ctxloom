//! The words of the three domains: `words.proto`, generated. A crate whose protos import it depends on this one directly.
//!
//! It also holds the two small macros that the three aggregates share for what angzarr's generated trait asks of them, so that none
//! of them writes it again: the `Emits` of a handler from the events that a decision recorded, and the `apply_*` of every event, which
//! all call the one fold.

angzarr_embedded::include_generated!();

/// The generated `Emits` of a handler, from the events that a decision recorded, in order. An event that the list of the handler does
/// not name is a bug of the decision, not something to leave out: the decision would say one thing and the store another.
#[macro_export]
macro_rules! emits {
    ($events:ident, $emits:ident, $($event:ident),+) => {
        |recorded: Vec<$events>| -> Result<_, Bug> {
            let mut out = Vec::new();
            for event in recorded {
                match event {
                    $($events::$event(inner) => out.push($emits::from(inner)),)+
                    other => {
                        let event = format!("{other:?}");
                        return Err(Bug::new("event-not-in-the-emits-of-the-handler").arg("event", event));
                    }
                }
            }
            Ok($emits::Each(out))
        }
    };
}

/// The `apply_*` handlers of an aggregate: each takes its event, makes the one event of the fold from it, and folds.
#[macro_export]
macro_rules! apply_by_fold {
    ($($apply:ident($event:ident)),+ $(,)?) => {
        $(
            fn $apply(state: &mut Self, event: &$event, _: &PageContext<'_>) {
                state.fold(&event.clone().into());
            }
        )+
    };
}

/// The decision and the state it is working on, so that a step sees what the steps before it recorded: `Tx` of one aggregate, made
/// from its state and its event. The aggregate adds its own steps in `impl Tx` blocks of its own.
#[macro_export]
macro_rules! tx {
    ($state:ident, $event:ident) => {
        /// The decision and the state it is working on, so that a step sees what the steps before it recorded.
        struct Tx {
            state: $state,
            events: Vec<$event>,
        }

        impl Tx {
            fn new(state: &$state) -> Self {
                Self {
                    state: state.clone(),
                    events: Vec::new(),
                }
            }

            fn push(&mut self, event: impl Into<$event>) {
                let event = event.into();
                self.state.fold(&event);
                self.events.push(event);
            }

            fn done(self) -> Vec<$event> {
                self.events
            }
        }
    };
}

/// A moment, so many seconds later.
#[must_use]
pub fn plus(
    at: angzarr_embedded::Timestamp,
    seconds: impl Into<u64>,
) -> angzarr_embedded::Timestamp {
    at.checked_add(std::time::Duration::from_secs(seconds.into()))
        .unwrap_or(angzarr_embedded::Timestamp::MAX)
}
