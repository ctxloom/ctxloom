//! The seat aggregate.

pub mod packages {
    include!(concat!(env!("OUT_DIR"), "/angzarr-wire.rs"));
}
pub use packages::ctxloom::next::seat::v1 as wire;
pub mod words {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.words.v1.domain.rs"));
}
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.seat.v1.domain.rs"));
}
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

pub mod default_seat;
