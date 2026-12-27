//! The wire and domain layers of `words.proto`, written under angzarr's settings so that the
//! packages that import it (`run`, `seat`) take its types from this crate, never a copy.

const PROTOS: &[&str] = &["ctxloom/next/words/v1/words.proto"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let includes = &angzarr_build::Includes::embedded(&["proto"]);
    angzarr_build::wire(PROTOS, includes)?;
    Ok(())
}
