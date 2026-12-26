//! ctxloom's own gRPC services, generated from `proto/`: the agent's, which the runner serves
//! (`ctxloom.next.agent.v1`). The person's, which the daemon serves, is a second package here, built later.
//!
//! The messages are always built; the server side is behind the feature `server` and the client side
//! behind `client`.
//!
//! What the agent may call is what the compiled descriptor says ([`calls_offered`]), never a list
//! written beside it.

use prost::Message;

/// The agent's service, `ctxloom.next.agent.v1`.
#[allow(clippy::all, clippy::pedantic, clippy::nursery)] // generated code
pub mod agent {
    pub mod v1 {
        include!(concat!(env!("OUT_DIR"), "/ctxloom.next.agent.v1.rs"));
    }
}

/// The compiled descriptor set of every package of this crate.
pub const DESCRIPTOR_SET: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/agent.descriptor.bin"));

/// The largest message either side of the agent's service takes: a hook's payload can hold a long
/// tool output, and the default of four megabytes would cut it.
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// The package of the agent's service.
pub const AGENT_PACKAGE: &str = "ctxloom.next.agent.v1";

/// One rpc of a service, as the descriptor has it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rpc {
    /// The service's full name, `package.Service`.
    pub service: String,
    pub method: String,
    /// The request message's short name.
    pub request: String,
    /// The response message's short name.
    pub response: String,
}

/// Every call that an agent can make, read from the compiled descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallsOffered {
    /// Each rpc of the agent's service.
    pub rpcs: Vec<Rpc>,
    /// Each tool, by the name of its field in the `tool` choice of `ToolRequest`.
    pub tools: Vec<String>,
    /// Each field name of each message that a caller sends, as `Message.field`.
    pub request_fields: Vec<String>,
}

/// Every rpc and every tool the agent's service offers, from the compiled descriptor.
///
/// This is the descriptor itself, decoded; the standard that lists what a server speaks over the wire
/// is gRPC server reflection (see the crate `door-grpc`).
pub fn calls_offered() -> CallsOffered {
    let set = prost_types::FileDescriptorSet::decode(DESCRIPTOR_SET)
        .expect("the descriptor set that the build wrote decodes");
    let short = |name: &str| name.rsplit('.').next().unwrap_or(name).to_owned();
    let mut rpcs = Vec::new();
    let mut tools = Vec::new();
    let mut request_fields = Vec::new();
    for file in set.file.iter().filter(|f| f.package() == AGENT_PACKAGE) {
        for service in &file.service {
            for method in &service.method {
                rpcs.push(Rpc {
                    service: format!("{}.{}", file.package(), service.name()),
                    method: method.name().to_owned(),
                    request: short(method.input_type()),
                    response: short(method.output_type()),
                });
            }
        }
        let requests: Vec<String> = file
            .service
            .iter()
            .flat_map(|s| s.method.iter().map(|m| short(m.input_type())))
            .collect();
        for message in &file.message_type {
            if message.name() == "ToolRequest" {
                tools.extend(
                    message
                        .field
                        .iter()
                        .filter(|f| f.oneof_index.is_some())
                        .map(|f| f.name().to_owned()),
                );
            }
            if requests.iter().any(|r| r == message.name()) || is_tool_message(file, message) {
                request_fields.extend(
                    message
                        .field
                        .iter()
                        .map(|f| format!("{}.{}", message.name(), f.name())),
                );
            }
        }
    }
    rpcs.sort();
    CallsOffered {
        rpcs,
        tools,
        request_fields,
    }
}

/// Whether `message` is what a tool of `ToolRequest` carries.
fn is_tool_message(
    file: &prost_types::FileDescriptorProto,
    message: &prost_types::DescriptorProto,
) -> bool {
    file.message_type
        .iter()
        .filter(|m| m.name() == "ToolRequest")
        .flat_map(|m| m.field.iter())
        .any(|f| f.type_name().rsplit('.').next() == Some(message.name()))
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
