//! Reads each refusal message's declared status out of a descriptor set, as a
//! build script's source: included by `#[path]` into every build.rs that
//! generates a `Refusal` trait, so there is one reader of
//! `(ctxloom.options.v1.refusal_status)` and no crate for it.

/// ctxloom's `refusal_status` extension of `MessageOptions`
/// (`proto/ctxloom/options/v1/options.proto`; numbers 60100-60199 are ctxloom's).
pub(crate) const STATUS_EXTENSION: u64 = 60104;

/// A reader of protobuf's wire format: just what the walk needs.
pub(crate) struct Wire<'a>(&'a [u8]);

impl<'a> Wire<'a> {
    fn varint(&mut self) -> Result<u64, String> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first().ok_or("a varint runs past the end")?;
            self.0 = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err("a varint longer than ten bytes".to_string())
    }

    /// The next field: its number, and its bytes when it is length-delimited
    /// or its value when it is a varint; other wire types are skipped.
    pub(crate) fn field(&mut self) -> Result<Option<(u64, Field<'a>)>, String> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let key = self.varint()?;
        let field = match key & 7 {
            0 => Field::Varint(self.varint()?),
            1 => {
                self.take(8)?;
                Field::Skipped
            }
            2 => {
                let len = usize::try_from(self.varint()?).map_err(|e| e.to_string())?;
                Field::Bytes(self.take(len)?)
            }
            5 => {
                self.take(4)?;
                Field::Skipped
            }
            other => return Err(format!("wire type {other} is not read here")),
        };
        Ok(Some((key >> 3, field)))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("a field runs past the end".to_string());
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
}

pub(crate) enum Field<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Skipped,
}

/// Every top-level message of the packages `packages` that declares a refusal
/// status, with it, as a `Refusal` trait and one impl per message: each of `packages` is a proto
/// package and where its messages' Rust types live (`("ctxloom.sessions.v1", "crate::v1")`), and
/// `supertrait` is what
/// `Refusal` extends (`::prost::Name`, or nothing). `lookup` also generates
/// `refusal_status_of`, the by-type-URL table: only the wire crates, which own the
/// messages' wire form, carry it; a domain crate re-exports its wire crate's.
pub(crate) fn refusals(
    set: &[u8],
    packages: &[(&str, &str)],
    supertrait: &str,
    lookup: bool,
) -> Result<String, String> {
    let mut found = Vec::new();
    let mut files = Wire(set);
    while let Some((number, field)) = files.field()? {
        let (1, Field::Bytes(file)) = (number, field) else {
            continue;
        };
        let mut package = String::new();
        let mut messages = Vec::new();
        let mut fields = Wire(file);
        while let Some((number, field)) = fields.field()? {
            match (number, field) {
                (2, Field::Bytes(text)) => package = String::from_utf8_lossy(text).into_owned(),
                (4, Field::Bytes(message)) => messages.push(message),
                _ => {}
            }
        }
        let Some((_, types)) = packages.iter().find(|(wanted, _)| *wanted == package) else {
            continue;
        };
        for message in messages {
            if let Some((name, status)) = declared(message)? {
                found.push((name, package.clone(), status, (*types).to_string()));
            }
        }
    }
    found.sort();
    let bound = if supertrait.is_empty() {
        String::new()
    } else {
        format!(": {supertrait}")
    };
    let mut source = format!(
        "/// A typed refusal message: the status it is refused with, the\n\
         /// `google.rpc.Code` number its `(ctxloom.options.v1.refusal_status)` declares.\n\
         pub trait Refusal{bound} {{\n    const REFUSAL_STATUS: i32;\n}}\n"
    );
    for (name, _, status, types) in &found {
        source.push_str(&format!(
            "\nimpl Refusal for {types}::{name} {{\n    const REFUSAL_STATUS: i32 = {status};\n}}\n"
        ));
    }
    if lookup {
        source.push_str(
            "\n/// The status the refusal message of the type URL `type_url` is refused with, by its\n\
             /// type alone; none for a type that declares none.\n\
             #[allow(clippy::too_many_lines, clippy::match_single_binding)]\n\
             pub fn refusal_status_of(type_url: &str) -> Option<i32> {\n\
             \x20   match type_url.rsplit('/').next().unwrap_or(type_url) {\n",
        );
        for (name, package, status, _) in &found {
            source.push_str(&format!(
                "        \"{package}.{name}\" => Some({status}),\n"
            ));
        }
        source.push_str("        _ => None,\n    }\n}\n");
    }
    Ok(source)
}

/// A message's name and declared refusal status, if it declares one.
fn declared(message: &[u8]) -> Result<Option<(String, u64)>, String> {
    let mut name = String::new();
    let mut status = None;
    let mut fields = Wire(message);
    while let Some((number, field)) = fields.field()? {
        match (number, field) {
            (1, Field::Bytes(text)) => name = String::from_utf8_lossy(text).into_owned(),
            (7, Field::Bytes(options)) => {
                let mut options = Wire(options);
                while let Some((number, field)) = options.field()? {
                    if let (STATUS_EXTENSION, Field::Varint(value)) = (number, field) {
                        status = Some(value);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(status.map(|status| (name, status)))
}
