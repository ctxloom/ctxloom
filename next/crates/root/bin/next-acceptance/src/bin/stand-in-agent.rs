//! The stand-in agent: behaves as Claude Code does towards ctxloom. See `next_acceptance::stand_in`.

#![allow(
    clippy::disallowed_methods,
    reason = "a test program reads its own environment"
)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = next_acceptance::stand_in::main(args, &|name| std::env::var(name).ok());
    std::process::exit(code);
}
