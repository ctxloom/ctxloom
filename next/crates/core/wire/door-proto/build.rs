#![allow(clippy::disallowed_methods)] // build.rs reads OUT_DIR from the process environment, the one way cargo hands it over

//! Generates the agent's service from `proto/`, and writes the descriptor set that
//! `calls_offered` reads: what the program speaks is the compiled descriptor, not a list.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    tonic_prost_build::configure()
        .server_mod_attribute("ctxloom.next.agent.v1", "#[cfg(feature = \"server\")]")
        .client_mod_attribute("ctxloom.next.agent.v1", "#[cfg(feature = \"client\")]")
        .file_descriptor_set_path(out.join("agent.descriptor.bin"))
        .compile_protos(&["proto/ctxloom/next/agent/v1/agent.proto"], &["proto"])?;
    Ok(())
}
