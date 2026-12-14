//! The daemon's prost types, generated into `OUT_DIR` with angzarr's
//! settings. Generated code is never committed. The protos are the daemon's
//! drafts (ruling 132); their resource messages are what the read models
//! project for `HandleSync` (S32), so they are compiled from slice 1 on.
//!
//! Two passes more, over the descriptor set the first wrote (slice 2 step
//! 5):
//!
//! - each refusal message's declared status, read from its
//!   `(ctxloom.options.v1.refusal_status)` option (the enum value's number is
//!   its `google.rpc.Code` number), as the generated `Refusal::REFUSAL_STATUS`
//!   of `refusals.rs`: the one way Rust names it, as a domain's generated
//!   layer does;
//! - the `Ctxloom` service's tonic stubs (`server` and `client` features,
//!   tonic's codegen only, its prost codec), the messages extern-pathed onto
//!   the first pass's, so nothing is generated twice; default stubs, so an
//!   RPC the server does not implement answers UNIMPLEMENTED;
//! - the messages again, from the same descriptor set, for proto3 JSON
//!   (OQ-21): prost's types with the well-known types the package uses
//!   compiled HERE (`google::protobuf`), so the crate can give them the
//!   JSON mapping prost-types does not have, and `pbjson-build`'s serde
//!   impls of every message of the package, proto field names kept
//!   (`preserve_proto_field_names`, ruling 146). angzarr's first pass is
//!   left unused: its well-known types are prost-types', which have no
//!   serde.

// A build script runs at build time, never in the core: it reads the
// descriptor set the first pass wrote and writes the passes' output, under
// OUT_DIR, as angzarr-build itself does.
#![allow(clippy::disallowed_methods)]

use std::path::{Path, PathBuf};

/// The package the passes read.
const PACKAGE: &str = "ctxloom.v1";

/// The package beside it (the first one's successor, owner ruling
/// 2026-12-05): compiled and served too, its messages and service the same
/// as the first's but for the names buf's STANDARD lint asked for. Only its
/// prost types and its stubs are generated; the core speaks `PACKAGE`'s.
const NEXT: &str = "ctxloom.v2";

/// The runner protocol's package: its prost types are generated here, in the
/// JSON pass's compile, so its `LaunchContext` holds the real `NEXT` `Launch`.
/// No serde, no bridge: a runner and the daemon speak it in binary.
const RUNNER: &str = "ctxloom.runner.v1";

/// The shared value types the runner's messages import: its enums are generated
/// here too, in the same compile.
const TYPES: &str = "ctxloom.type.v1";

/// ctxloom's `refusal_status` extension of `MessageOptions`
/// (`proto/ctxloom/options/v1/options.proto`, numbers 60100-60199 are ctxloom's).
const STATUS_EXTENSION: u64 = 60104;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Every proto of the tree, not only the ones named below: a message a
    // listed proto imports (the shared `type.proto`) changing must rebuild this.
    println!("cargo:rerun-if-changed=../../../../proto/ctxloom");
    angzarr_build::wire(
        &[
            "ctxloom/v1/daemon.proto",
            "ctxloom/v1/discovery.proto",
            "ctxloom/v1/give_up.proto",
            "ctxloom/v1/held.proto",
            "ctxloom/v1/launch.proto",
            "ctxloom/v1/needs.proto",
            "ctxloom/v2/daemon.proto",
            "ctxloom/runner/v1/runner.proto",
        ],
        // The vendored root: angzarr's protos (`io/angzarr/v1/*`, the copy
        // protoc reads) and, under the same root, googleapis' resource,
        // field-behaviour and client annotations the drafts import (options
        // alone, so nothing of theirs is a field of a message). googleapis
        // resolves only because it is vendored here, beside angzarr's.
        &angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party"),
    )?;
    // The files the five import are compiled too, but only the five are
    // watched by `wire`: a change to library.proto (imported by
    // daemon.proto) must rebuild the types as well.
    for imported in IMPORTED {
        println!("cargo:rerun-if-changed=../../../../proto/{imported}");
    }
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    let set = std::fs::read(out.join("angzarr.descriptors"))?;
    std::fs::write(out.join("refusals.rs"), refusals(&set)?)?;
    std::fs::write(out.join("carries.rs"), carries(&set)?)?;
    std::fs::write(out.join("schema_names.rs"), schema_names(&set)?)?;
    std::fs::write(out.join("bridge.rs"), bridge(&set)?)?;
    json(&out, &set)?;
    let server = std::env::var_os("CARGO_FEATURE_SERVER").is_some();
    let client = std::env::var_os("CARGO_FEATURE_CLIENT").is_some();
    if server || client {
        services(&out, &set, server, client)?;
    }
    Ok(())
}

/// The package's files the compiled ones import, which `wire` does not
/// watch.
const IMPORTED: &[&str] = &[
    "ctxloom/v1/library.proto",
    "ctxloom/v2/launch.proto",
    "ctxloom/v2/library.proto",
    "ctxloom/type/v1/type.proto",
    "ctxloom/v2/needs.proto",
    "third_party/google/api/client.proto",
    "third_party/google/api/field_behavior.proto",
    "third_party/google/api/resource.proto",
];

/// The well-known types the package's messages use, compiled into this
/// crate (`google::protobuf`) so that they can carry proto3 JSON.
const WELL_KNOWN: &[&str] = &[
    "google/protobuf/any.proto",
    "google/protobuf/duration.proto",
    "google/protobuf/field_mask.proto",
    "google/protobuf/struct.proto",
    "google/protobuf/timestamp.proto",
];

/// The messages with their well-known types compiled here, and their
/// serde impls, into `<out>/json/`: `ctxloom.v1.rs`,
/// `google.protobuf.rs` and `ctxloom.v1.serde.rs`.
fn json(out: &Path, set: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    use prost::Message;
    let dir = out.join("json");
    std::fs::create_dir_all(&dir)?;
    let mut fds = prost_types::FileDescriptorSet::decode(set)?;
    // Only the package's own files and the well-known types they use:
    // angzarr's options and protobuf's descriptor are options, not fields.
    fds.file.retain(|file| {
        file.package() == PACKAGE
            || file.package() == NEXT
            || file.package() == RUNNER
            || file.package() == TYPES
            || WELL_KNOWN.contains(&file.name())
    });
    let filtered = fds.encode_to_vec();
    prost_build::Config::new()
        .enable_type_names()
        .btree_map(["."])
        .compile_well_known_types()
        // A variable's value may be a credential: its Debug is written by
        // hand (`lib.rs`), the name alone.
        .skip_debug([format!(".{PACKAGE}.EnvVar"), format!(".{NEXT}.EnvVar")])
        .out_dir(&dir)
        .compile_fds(fds)?;
    pbjson_build::Builder::new()
        .register_descriptors(&filtered)?
        .preserve_proto_field_names()
        .btree_map(["."])
        .out_dir(&dir)
        .build(&[format!(".{PACKAGE}"), format!(".{NEXT}")])?;
    lists_always_written(&dir, &filtered, PACKAGE)?;
    lists_always_written(&dir, &filtered, NEXT)?;
    Ok(())
}

/// pbjson-build leaves an empty repeated field out, as proto3 JSON leaves
/// every default out; the lists of a list response (`List*Response`) are
/// always written here, `[]` when one holds nothing, so a reader of a
/// command's JSON (an empty `trusts` is a verdict: nothing is trusted) tells
/// an empty list from a field it was never told of. Every other message,
/// maps and scalars keep proto3's rule. In `ctxloom.v1.serde.rs`, each
/// message's guard of a repeated field, `if !self.<field>.is_empty()`,
/// becomes `if true`: the message is named in the `serialize_struct` call
/// beside it, which the descriptors map to its repeated fields.
fn lists_always_written(
    dir: &Path,
    set: &[u8],
    package: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    use prost::Message;
    use prost_types::field_descriptor_proto::{Label, Type};
    use std::collections::BTreeMap;

    fn collect(
        prefix: &str,
        message: &prost_types::DescriptorProto,
        out: &mut BTreeMap<String, Vec<String>>,
    ) {
        let full = format!("{prefix}.{}", message.name());
        let is_map = |field: &prost_types::FieldDescriptorProto| {
            field.r#type() == Type::Message
                && message.nested_type.iter().any(|nested| {
                    field.type_name().ends_with(&format!(".{}", nested.name()))
                        && nested.options.as_ref().is_some_and(|o| o.map_entry())
                })
        };
        let lists = message
            .field
            .iter()
            .filter(|field| field.label() == Label::Repeated && !is_map(field))
            .map(|field| field.name().to_string())
            .collect();
        out.insert(full.clone(), lists);
        for nested in &message.nested_type {
            collect(&full, nested, out);
        }
    }

    let fds = prost_types::FileDescriptorSet::decode(set)?;
    let mut lists = BTreeMap::new();
    for file in fds.file.iter().filter(|file| file.package() == package) {
        for message in file.message_type.iter().filter(|message| {
            message.name().starts_with("List") && message.name().ends_with("Response")
        }) {
            collect(package, message, &mut lists);
        }
    }
    let path = dir.join(format!("{package}.serde.rs"));
    let source = std::fs::read_to_string(&path)?;
    const IMPL: &str = "impl serde::Serialize for ";
    let mut written = String::with_capacity(source.len());
    for (at, block) in source.split(IMPL).enumerate() {
        if at == 0 {
            written.push_str(block);
            continue;
        }
        written.push_str(IMPL);
        let named = block
            .split_once("serialize_struct(\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(name, _)| name);
        let mut block = block.to_string();
        for field in named.and_then(|name| lists.get(name)).into_iter().flatten() {
            block = block.replace(&format!("if !self.{field}.is_empty() {{"), "if true {");
        }
        written.push_str(&block);
    }
    std::fs::write(&path, written)?;
    Ok(())
}

/// The service stubs, into `<out>/services/ctxloom.v1.rs`.
fn services(
    out: &Path,
    set: &[u8],
    server: bool,
    client: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use prost::Message;
    let dir = out.join("services");
    std::fs::create_dir_all(&dir)?;
    let fds = prost_types::FileDescriptorSet::decode(set)?;
    tonic_prost_build::configure()
        .build_server(server)
        .build_client(client)
        .build_transport(false)
        .generate_default_stubs(true)
        // The well-known types are this crate's (the JSON pass's), not
        // prost-types'.
        .compile_well_known_types(true)
        .extern_path(format!(".{PACKAGE}"), "crate::v1")
        .extern_path(format!(".{NEXT}"), "crate::v2")
        .extern_path(format!(".{RUNNER}"), "crate::runner")
        .extern_path(".io.angzarr.v1", "crate::angzarr_v1")
        .extern_path(".google.protobuf", "crate::google::protobuf")
        .out_dir(&dir)
        .compile_fds(fds)?;
    Ok(())
}

/// `SchemaName` for every top-level message of `PACKAGE` and of `NEXT`: its
/// full proto name (`ctxloom.v1.Trust`, `ctxloom.v2.Trust`), what a command's
/// document names its value by. `schema_names.rs`.
fn schema_names(set: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    use prost::Message;
    let fds = prost_types::FileDescriptorSet::decode(set)?;
    let mut source = String::new();
    for (package, module) in [(PACKAGE, "v1"), (NEXT, "v2")] {
        let mut names: Vec<String> = fds
            .file
            .iter()
            .filter(|file| file.package() == package)
            .flat_map(|file| file.message_type.iter().map(|m| m.name().to_string()))
            .collect();
        names.sort();
        for name in names {
            source.push_str(&format!(
                "\nimpl SchemaName for crate::{module}::{name} {{\n    const FULL_NAME: &'static str = \"{package}.{name}\";\n}}\n"
            ));
        }
    }
    Ok(source)
}

/// `Carries` for every top-level message of `PACKAGE`: `CALLER` true, and
/// the field answered, for a message with a `caller` field of type
/// `Caller`; false and none for every other (owner, 2026-11-18: one
/// `Caller`, at one field number, on every request made on a user's
/// behalf). `carries.rs`.
fn carries(set: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    use prost::Message;
    let fds = prost_types::FileDescriptorSet::decode(set)?;
    let caller = format!(".{PACKAGE}.Caller");
    let mut found = Vec::new();
    for file in fds.file.iter().filter(|file| file.package() == PACKAGE) {
        for message in &file.message_type {
            let carried = message
                .field
                .iter()
                .any(|field| field.name() == "caller" && field.type_name() == caller);
            found.push((message.name().to_string(), carried));
        }
    }
    found.sort();
    let mut source = String::new();
    for (name, carried) in found {
        if carried {
            source.push_str(&format!(
                "\nimpl Carries for crate::v1::{name} {{\n    const CALLER: bool = true;\n    \
                 fn caller(&self) -> Option<&crate::v1::Caller> {{\n        self.caller.as_ref()\n    }}\n    \
                 fn caller_field(&mut self) -> Option<&mut Option<crate::v1::Caller>> {{\n        Some(&mut self.caller)\n    }}\n}}\n\
                 \nimpl CarriesMut for crate::v1::{name} {{\n    \
                 fn caller_slot(&mut self) -> &mut Option<crate::v1::Caller> {{\n        &mut self.caller\n    }}\n}}\n"
            ));
        } else {
            source.push_str(&format!(
                "\nimpl Carries for crate::v1::{name} {{\n    const CALLER: bool = false;\n    \
                 fn caller(&self) -> Option<&crate::v1::Caller> {{\n        None\n    }}\n    \
                 fn caller_field(&mut self) -> Option<&mut Option<crate::v1::Caller>> {{\n        None\n    }}\n}}\n"
            ));
        }
    }
    Ok(source)
}

/// The messages of a package's files, by name.
type Messages = std::collections::BTreeMap<String, prost_types::DescriptorProto>;

/// The fields of a message as a comparison sees them: number, name, type
/// (either package's own types by their short name), label.
fn shape(message: &prost_types::DescriptorProto) -> Vec<String> {
    let short = |name: &str| {
        let name = name.strip_prefix(&format!(".{PACKAGE}.")).unwrap_or(name);
        name.strip_prefix(&format!(".{NEXT}."))
            .unwrap_or(name)
            .to_string()
    };
    message
        .field
        .iter()
        .map(|field| {
            format!(
                "{} {} {} {:?} {:?}",
                field.number(),
                field.name(),
                short(field.type_name()),
                field.r#type(),
                field.label(),
            )
        })
        .collect()
}

/// `Lifts` of `next` (a message of `NEXT`) for `first` (`PACKAGE`'s): the same
/// bytes, or, with `field`, `first` as the one field of `next`.
fn lifts(next: &str, first: &str, field: Option<&str>) -> String {
    let (from, into) = match field {
        Some(field) => (
            format!("Ok(Self {{ {field}: Some(lift(&first)?) }})"),
            format!("lift(&self.{field}.ok_or(Lifted::Unanswered(\"{next}\"))?)"),
        ),
        None => ("lift(&first)".to_string(), "lift(&self)".to_string()),
    };
    format!(
        "impl Lifts for crate::v2::{next} {{\n    type V1 = crate::v1::{first};\n    \
         fn from_v1(first: Self::V1) -> Result<Self, Lifted> {{\n        {from}\n    }}\n    \
         fn into_v1(self) -> Result<Self::V1, Lifted> {{\n        {into}\n    }}\n}}\n"
    )
}

/// The `Lifts` of the response `response` of `NEXT`'s method, whose
/// counterpart in `PACKAGE` answers `old`: the same fields, or `old` as its
/// field 1; anything else is an error.
fn answer_lifts(
    response: &str,
    old: &str,
    next: &Messages,
    first: &Messages,
) -> Result<String, String> {
    let answer = next
        .get(response)
        .ok_or_else(|| format!("{NEXT}'s {response} is not a message of its own"))?;
    let source = first
        .get(old)
        .ok_or_else(|| format!("{PACKAGE}'s {old} is not a message"))?;
    let holds = answer.field.len() == 1
        && answer.field[0].number() == 1
        && answer.field[0].type_name() == format!(".{NEXT}.{old}");
    if holds {
        Ok(lifts(response, old, Some(answer.field[0].name())))
    } else if shape(answer) == shape(source) {
        Ok(lifts(response, old, None))
    } else {
        Err(format!(
            "{NEXT}'s {response} is neither {PACKAGE}'s {old} nor holds it as its field 1"
        ))
    }
}

/// The messages of `package`'s files.
fn messages_of(fds: &prost_types::FileDescriptorSet, package: &str) -> Messages {
    fds.file
        .iter()
        .filter(|file| file.package() == package)
        .flat_map(|file| file.message_type.clone())
        .map(|message| (message.name().to_string(), message))
        .collect()
}

/// The methods of `package`'s services.
fn methods_of(
    fds: &prost_types::FileDescriptorSet,
    package: &str,
) -> Vec<prost_types::MethodDescriptorProto> {
    fds.file
        .iter()
        .filter(|file| file.package() == package)
        .flat_map(|file| &file.service)
        .flat_map(|service| service.method.clone())
        .collect()
}

/// A method name as the snake case of its Rust function.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (at, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && at > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The bridge between `PACKAGE`'s service and `NEXT`'s (`bridge.rs`): `Lifts`
/// for every request and response message of `NEXT`'s service, saying which
/// message of `PACKAGE` it is the other form of, and the two tables of the
/// service's methods (`v2_unary!`, `v2_streaming!`) that the server and the
/// client generate their halves of the bridge from. A response message is
/// one of `PACKAGE`'s as it is (the same fields), or holds it as its one
/// field 1 (the `Get` of a resource); any other shape is a build error, as is
/// a method `PACKAGE`'s service lacks or answers another request.
fn bridge(set: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    use prost::Message;
    let fds = prost_types::FileDescriptorSet::decode(set)?;
    let (first, next) = (methods_of(&fds, PACKAGE), methods_of(&fds, NEXT));
    let (first_messages, next_messages) = (messages_of(&fds, PACKAGE), messages_of(&fds, NEXT));
    let short = |name: &str, package: &str| {
        name.strip_prefix(&format!(".{package}."))
            .unwrap_or(name)
            .to_string()
    };
    let mut impls = std::collections::BTreeSet::new();
    let (mut unary, mut streaming) = (String::new(), String::new());
    for method in &next {
        let name = method.name();
        let counterpart = first
            .iter()
            .find(|other| other.name() == name)
            .ok_or_else(|| format!("{NEXT}'s {name} is no method of {PACKAGE}'s service"))?;
        let (request, response) = (
            short(method.input_type(), NEXT),
            short(method.output_type(), NEXT),
        );
        let (old_request, old_response) = (
            short(counterpart.input_type(), PACKAGE),
            short(counterpart.output_type(), PACKAGE),
        );
        if request != old_request
            || method.server_streaming() != counterpart.server_streaming()
            || method.client_streaming() != counterpart.client_streaming()
        {
            return Err(
                format!("{NEXT}'s {name} takes another request or streams otherwise").into(),
            );
        }
        if next_messages.get(&request).map(shape) != first_messages.get(&old_request).map(shape) {
            return Err(format!("{NEXT}'s {request} has other fields than {PACKAGE}'s").into());
        }
        impls.insert(lifts(&request, &old_request, None));
        impls.insert(answer_lifts(
            &response,
            &old_response,
            &next_messages,
            &first_messages,
        )?);
        let row = format!(
            "        {} ({name}) {request} => {response},\n",
            snake(name)
        );
        if method.server_streaming() {
            streaming.push_str(&row);
        } else {
            unary.push_str(&row);
        }
    }
    let mut source = impls
        .into_iter()
        .fold(String::new(), |all, each| all + &each + "\n");
    source.push_str(&format!(
        "/// The unary methods of `{NEXT}`'s service, one row each: `snake (Rpc) Request =>\n\
         /// Response`, handed to `$each`.\nmacro_rules! v2_unary {{\n    ($each:ident) => {{\n        $each! {{\n{unary}        }}\n    }};\n}}\n\n\
         /// The server-streaming methods, as [`v2_unary!`]'s rows.\nmacro_rules! v2_streaming {{\n    ($each:ident) => {{\n        $each! {{\n{streaming}        }}\n    }};\n}}\n\npub(crate) use {{v2_streaming, v2_unary}};\n"
    ));
    Ok(source)
}

/// A reader of protobuf's wire format: just what the walk needs.
struct Wire<'a>(&'a [u8]);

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
    fn field(&mut self) -> Result<Option<(u64, Field<'a>)>, String> {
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

enum Field<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Skipped,
}

/// Every top-level message of `PACKAGE` that declares a refusal status,
/// with it: `refusals.rs`.
fn refusals(set: &[u8]) -> Result<String, String> {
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
        if package != PACKAGE {
            continue;
        }
        for message in messages {
            if let Some(declared) = declared(message)? {
                found.push(declared);
            }
        }
    }
    found.sort();
    let mut source = String::from(
        "/// A typed refusal message of the daemon's API: the status it is refused\n\
         /// with, the `google.rpc.Code` number its `(refusal_status)` declares.\n\
         pub trait Refusal: ::prost::Name {\n    const REFUSAL_STATUS: i32;\n}\n",
    );
    for (name, status) in found {
        source.push_str(&format!(
            "\nimpl Refusal for crate::v1::{name} {{\n    const REFUSAL_STATUS: i32 = {status};\n}}\n"
        ));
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
