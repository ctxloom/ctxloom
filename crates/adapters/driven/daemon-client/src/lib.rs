//! daemon-ports' [`DaemonApi`] over gRPC (owner M7, slice 2 step 5): the
//! `Ctxloom` service's client, built from what the discovery file names
//! (T12, S5). Every call goes over TLS pinning the daemon's certificate as
//! its SOLE root (no system roots, no plaintext), presents the user bearer,
//! and is bounded by a deadline. A status is read back as [`Called`]: a
//! refusal as its typed message from `google.rpc.Status.details` (S11).
//! A domain write goes to angzarr's command coordinator the daemon serves
//! beside the service, `HandleSync` (slice 3 step 4), the same way. The
//! daemon's standing warnings ride every answer's metadata (owner ruling
//! OD-55, [`daemon_proto::WARNING_METADATA`]), a refusal's too: a client
//! [`DaemonClient::hearing`] them is told each answer's, so no call is made
//! to ask for them.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::v1::{CommandBook, DeliveryOutcome, ReferenceBook};
use angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use angzarr_proto_transport_distributed::v1::HandleSyncRequest;
use daemon_ports::{Called, DaemonApi, LibraryChanges, RunEvents, SessionSignals, Synced};
use daemon_proto::service::ctxloom_client::CtxloomClient;
use daemon_proto::ClientV2;
use daemon_proto::{v1, Packages};
use hook_line::HookLine;
use prost::{Message, Name};
use run_ports::{
    CommandSink, Delivery, Discovery, HeldBody, HeldCommand, Infrastructure, PublicCert, Token,
};
use tonic::metadata::MetadataMap;
use tonic::transport::Channel;
use tonic::{Request, Status};

/// The service's own path, for a method a status names.
const SERVICE: &str = "/ctxloom.v1.Ctxloom/";

/// The daemon a discovery file names, as a client calls it.
#[derive(Clone)]
pub struct DaemonClient {
    endpoint: String,
    cert: PublicCert,
    bearer: Token,
    within: Duration,
    /// A destroy's deadline (`DeleteSession`, `SweepSessions`).
    destroying: Duration,
    /// What is told the warnings each answer carries (OD-55), if anything.
    hears: Option<Hears>,
    /// What every request made on the user's behalf carries of its client
    /// (owner, 2026-11-18): filled into each one's `Caller` where the
    /// request says none of its own.
    caller: Option<v1::Caller>,
    /// The packages every request offers the daemon, in its `ctxloom-api`
    /// header (a held command offers the offer it was written under).
    offer: Packages,
    /// Whether every call rides the process's one channel
    /// ([`DaemonClient::sharing`]) rather than dialing its own.
    shared: bool,
}

/// What a client tells the daemon's warnings an answer carried: called
/// once per answer that carries any, with them in order.
pub type Hears = Arc<dyn Fn(Vec<v1::Notice>) + Send + Sync>;

impl std::fmt::Debug for DaemonClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DaemonClient")
            .field("endpoint", &self.endpoint)
            .field("bearer", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl DaemonClient {
    /// The daemon `found` names, each call within `within`, each request
    /// offering `offer`: the daemon judges every call by it, so a client
    /// built without one is refused.
    pub fn new(found: &Discovery, within: Duration, offer: Packages) -> DaemonClient {
        DaemonClient {
            endpoint: found.endpoint.clone(),
            cert: found.cert.clone(),
            bearer: found.bearer.clone(),
            within,
            destroying: within,
            hears: None,
            caller: None,
            offer,
            shared: false,
        }
    }

    /// This client, every call over the process's one channel to the daemon
    /// (`hook_line::HookLine`) instead of a fresh one each: a hook's context
    /// call and ack, and its facts and probe, share one TLS connection.
    pub fn sharing(self) -> DaemonClient {
        DaemonClient {
            shared: true,
            ..self
        }
    }

    /// This client, every request that carries a `Caller` filled with
    /// `caller` where it names none of its own (its directory, environment,
    /// flags, presentable, client): the one place every request a process
    /// makes of the daemon is given its client, whatever path built it.
    pub fn filling(self, caller: v1::Caller) -> DaemonClient {
        DaemonClient {
            caller: Some(caller),
            ..self
        }
    }

    /// This client, the warnings each answer carries (OD-55) told to
    /// `hears`.
    pub fn hearing(self, hears: Hears) -> DaemonClient {
        DaemonClient {
            hears: Some(hears),
            ..self
        }
    }

    /// The warnings `metadata` carries told to what hears them, if any do.
    fn heard(&self, metadata: &MetadataMap) {
        if let Some(hears) = &self.hears {
            let warnings = warnings_in(metadata);
            if !warnings.is_empty() {
                hears(warnings);
            }
        }
    }

    /// The notices a plain read's `metadata` carries (a read of a projection
    /// that is behind says how current it is, [`daemon_proto::NOTICE_METADATA`])
    /// told to what hears, if any does: said by the command as the warnings
    /// are. A library read's notices are its own ([`notices_in`]).
    fn heard_notices(&self, metadata: &MetadataMap) {
        if let Some(hears) = &self.hears {
            let notices = notices_in(metadata);
            if !notices.is_empty() {
                hears(notices);
            }
        }
    }

    /// This client, each destroy (`DeleteSession`, `SweepSessions`: its
    /// worktrees' git can outlast a read's deadline) bounded by `within`.
    pub fn destroying(self, within: Duration) -> DaemonClient {
        DaemonClient {
            destroying: within,
            ..self
        }
    }

    /// A client to the daemon, over its channel (connected within
    /// `within`; each call is bounded by its own deadline, so a call past
    /// it is unreachable, never a cancelled status).
    async fn client(&self) -> Result<ClientV2<Channel>, Called> {
        Ok(ClientV2::new(self.channel().await?, unliftable))
    }

    /// A client of the daemon API's first package, which a lifecycle call
    /// speaks (see [`DaemonClient::lifecycle`]).
    async fn first_client(&self) -> Result<CtxloomClient<Channel>, Called> {
        Ok(CtxloomClient::new(self.channel().await?))
    }

    /// The coordinator's client, over its channel.
    async fn coordinator(&self) -> Result<CommandHandlerCoordinatorServiceClient<Channel>, Called> {
        Ok(CommandHandlerCoordinatorServiceClient::new(
            self.channel().await?,
        ))
    }

    /// A channel to the daemon, pinning its certificate: the process's one
    /// ([`DaemonClient::sharing`]), else a fresh one.
    async fn channel(&self) -> Result<Channel, Called> {
        let dialed = match self.shared {
            true => {
                HookLine::process()
                    .channel(&self.endpoint, &self.cert, self.within)
                    .await
            }
            false => local_dial::pinned_channel(
                &self.endpoint,
                &self.cert,
                self.within,
                local_record::Keepalive::default(),
            )
            .await
            .map_err(|e| e.to_string()),
        };
        dialed.map_err(|detail| Called::Unreachable { detail })
    }

    /// `message`, a request of the `Ctxloom` service, its caller filled
    /// with this client's ([`DaemonClient::filling`]), with the user bearer
    /// and this client's offer.
    fn asked<T: daemon_proto::Carries>(&self, message: T) -> Result<Request<T>, Called> {
        self.asked_offering(message, &self.offer)
    }

    /// [`DaemonClient::asked`] for a lifecycle call (`GetDaemon`,
    /// `StopDaemon`): it speaks the daemon API's FIRST package, and offers it
    /// alone, a client-side rule so that a newer client can still ask an
    /// older daemon to stop when it is idle (OD-3), with no exception on the
    /// server: every daemon of the API serves the first package.
    fn lifecycle<T: daemon_proto::Carries>(&self, message: T) -> Result<Request<T>, Called> {
        self.asked_offering(message, &Packages::of([daemon_proto::API_FIRST]))
    }

    fn asked_offering<T: daemon_proto::Carries>(
        &self,
        mut message: T,
        offer: &Packages,
    ) -> Result<Request<T>, Called> {
        if let Some(caller) = &self.caller {
            message.fill_caller_from(caller);
        }
        self.request(message, offer)
    }

    /// This client, offering what `command` was held under: its own offer
    /// where the command recorded none.
    fn as_written(&self, command: &HeldCommand) -> DaemonClient {
        match &command.offer {
            Some(offer) => DaemonClient {
                offer: offer.clone(),
                ..self.clone()
            },
            None => self.clone(),
        }
    }

    /// `message`, a request of the coordinator (it carries no caller), with
    /// the user bearer and this client's offer.
    fn coordinated<T>(&self, message: T) -> Result<Request<T>, Called> {
        self.request(message, &self.offer)
    }

    /// `message`, with the user bearer and `offer` as its `ctxloom-api`.
    fn request<T>(&self, message: T, offer: &Packages) -> Result<Request<T>, Called> {
        let mut request = Request::new(message);
        let value = self
            .bearer
            .to_authorization()
            .parse()
            .map_err(|_| Called::Unauthenticated)?;
        request.metadata_mut().insert("authorization", value);
        let offered = offer.text().parse().map_err(|_| Called::Unauthenticated)?;
        request
            .metadata_mut()
            .insert(daemon_proto::API_METADATA, offered);
        Ok(request)
    }
}

impl CommandSink for DaemonClient {
    /// A held command through the daemon this client names, within `within`
    /// in all (connect included): a held book through the coordinator's
    /// `Handle`, a held request as the method of its type URL, the typed
    /// client's own calls, so every status is read back as [`Called`] and
    /// then for the command ([`delivery_of_called`]).
    fn deliver_command(&self, command: &HeldCommand, within: Duration) -> Delivery {
        // A runtime of its own, on a thread of its own: this may be called
        // from inside another runtime's thread, which cannot block on one.
        std::thread::scope(|scope| {
            let sent = scope.spawn(|| {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .enable_io()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        return Delivery::Unavailable {
                            detail: format!("no runtime to deliver on: {e}"),
                        }
                    }
                };
                // Under the offer the command was held under (this client's
                // own where it recorded none).
                let client = self.as_written(command);
                runtime.block_on(async {
                    match tokio::time::timeout(within, client.held(command)).await {
                        Ok(delivery) => delivery,
                        Err(_) => Delivery::TimedOut,
                    }
                })
            });
            sent.join().unwrap_or_else(|_| Delivery::Unavailable {
                detail: "the delivery panicked".to_string(),
            })
        })
    }
}

impl DaemonClient {
    /// `command`, sent: what the daemon said of it.
    async fn held(&self, command: &HeldCommand) -> Delivery {
        match &command.body {
            HeldBody::Book(bytes) => match CommandBook::decode(bytes.as_slice()) {
                Ok(book) => match self.handle(book).await {
                    Ok(true) => Delivery::Applied,
                    Ok(false) => Delivery::Duplicate,
                    Err(called) => delivery_of_called(&called),
                },
                Err(e) => unreadable(&command.key, &format!("its book does not decode: {e}")),
            },
            HeldBody::Request { type_url, value } => {
                let name = type_url.rsplit('/').next().unwrap_or_default();
                if name == v1::SendMessageRequest::full_name() {
                    match request::<v1::SendMessageRequest>(command, value) {
                        Ok(asked) => answered(self.send_message(asked).await, |r| r.applied),
                        Err(refused) => refused,
                    }
                } else if name == v1::CloseSessionRequest::full_name() {
                    match request::<v1::CloseSessionRequest>(command, value) {
                        Ok(asked) => answered(self.close_session(asked).await, |r| r.applied),
                        Err(refused) => refused,
                    }
                } else if name == v1::AcknowledgeHookDeliveryRequest::full_name() {
                    match request::<v1::AcknowledgeHookDeliveryRequest>(command, value) {
                        Ok(asked) => {
                            answered(self.acknowledge_hook_delivery(asked).await, |_| None)
                        }
                        Err(refused) => refused,
                    }
                } else {
                    unreadable(
                        &command.key,
                        &format!("it is a {name}, which no client sends"),
                    )
                }
            }
        }
    }
}

/// A held command that can never be delivered: final, said.
fn unreadable(key: &str, why: &str) -> Delivery {
    Delivery::Refused {
        detail: format!("the held command {key} cannot be sent: {why}"),
    }
}

/// `value` as the request `M` the command held, or the final refusal that
/// it is not.
fn request<M: Message + Default>(command: &HeldCommand, value: &[u8]) -> Result<M, Delivery> {
    M::decode(value)
        .map_err(|e| unreadable(&command.key, &format!("its request does not decode: {e}")))
}

/// What a daemon-API write's answer means: its response's `applied` says a
/// call that did nothing because the daemon had it already (false) is a
/// duplicate; a response that says nothing is applied.
fn answered<R>(answer: Result<R, Called>, applied: impl Fn(&R) -> Option<bool>) -> Delivery {
    match answer {
        Ok(response) if applied(&response) == Some(false) => Delivery::Duplicate,
        Ok(_) => Delivery::Applied,
        Err(called) => delivery_of_called(&called),
    }
}

/// What `called` means to a held command: the daemon not answering, or not
/// being in a state to judge it (draining, its home gone), or failing in a
/// way a later try may not, leaves it unsettled (held); the daemon's
/// judgement of the command (a domain refusal, a method it does not serve,
/// a request it cannot read) is final.
///
/// A credential the daemon did not take is unsettled too, not final: the
/// discovery file a flush read may name a daemon that has restarted since,
/// and the next flush reads it again. A command is a person's or an
/// agent's act, never dropped for it.
pub(crate) fn delivery_of_called(called: &Called) -> Delivery {
    match called {
        // Held either way: a command's key makes its redelivery a DUPLICATE.
        Called::Unreachable { detail } | Called::Unanswered { detail } => Delivery::Unavailable {
            detail: detail.clone(),
        },
        Called::Unauthenticated => Delivery::Unavailable {
            detail: "the daemon did not take the bearer".to_string(),
        },
        Called::Refused { refusal, .. } => {
            let name = refusal.type_url.rsplit('/').next().unwrap_or_default();
            let detail = format!("the daemon refused it: {name}");
            if [
                v1::ClientRevisionUnliftable::full_name(),
                v1::ClientRevisionUnoffered::full_name(),
            ]
            .iter()
            .any(|never| never == name)
            {
                // Final, and carried whole: its code and args are said where
                // it is shown.
                return Delivery::Unaccepted {
                    refusal: daemon_proto::google::protobuf::Any {
                        type_url: refusal.type_url.clone(),
                        value: refusal.value.clone(),
                    },
                };
            }
            if [
                v1::DaemonDraining::full_name(),
                v1::DaemonHomeGone::full_name(),
                // A daemon older than the client: the command stays held for
                // one of its revision.
                v1::ClientRevisionNewer::full_name(),
            ]
            .iter()
            .any(|unjudged| unjudged == name)
            {
                Delivery::Unavailable { detail }
            } else {
                Delivery::Refused { detail }
            }
        }
        Called::Unimplemented { method } => Delivery::Refused {
            detail: format!("the daemon does not serve {method}"),
        },
        Called::Diagnosed { code, .. } => Delivery::Refused {
            detail: format!("the daemon refused it: {code}"),
        },
        Called::Failed { code, detail } => match Infrastructure::read(*code, &[]) {
            Some(
                Infrastructure::Conflict
                | Infrastructure::Exhausted
                | Infrastructure::Unknown
                | Infrastructure::Failed
                | Infrastructure::DataLoss
                | Infrastructure::Unavailable
                | Infrastructure::TimedOut,
            ) => Delivery::Unavailable {
                detail: detail.clone(),
            },
            _ => Delivery::Refused {
                detail: format!("the daemon refused it: {detail}"),
            },
        },
    }
}

/// `google.rpc.Status`: what a status's details carry.
#[derive(Clone, PartialEq, Message)]
struct RpcStatus {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(string, tag = "2")]
    message: String,
    #[prost(message, repeated, tag = "3")]
    details: Vec<prost_types::Any>,
}

/// The daemon's warnings `metadata` carries (OD-55), in order: each
/// [`daemon_proto::WARNING_METADATA`] value a prost-encoded `Notice`; one
/// that does not decode is passed over.
pub fn warnings_in(metadata: &MetadataMap) -> Vec<v1::Notice> {
    metadata
        .get_all_bin(daemon_proto::WARNING_METADATA)
        .iter()
        .filter_map(|value| value.to_bytes().ok())
        .filter_map(|bytes| v1::Notice::decode(bytes).ok())
        .collect()
}

/// What an answer's metadata says of the daemon that gave it
/// ([`daemon_proto::VERSION_METADATA`], [`daemon_proto::API_METADATA`]): its
/// release and the packages it agreed to serve this call in, each `None`
/// where the answer names none or names one that does not read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServedBy {
    /// The daemon's build stamp.
    pub version: Option<String>,
    /// The packages the daemon agreed to, echoing the call's offer.
    pub agreed: Option<Packages>,
}

/// The release and agreed packages `metadata` names ([`ServedBy`]).
pub fn served_by(metadata: &MetadataMap) -> ServedBy {
    let text = |key: &str| metadata.get(key).and_then(|value| value.to_str().ok());
    ServedBy {
        version: text(daemon_proto::VERSION_METADATA).map(str::to_string),
        agreed: text(daemon_proto::API_METADATA).and_then(|text| Packages::read(text).ok()),
    }
}

/// The notices a library read's answer carries (step 10a U2,
/// [`daemon_proto::NOTICE_METADATA`]), in order; one that does not decode
/// is left out.
pub fn notices_in(metadata: &MetadataMap) -> Vec<v1::Notice> {
    metadata
        .get_all_bin(daemon_proto::NOTICE_METADATA)
        .iter()
        .filter_map(|value| value.to_bytes().ok())
        .filter_map(|bytes| v1::Notice::decode(bytes).ok())
        .collect()
}

/// `google.rpc.ErrorInfo`'s args (its `metadata`; its key, field 1, and
/// domain, field 2, are not read).
#[derive(Clone, PartialEq, Message)]
struct ErrorInfo {
    #[prost(string, tag = "1")]
    reason: String,
    #[prost(string, tag = "2")]
    domain: String,
    #[prost(map = "string, string", tag = "3")]
    metadata: std::collections::HashMap<String, String>,
}

/// A command the coordinator service refused: it answers OK with the typed refusal packed and
/// no code of its own, so the call is refused under the status the refusal's type declares
/// (`daemon_proto::refusal_status_or`, the chain the daemon answers under too), or as an unmet
/// precondition for a type none declares; the typed refusal beside it for a caller to branch on.
fn refused(refusal: angzarr_embedded::Any) -> Called {
    Called::Refused {
        code: daemon_proto::refusal_status_or(&refusal.type_url, Infrastructure::Unmet.status()),
        refusal: prost_types::Any {
            type_url: refusal.type_url,
            value: refusal.value.to_vec(),
        },
    }
}

/// The `ErrorInfo` domain of a failure the daemon says in a diagnostic of
/// its own (daemon-api-grpc's): its reason is the diagnostic's code.
const DIAGNOSED_DOMAIN: &str = run_ports::DIAGNOSED;

/// The diagnostic a failure's details say it in, if they do.
fn diagnosed(details: &[prost_types::Any]) -> Option<Called> {
    let info = details
        .iter()
        .filter(|any| any.type_url.ends_with("/google.rpc.ErrorInfo"))
        .filter_map(|any| ErrorInfo::decode(any.value.as_slice()).ok())
        .find(|info| info.domain == DIAGNOSED_DOMAIN && !info.reason.is_empty())?;
    let mut args: Vec<(String, String)> = info.metadata.into_iter().collect();
    args.sort();
    Some(Called::Diagnosed {
        code: info.reason,
        args,
    })
}

/// The typed refusal a refused command's ErrorInfo names by its type alone
/// (its `refusal_type` arg), as that type with no fields: the answer when the
/// status carries no refusal object beside the ErrorInfo.
fn named_refusal(details: &[prost_types::Any]) -> Option<prost_types::Any> {
    let key = angzarr_embedded::angzarr_proto::v1::reason_args::REFUSAL_TYPE;
    details
        .iter()
        .filter(|any| any.type_url.ends_with("/google.rpc.ErrorInfo"))
        .filter_map(|any| ErrorInfo::decode(any.value.as_slice()).ok())
        .find_map(|info| info.metadata.get(key).cloned())
        .filter(|name| !name.is_empty())
        .map(|name| prost_types::Any {
            type_url: format!("type.googleapis.com/{name}"),
            value: Vec::new(),
        })
}

/// What `status`, answered to `method`, came to.
pub fn called(method: &str, status: &Status) -> Called {
    let details = RpcStatus::decode(status.details())
        .map(|rpc| rpc.details)
        .unwrap_or_default();
    // A typed refusal is the one detail that is no `google.rpc.ErrorInfo`
    // (angzarr's own statuses, UNAUTHENTICATED's among them, carry one);
    // a coordinator's refusal of a command carries its object there, and
    // failing that its ErrorInfo names the type.
    let typed = details
        .iter()
        .find(|any| !any.type_url.ends_with("/google.rpc.ErrorInfo"))
        .cloned()
        .or_else(|| named_refusal(&details));
    if let Some(refusal) = typed {
        return Called::Refused {
            code: status.code() as i32,
            refusal,
        };
    }
    // A failure said in a diagnostic of its own is that diagnostic.
    if let Some(said) = diagnosed(&details) {
        return said;
    }
    // Any other status is read back through the infrastructure tree's one
    // root, which names it (by its number: no key is read).
    let code = status.code() as i32;
    match Infrastructure::read(code, &[]) {
        Some(Infrastructure::Unauthenticated) => Called::Unauthenticated,
        Some(Infrastructure::Unimplemented) => Called::Unimplemented {
            method: format!("{SERVICE}{method}"),
        },
        Some(Infrastructure::Unavailable) => Called::Unreachable {
            detail: status.message().to_string(),
        },
        Some(Infrastructure::TimedOut) => Called::Unanswered {
            detail: status.message().to_string(),
        },
        _ => Called::Failed {
            code,
            detail: status.message().to_string(),
        },
    }
}

/// The status a message that does not lift to the first package's is read
/// as: the daemon's own fault.
fn unliftable(lifted: daemon_proto::Lifted) -> Status {
    Status::new(
        tonic::Code::from_i32(Infrastructure::Failed.status()),
        lifted.to_string(),
    )
}

/// What a call's `status` came to: one the transport raised (it has a
/// source: the connection dropped or reset mid-call, the daemon gone) is
/// unreachable, as a daemon not there is; one the daemon answered is
/// [`called`].
fn came_to(method: &str, status: &Status) -> Called {
    match std::error::Error::source(status) {
        Some(_) => Called::Unreachable {
            detail: chain(status),
        },
        None => called(method, status),
    }
}

/// An error with its sources, as one line.
fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// What is left until `until` by the system's clock; nothing once past.
fn remaining(until: daemon_ports::Until) -> Duration {
    let until = std::time::UNIX_EPOCH
        + Duration::new(
            u64::try_from(until.seconds).unwrap_or(0),
            u32::try_from(until.nanos).unwrap_or(0),
        );
    until
        .duration_since(std::time::SystemTime::now())
        .unwrap_or(Duration::ZERO)
}

/// One call: `$method` of the client with `$message`, its status read back,
/// within the client's deadline for a read (or `$within`).
macro_rules! call {
    // A lifecycle call offers the daemon API's family alone.
    ($self:ident, lifecycle, $method:ident, $name:expr, $message:expr) => {{
        call!(@on $self, first_client, lifecycle, $method, $name, $message, $self.within)
    }};
    ($self:ident, $method:ident, $name:expr, $message:expr) => {{
        call!($self, $method, $name, $message, $self.within)
    }};
    ($self:ident, $method:ident, $name:expr, $message:expr, $within:expr) => {{
        call!(@on $self, client, asked, $method, $name, $message, $within)
    }};
    // The coordinator's own messages carry no caller.
    ($self:ident, coordinator, $method:ident, $name:expr, $message:expr, $within:expr) => {{
        call!(@on $self, coordinator, coordinated, $method, $name, $message, $within)
    }};
    (@on $self:ident, $client:ident, $made:ident, $method:ident, $name:expr, $message:expr, $within:expr) => {{
        let within: Duration = $within;
        let mut client = $self.$client().await?;
        let request = $self.$made($message)?;
        let answered = tokio::time::timeout(within, client.$method(request)).await;
        match answered {
            Ok(Ok(response)) => {
                $self.heard(response.metadata());
                $self.heard_notices(response.metadata());
                Ok(response.into_inner())
            }
            Ok(Err(status)) => {
                $self.heard(status.metadata());
                Err(came_to($name, &status))
            }
            Err(_) => Err(Called::Unanswered {
                detail: format!("no answer within {within:?}"),
            }),
        }
    }};
}

impl DaemonApi for DaemonClient {
    async fn get_daemon(&self, request: v1::GetDaemonRequest) -> Result<v1::Daemon, Called> {
        call!(self, lifecycle, get_daemon, "GetDaemon", request)
    }

    async fn stop_daemon(&self, request: v1::StopDaemonRequest) -> Result<v1::Daemon, Called> {
        call!(self, lifecycle, stop_daemon, "StopDaemon", request)
    }

    async fn resolve_project(
        &self,
        request: v1::ResolveProjectRequest,
    ) -> Result<v1::Project, Called> {
        call!(self, resolve_project, "ResolveProject", request)
    }

    async fn get_project(&self, request: v1::GetProjectRequest) -> Result<v1::Project, Called> {
        call!(self, get_project, "GetProject", request)
    }

    async fn get_session(&self, request: v1::GetSessionRequest) -> Result<v1::Session, Called> {
        call!(self, get_session, "GetSession", request)
    }

    async fn list_sessions(
        &self,
        request: v1::ListSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        call!(self, list_sessions, "ListSessions", request)
    }

    async fn search_sessions(
        &self,
        request: v1::SearchSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        call!(self, search_sessions, "SearchSessions", request)
    }

    async fn get_transcript(
        &self,
        request: v1::GetTranscriptRequest,
    ) -> Result<v1::Transcript, Called> {
        call!(self, get_transcript, "GetTranscript", request)
    }

    async fn assemble_context(
        &self,
        request: v1::AssembleContextRequest,
    ) -> Result<v1::AssembledContext, Called> {
        // An assembly runs companions in the daemon: a destroy's deadline.
        call!(
            self,
            assemble_context,
            "AssembleContext",
            request,
            self.destroying
        )
    }

    async fn get_trust(&self, request: v1::GetTrustRequest) -> Result<v1::Trust, Called> {
        // A preview reads the project's config in the daemon: a destroy's
        // deadline, as an assembly's.
        call!(self, get_trust, "GetTrust", request, self.destroying)
    }

    async fn list_trusts(
        &self,
        request: v1::ListTrustsRequest,
    ) -> Result<v1::ListTrustsResponse, Called> {
        call!(self, list_trusts, "ListTrusts", request)
    }

    async fn list_home_writes(
        &self,
        request: v1::ListHomeWritesRequest,
    ) -> Result<v1::ListHomeWritesResponse, Called> {
        call!(self, list_home_writes, "ListHomeWrites", request)
    }

    async fn update_home_write(
        &self,
        request: v1::UpdateHomeWriteRequest,
    ) -> Result<v1::UpdateHomeWriteResponse, Called> {
        call!(self, update_home_write, "UpdateHomeWrite", request)
    }

    async fn create_approval(
        &self,
        request: v1::CreateApprovalRequest,
    ) -> Result<v1::Approval, Called> {
        // An ask is minted, claimed and recorded before it is answered: a
        // write's deadline, as a run's.
        call!(
            self,
            create_approval,
            "CreateApproval",
            request,
            self.destroying
        )
    }

    async fn get_approval(&self, request: v1::GetApprovalRequest) -> Result<v1::Approval, Called> {
        call!(self, get_approval, "GetApproval", request)
    }

    async fn list_approvals(
        &self,
        request: v1::ListApprovalsRequest,
    ) -> Result<v1::ListApprovalsResponse, Called> {
        call!(self, list_approvals, "ListApprovals", request)
    }

    async fn send_message(
        &self,
        request: v1::SendMessageRequest,
    ) -> Result<v1::SendMessageResponse, Called> {
        call!(self, send_message, "SendMessage", request)
    }

    async fn close_session(
        &self,
        request: v1::CloseSessionRequest,
    ) -> Result<v1::CloseSessionResponse, Called> {
        call!(self, close_session, "CloseSession", request)
    }

    async fn stop_session(
        &self,
        request: v1::StopSessionRequest,
    ) -> Result<v1::StopSessionResponse, Called> {
        call!(self, stop_session, "StopSession", request)
    }

    async fn answer_approval(
        &self,
        request: v1::AnswerApprovalRequest,
    ) -> Result<v1::AnswerApprovalResponse, Called> {
        call!(self, answer_approval, "AnswerApproval", request)
    }

    async fn wait_approval(
        &self,
        request: v1::WaitApprovalRequest,
        until: daemon_ports::Until,
    ) -> Result<v1::Approval, Called> {
        // The caller's own deadline (the ask's recorded expiry and a
        // margin), never a read's: an ask waits as long as the user takes
        // within its time, and a retry ends when the first call would have.
        call!(
            self,
            wait_approval,
            "WaitApproval",
            request,
            remaining(until)
        )
    }

    async fn create_run(&self, request: v1::CreateRunRequest) -> Result<v1::Run, Called> {
        // A run is planned (its dependencies pulled, when `sync.on_run`
        // asks), enqueued and placed before it is answered: a destroy's
        // deadline.
        call!(self, create_run, "CreateRun", request, self.destroying)
    }

    async fn get_run(&self, request: v1::GetRunRequest) -> Result<v1::Run, Called> {
        call!(self, get_run, "GetRun", request)
    }

    async fn get_tree_state(
        &self,
        request: v1::GetTreeStateRequest,
    ) -> Result<v1::TreeState, Called> {
        call!(self, get_tree_state, "GetTreeState", request)
    }

    async fn watch_run(&self, request: v1::WatchRunRequest) -> Result<Box<dyn RunEvents>, Called> {
        // The stream is answered within the read's deadline; its events
        // come as the run goes, unbounded (a turn has its own deadline).
        let streaming = call!(self, watch_run, "WatchRun", request)?;
        Ok(Box::new(Watching(streaming)))
    }

    async fn redeliver_context(
        &self,
        request: v1::RedeliverContextRequest,
    ) -> Result<v1::RedeliveredContext, Called> {
        call!(self, redeliver_context, "RedeliverContext", request)
    }

    async fn deliver_hook_context(
        &self,
        request: v1::DeliverHookContextRequest,
    ) -> Result<v1::HookContext, Called> {
        call!(self, deliver_hook_context, "DeliverHookContext", request)
    }

    async fn acknowledge_hook_delivery(
        &self,
        request: v1::AcknowledgeHookDeliveryRequest,
    ) -> Result<v1::HookDeliveryAcknowledged, Called> {
        call!(
            self,
            acknowledge_hook_delivery,
            "AcknowledgeHookDelivery",
            request
        )
    }

    async fn watch_library(
        &self,
        request: v1::WatchLibraryRequest,
    ) -> Result<Box<dyn LibraryChanges>, Called> {
        // Answered within the read's deadline; its changes come as the
        // library's trees are changed, unbounded.
        let streaming = call!(self, watch_library, "WatchLibrary", request)?;
        Ok(Box::new(WatchingLibrary(streaming)))
    }

    async fn watch_session(
        &self,
        request: v1::WatchSessionRequest,
    ) -> Result<Box<dyn SessionSignals>, Called> {
        // The stream is answered within the read's deadline; its signals
        // come for as long as the watch is held, unbounded.
        let streaming = call!(self, watch_session, "WatchSession", request)?;
        Ok(Box::new(Signals(streaming)))
    }

    async fn watch_approvals(
        &self,
        request: v1::WatchApprovalsRequest,
    ) -> Result<Box<dyn daemon_ports::ApprovalSnapshots>, Called> {
        // Answered within the read's deadline; its lists come for as long as
        // the watch is held, unbounded.
        let streaming = call!(self, watch_approvals, "WatchApprovals", request)?;
        Ok(Box::new(ApprovalsWatching(streaming)))
    }

    async fn watch_top(
        &self,
        request: v1::WatchTopRequest,
    ) -> Result<Box<dyn daemon_ports::TopEvents>, Called> {
        // Answered within the read's deadline; its events come for as long
        // as the watch is held, unbounded.
        let streaming = call!(self, watch_top, "WatchTop", request)?;
        Ok(Box::new(TopWatching(streaming)))
    }

    async fn handle(&self, book: CommandBook) -> Result<bool, Called> {
        use angzarr_proto_transport_distributed::v1::command_result::Answer;
        let result: angzarr_proto_transport_distributed::v1::CommandResult =
            call!(self, coordinator, handle, "Handle", book, self.within)?;
        match result.answer {
            Some(Answer::Accepted(accepted)) => {
                Ok(accepted.delivery != DeliveryOutcome::Duplicate as i32)
            }
            Some(Answer::Refused(refusal)) => Err(refused(refusal)),
            None => Err(Called::Failed {
                code: Infrastructure::Failed.status(),
                detail: "the listener gave no answer".to_string(),
            }),
        }
    }

    async fn record(&self, book: ReferenceBook) -> Result<bool, Called> {
        let accepted: angzarr_proto_transport_distributed::v1::Accepted =
            call!(self, coordinator, record, "Record", book, self.within)?;
        Ok(accepted.delivery != DeliveryOutcome::Duplicate as i32)
    }

    async fn create_hand_off(
        &self,
        request: v1::CreateHandOffRequest,
    ) -> Result<v1::HandOff, Called> {
        // A hand-off plans the child in the daemon, which may ask its
        // companions: a destroy's deadline.
        call!(
            self,
            create_hand_off,
            "CreateHandOff",
            request,
            self.destroying
        )
    }

    async fn handle_sync(
        &self,
        book: CommandBook,
        projectors: Vec<String>,
    ) -> Result<Synced, Called> {
        let request = HandleSyncRequest {
            command: Some(book),
            projectors,
        };
        use angzarr_proto_transport_distributed::v1::command_sync_result::Answer;
        let result: angzarr_proto_transport_distributed::v1::CommandSyncResult = call!(
            self,
            coordinator,
            handle_sync,
            "HandleSync",
            request,
            self.within
        )?;
        match result.answer {
            Some(Answer::Accepted(accepted)) => Ok(Synced {
                applied: accepted.delivery != DeliveryOutcome::Duplicate as i32,
                projections: accepted.projections,
            }),
            Some(Answer::Refused(refusal)) => Err(refused(refusal)),
            None => Err(Called::Failed {
                code: Infrastructure::Failed.status(),
                detail: "the listener gave no answer".to_string(),
            }),
        }
    }

    async fn delete_session(
        &self,
        request: v1::DeleteSessionRequest,
    ) -> Result<v1::DeleteSessionResponse, Called> {
        call!(
            self,
            delete_session,
            "DeleteSession",
            request,
            self.destroying
        )
    }

    async fn get_site_status(
        &self,
        request: v1::GetSiteStatusRequest,
    ) -> Result<v1::GetSiteStatusResponse, Called> {
        call!(self, get_site_status, "GetSiteStatus", request)
    }

    async fn export_seal_key(
        &self,
        request: v1::ExportSealKeyRequest,
    ) -> Result<v1::ExportSealKeyResponse, Called> {
        call!(
            self,
            export_seal_key,
            "ExportSealKey",
            request,
            self.destroying
        )
    }

    async fn import_seal_key(
        &self,
        request: v1::ImportSealKeyRequest,
    ) -> Result<v1::ImportSealKeyResponse, Called> {
        call!(
            self,
            import_seal_key,
            "ImportSealKey",
            request,
            self.destroying
        )
    }

    async fn replace_seal_key(
        &self,
        request: v1::ReplaceSealKeyRequest,
    ) -> Result<v1::ReplaceSealKeyResponse, Called> {
        call!(
            self,
            replace_seal_key,
            "ReplaceSealKey",
            request,
            self.destroying
        )
    }

    async fn sweep_sessions(
        &self,
        request: v1::SweepSessionsRequest,
    ) -> Result<v1::SweepSessionsResponse, Called> {
        call!(
            self,
            sweep_sessions,
            "SweepSessions",
            request,
            self.destroying
        )
    }

    // The library's reads (step 10a U2, D12), from the one table. A read
    // observes its trees and may run companions in the daemon: an
    // assembly's deadline.
    daemon_proto::library_reads!(library_read_calls);

    // The library's writes (step 10b U3, D12), from their one table, under
    // the destroys' deadline: a write observes its trees, and its intent,
    // operation and record are the daemon's to finish.
    daemon_proto::library_writes!(library_write_calls);

    // The `container` verbs' unary calls, under the same deadline: a check
    // probes the runtime and a build is the runtime's.
    daemon_proto::container_calls!(library_write_calls);

    async fn build_container_image(
        &self,
        request: v1::BuildContainerImageRequest,
    ) -> Result<Box<dyn daemon_ports::EventStream<v1::ImageBuildEvent>>, Called> {
        // Answered once the build has begun; its output comes as it goes,
        // under no deadline of ours (an image build has its own).
        let streaming = call!(self, build_container_image, "BuildContainerImage", request)?;
        Ok(Box::new(Streaming {
            inner: streaming,
            rpc: "BuildContainerImage",
        }))
    }

    async fn prune_container_images(
        &self,
        request: v1::PruneContainerImagesRequest,
    ) -> Result<Box<dyn daemon_ports::EventStream<v1::ImagePruneEvent>>, Called> {
        let streaming = call!(
            self,
            prune_container_images,
            "PruneContainerImages",
            request
        )?;
        Ok(Box::new(Streaming {
            inner: streaming,
            rpc: "PruneContainerImages",
        }))
    }
}

/// A server stream of `T` as the client reads it: a status that ends it
/// early (the daemon gone) is what it came to.
struct Streaming<W, T> {
    inner: daemon_proto::LiftedStream<W, T>,
    rpc: &'static str,
}

impl<W, T> daemon_ports::EventStream<T> for Streaming<W, T>
where
    W: Send + prost::Message + Default + daemon_proto::Lifts<V1 = T> + 'static,
    T: Send + 'static,
{
    fn next(&mut self) -> daemon_ports::NextOf<'_, T> {
        Box::pin(async move {
            match self.inner.message().await {
                Ok(Some(event)) => Some(Ok(event)),
                Ok(None) => None,
                Err(status) => Some(Err(came_to(self.rpc, &status))),
            }
        })
    }
}

/// [`DaemonClient`]'s library writes, from `daemon_proto::library_writes!`.
macro_rules! library_write_calls {
    ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
        $(
            async fn $method(&self, request: v1::$request) -> Result<v1::$response, Called> {
                let within = self.destroying;
                let mut client = self.client().await?;
                let request = self.asked(request)?;
                match tokio::time::timeout(within, client.$method(request)).await {
                    Ok(Ok(response)) => {
                        self.heard(response.metadata());
                        Ok(response.into_inner())
                    }
                    Ok(Err(status)) => {
                        self.heard(status.metadata());
                        Err(came_to(stringify!($rpc), &status))
                    }
                    Err(_) => Err(Called::Unanswered {
                        detail: format!("no answer within {within:?}"),
                    }),
                }
            }
        )*
    };
}
use library_write_calls;

/// [`DaemonClient`]'s library reads, from `daemon_proto::library_reads!`.
macro_rules! library_read_calls {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            async fn $method(
                &self,
                request: v1::$request,
            ) -> Result<daemon_ports::Read<v1::$response>, Called> {
                let within = self.destroying;
                let mut client = self.client().await?;
                let request = self.asked(request)?;
                match tokio::time::timeout(within, client.$method(request)).await {
                    Ok(Ok(response)) => {
                        self.heard(response.metadata());
                        let notices = notices_in(response.metadata());
                        Ok(daemon_ports::Read {
                            answer: response.into_inner(),
                            notices,
                        })
                    }
                    Ok(Err(status)) => {
                        self.heard(status.metadata());
                        Err(came_to(stringify!($rpc), &status))
                    }
                    Err(_) => Err(Called::Unanswered {
                        detail: format!("no answer within {within:?}"),
                    }),
                }
            }
        )*
    };
}
use library_read_calls;

/// A run's events as `WatchRun` streams them: a status that ends the
/// stream early (the daemon gone) is what it came to.
struct Watching(daemon_proto::LiftedStream<daemon_proto::v2::WatchRunResponse, v1::RunEvent>);

impl RunEvents for Watching {
    fn next(&mut self) -> daemon_ports::NextEvent<'_> {
        Box::pin(async move {
            match self.0.message().await {
                Ok(Some(event)) => Some(Ok(event)),
                Ok(None) => None,
                Err(status) => Some(Err(came_to("WatchRun", &status))),
            }
        })
    }
}

/// A library's changes as `WatchLibrary` streams them: a status that ends
/// the stream early (the daemon gone) is what it came to.
struct WatchingLibrary(
    daemon_proto::LiftedStream<daemon_proto::v2::WatchLibraryResponse, v1::LibraryChange>,
);

impl LibraryChanges for WatchingLibrary {
    fn next(&mut self) -> daemon_ports::NextChange<'_> {
        Box::pin(async move {
            match self.0.message().await {
                Ok(Some(change)) => Some(Ok(change)),
                Ok(None) => None,
                Err(status) => Some(Err(came_to("WatchLibrary", &status))),
            }
        })
    }
}

/// A watched session's signals as `WatchSession` streams them: a status
/// that ends the stream (the daemon gone) is what it came to.
struct Signals(
    daemon_proto::LiftedStream<daemon_proto::v2::WatchSessionResponse, v1::SessionSignal>,
);

impl SessionSignals for Signals {
    fn next(&mut self) -> daemon_ports::NextSignal<'_> {
        Box::pin(async move {
            match self.0.message().await {
                Ok(Some(signal)) => Some(Ok(signal)),
                Ok(None) => None,
                Err(status) => Some(Err(came_to("WatchSession", &status))),
            }
        })
    }
}

/// A project's asks as `WatchApprovals` streams them: a status that ends
/// the stream (the daemon gone) is what it came to.
struct ApprovalsWatching(
    daemon_proto::LiftedStream<daemon_proto::v2::WatchApprovalsResponse, v1::ListApprovalsResponse>,
);

impl daemon_ports::ApprovalSnapshots for ApprovalsWatching {
    fn next(&mut self) -> daemon_ports::NextApprovals<'_> {
        Box::pin(async move {
            match self.0.message().await {
                Ok(Some(listing)) => Some(Ok(listing)),
                Ok(None) => None,
                Err(status) => Some(Err(came_to("WatchApprovals", &status))),
            }
        })
    }
}

/// A `ctxloom deck` watch's events as `WatchTop` streams them: a status that
/// ends the stream (the daemon gone) is what it came to.
struct TopWatching(daemon_proto::LiftedStream<daemon_proto::v2::WatchTopResponse, v1::TopEvent>);

impl daemon_ports::TopEvents for TopWatching {
    fn next(&mut self) -> daemon_ports::NextTopEvent<'_> {
        Box::pin(async move {
            match self.0.message().await {
                Ok(Some(event)) => Some(Ok(event)),
                Ok(None) => None,
                Err(status) => Some(Err(came_to("WatchTop", &status))),
            }
        })
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
