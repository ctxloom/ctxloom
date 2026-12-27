//! The wire, domain, adapter and registration layers of `run.proto`. The words it imports (`words.proto`)
//! are the `words` crate's types on the wire; their domain layer, which that crate has none of, is generated
//! here under `crate::words`.

const PROTOS: &[&str] = &["ctxloom/next/run/v1/run.proto"];
const WIRE: &[(&str, &str)] = &[
    ("ctxloom.next.run.v1", "crate::wire"),
    ("ctxloom.next.words.v1", "::words::wire"),
];
const DOMAIN: &[(&str, &str)] = &[
    ("ctxloom.next.run.v1", "crate::domain"),
    ("ctxloom.next.words.v1", "crate::words"),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let includes = &angzarr_build::Includes::embedded(&["proto", "../../wire/words/proto"]);
    angzarr_build::wire_with(PROTOS, includes, &WIRE[1..])?;
    angzarr_build::markup_domain_with(PROTOS, includes, WIRE, DOMAIN)?;
    angzarr_build::adapters_with(PROTOS, includes, &[], DOMAIN)?;
    angzarr_build::register_with(PROTOS, includes, &[], DOMAIN)?;
    Ok(())
}
