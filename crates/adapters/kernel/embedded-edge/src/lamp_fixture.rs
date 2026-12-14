//! The tests' lamp: an aggregate of its own, its wire types, domain layer, adapters and
//! `register_lamp` generated from `proto/toy/lamp/v1/lamp.proto`, so the crate links no ctxloom
//! domain. Compiled only in tests via `#[path]`; the generated code names these items at the
//! crate root (`crate::domain`, `crate::adapters`, `crate::default_lamp`, `crate::lamp::wire`),
//! which lib.rs re-exports.
// The generated domain layer imports every component kind's context whether or not this lamp
// uses it, and carries unused helpers; none of it is this fixture's to edit.
#![allow(dead_code, unused_imports, clippy::result_large_err)]

pub mod lamp {
    pub mod wire {
        include!(concat!(env!("OUT_DIR"), "/toy.lamp.v1.rs"));
    }

    /// The earlier shapes, frozen: what an upcaster lifts to `wire`.
    pub mod frozen {
        include!(concat!(env!("OUT_DIR"), "/toy.lamp.v0.rs"));
    }
}

pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/toy.lamp.v1.domain.rs"));
}

include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));

/// The test projector's generated descriptor, by its name.
pub mod descriptors {
    include!(concat!(env!("OUT_DIR"), "/angzarr-descriptors.rs"));
}

pub mod default_lamp {
    pub use super::LampAggregate as DefaultLamp;
}

include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

use domain::{
    Context, Failed, Lamp, PageContext, SwitchOff, SwitchOffEmits, SwitchOn, SwitchOnEmits,
    SwitchedOff, SwitchedOn, Unrefusable,
};

/// A lamp: switching on a lit lamp records nothing.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct LampAggregate {
    on: bool,
}

impl Lamp for LampAggregate {
    fn switch_on(
        &self,
        _cmd: &SwitchOn,
        _ctx: &Context,
    ) -> Result<SwitchOnEmits<Self>, Failed<Unrefusable>> {
        Ok(if self.on {
            SwitchOnEmits::none()
        } else {
            SwitchedOn {}.into()
        })
    }

    fn switch_off(
        &self,
        _cmd: &SwitchOff,
        _ctx: &Context,
    ) -> Result<SwitchOffEmits<Self>, Failed<Unrefusable>> {
        Ok(if self.on {
            SwitchedOff {}.into()
        } else {
            SwitchOffEmits::none()
        })
    }

    fn apply_switched_on(state: &mut Self, _event: &SwitchedOn, _page: &PageContext<'_>) {
        state.on = true;
    }

    fn apply_switched_off(state: &mut Self, _event: &SwitchedOff, _page: &PageContext<'_>) {
        state.on = false;
    }
}
