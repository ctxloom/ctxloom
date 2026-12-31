#![allow(clippy::disallowed_methods)] // build.rs reads nothing but what cargo hands it

//! Generates the messages of `wire.proto`. The words it shares with the run and the worker are the `words-v2` crate's types.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto");
    tonic_prost_build::configure()
        .server_mod_attribute("ctxloom.next.runner.v1", "#[cfg(feature = \"server\")]")
        .client_mod_attribute("ctxloom.next.runner.v1", "#[cfg(feature = \"client\")]")
        .btree_map(".")
        .extern_path(".ctxloom.next.words.v2", "::words_v2::wire")
        .compile_protos(
            &["proto/ctxloom/next/runner/v1/wire.proto"],
            &["proto", "../words-v2/proto"],
        )?;
    Ok(())
}
