//! The words of a run and a seat: `words.proto`, generated. A package that imports the proto names
//! this crate's `wire` and `domain` for package `ctxloom.next.words.v1` in its own build.rs.

pub mod wire {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.words.v1.rs"));
}
