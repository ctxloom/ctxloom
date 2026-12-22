# Writing a client of the ctxloom daemon

This is for a program other than the `ctxloom` CLI (an editor extension, for
one) that wants what `ctxloom deck` has: sessions, asks, messages. It speaks
gRPC to the user's daemon. Every statement below is read from the repository's
protos and code; what could not be checked is marked **unverified**.

The daemon is one per OS user, serves on `127.0.0.1` over TLS, and trusts one
principal: the user. A client that can read the user's files can do what the
user can. It runs on the daemon's machine; a client in a VM or container is
not covered here.

Which home and root a client names, and which session variables it scrubs: see
[relocated-homes.md](relocated-homes.md).

## 1. Find the daemon

Either run

```
ctxloom daemon ensure --format json
```

which starts a daemon if none serves (detached, as any command's reach does;
refused inside a session, see "Inside a session" below)
and prints one document, the answer under `value` (see
[the output contract](#output-contract) below):

```json
{
  "tidemark": 1,
  "source": "ctxloom",
  "type": "ctxloom.cli.v1.DaemonEnsured",
  "value": {
    "endpoint": "https://127.0.0.1:41233",
    "pid": 4242,
    "version": "v0.1.0-abc1234",
    "home": "/home/me/.ctxloom",
    "discovery_file": "/home/me/.ctxloom/daemon/daemon.discovery"
  },
  "notes": [],
  "error": null
}
```

(text form: `serving at <endpoint> (pid N), ctxloom <version>` and the file's
path). It never prints the bearer. It exits 32 if no daemon could be started,
48 if another ctxloom home's daemon serves or the daemon is busy with
an older version (exit codes: CLAUDE.md, "The command line"). Or read the
discovery file yourself.

**The discovery file** is `daemon.discovery`, beside the single-instance lock in
`<account home>/.ctxloom/daemon/` (0600, in a 0700 directory). The account's
home is the system's (the account database's), never `$HOME` and never
`CTXLOOM_DATA_DIR`: there is one daemon per OS user, so the file is found there
whichever ctxloom home the daemon serves (the served home is `extra.home`). `ctxloom
daemon ensure` names the exact path. It is one JSON object, a `local-record` of
rust-support's local transport (written atomically):

| field | meaning |
|---|---|
| `format` | 1. Any other value is not a record this client reads |
| `pid` | the daemon's process id; not a liveness proof |
| `endpoint` | `https://127.0.0.1:<port>`, TLS only |
| `cert` | the daemon's public certificate, DER, base64 |
| `bearer` | the user bearer, 64 lowercase hex |
| `extra.stamp` | the daemon's full version stamp |
| `extra.home` | the ctxloom home it serves |

A daemon of an earlier ctxloom wrote the file as one `ctxloom.v1.Discovery` in
protobuf binary encoding (`proto/ctxloom/daemon/discovery/v1/discovery.proto`; `format` 1, the
same facts as fields 2 to 8). A ctxloom client still reads that file, so a
daemon already running when its client is upgraded is found; a daemon written
by this release is not readable as protobuf.

A new certificate and bearer are minted at every daemon start, so re-read the
file when a call is refused or the connection fails. A file that is missing,
unreadable, or older than a format you read means no daemon; run `ctxloom daemon ensure`.
Never log, copy elsewhere or display the bearer.

**Liveness** is the standard `grpc.health.v1.Health/Check` (service name `""`)
answering SERVING; it needs no bearer (the daemon's listener answers the standard
health probe, `Check` and `Watch`, to a caller with none; every other call without
the user bearer is refused UNAUTHENTICATED). The pid and a present file prove nothing.
SERVING means the daemon's loop is making progress.

**Readiness** is the same check for the service name `ctxloom.v1.Ctxloom`. A
daemon that registers no readiness service answers NOT_FOUND for it, which with
liveness SERVING is ready: such a daemon is ready once it is bound. A readiness
service that answers NOT_SERVING is a daemon that is alive and either warming
or leaving: readiness is SERVING only once every probe in `Daemon.readiness`
(a `ReadinessProbe`: `service`, `outcome` PENDING, PASSED or FAILED, `why`, a coded
`Notice` set only for FAILED)
has passed, and it goes NOT_SERVING again the moment a drain starts. To tell
the two apart read `Daemon.phase` on `GetDaemon`, the status RPC: `PHASE_STARTING`
(bound and advertised, start-up not finished), `PHASE_SERVING`, `PHASE_DRAINING`
(asked to drain: no new call is taken, what it hosts is handed over) or
`PHASE_STOPPING` (asked to stop, or its loop has ended). A client that finds
`PHASE_DRAINING` calls the daemon, and is refused `ctxloom.v1.DaemonDraining`;
it does not wait for readiness that will not come.

**Waiting.** A client waits for a ready daemon before it calls, looking again
after a delay that starts at a six-thousandth of the most it waits, doubles, and
stops at a hundred-and-fiftieth of it, and says on stderr what it waits for after
a three-hundredth of it. The most it waits, in all, is set by the environment
variable `CTXLOOM_DAEMON_WAIT`, in whole seconds above zero; unset or empty, it
is five minutes (300), which makes the delays 50 ms to 2 s and the word on
stderr after 1 s. Any other value is refused by name. A hook never waits that
long: it waits its own bound or `CTXLOOM_DAEMON_WAIT`, whichever is less, and
holds its facts instead. Giving up is exit 32, naming the last state seen (not
started, warming or stalled).

**Admission is by compatibility, not by build** (the Captain, 2026-12-15, which
supersedes OD-61/OD-62, "one version runs at a time", for admission). A client
uses a serving daemon of another build when the daemon accepts the packages the
client offers (section 3), and is refused, naming the package, when it does not.
This holds for every kind of client:

- **A command** asks the daemon (`GetDaemon`) what it hosts and accepts. A
  daemon that hosts nothing is stopped and replaced by the command's own build,
  whether or not it would have accepted the offer, so the installed build takes
  over a daemon nothing depends on. A daemon that hosts live runs is never
  stopped for its build: it is used as it is when it accepts the offer, and
  refused, `daemon-api-client-version-skew` (exit 48, naming the package and
  what the daemon accepts), when it does not. Known cost: build stamps have no
  order that decides this, so an older client that meets an idle newer daemon
  replaces it, as a newer one replaces an older.
- **A terminal session's frontend** keeps its offer on every reconnect. A daemon
  of another build that accepts it is followed as before. One that does not is
  said loudly, at once on the terminal and again as the command ends
  (`library-application-notice-follow-refused`, naming the refusal), and the
  frontend tries again until a daemon that accepts it serves; it never stops
  following in silence. A new daemon that does not know the run yet (a "not
  found" answer to the run's watch or the project's asks) is asked again at the
  same backoff, for a bounded while (30 answers in a row); one that never comes
  to know it is said (`library-application-notice-follow-not-found`) and the
  watch ends.
- **A hosted runner** offers its packages (the runner family, the daemon API and
  the runs and sessions it writes) on every call of the runner protocol, and
  the daemon judges them at the runner service as it does the daemon API's. A
  refused runner logs the refusal and ends. A runner does not redial a daemon of
  another build: it has no state to re-attach with, so its run is re-hosted as a
  new incarnation by the daemon that serves.

**Inside a session.** A client run with `CTXLOOM_SESSION` set (a session's child,
hook or MCP server) is connect-only: it never starts a daemon and never stops or
replaces one for its version, so it cannot race an install or a daemon swap. With
no daemon serving it is refused with `ctxloom-compose-child-daemon-unreachable`
(exit 48); a daemon that does not accept what it offers is refused with
`daemon-api-client-version-skew` (exit 48). A hook that finds no daemon holds its
facts as it does when a start fails. `daemon ensure`, `start` and `resolve` are
refused with `ctxloom-compose-child-daemon-start-refused` (exit 48). The owner's
terminal, with no `CTXLOOM_SESSION`, starts and replaces the daemon as above.

## 2. Connect

- Transport: gRPC over HTTP/2 with TLS to the `endpoint`.
- Trust: pin the discovery file's `certificate` as the **sole** root. No system
  roots, no plaintext fallback. The server name is the endpoint's host
  (`127.0.0.1`); the certificate carries it as an IP subject alternative name.
  The CLI's own client does exactly this (`daemon-client`'s `channel`).
- Credential: every call presents `authorization: Bearer <bearer>` as gRPC
  metadata. A missing or wrong bearer, a run's token, or another scheme is a
  bare UNAUTHENTICATED that says nothing of why. The health service is the one
  exception.
- Deadlines: the CLI bounds reads by a deadline; streams (below) are unbounded.

## 3. The daemon service (`ctxloom.v1` and `ctxloom.v2`)

The daemon serves the API as TWO packages side by side (owner ruling
2026-12-05): `ctxloom.v1`'s `Ctxloom` (`proto/ctxloom/v1/daemon.proto`, frozen,
kept for clients that offer it, the editor's) and `ctxloom.v2`'s
`CtxloomService` (`proto/ctxloom/v2/daemon.proto`): the same methods and
messages, field for field, with each enum value prefixed by its enum's name
(`STATE_LIVE`, JSON and text alike), the service named `CtxloomService`
(path `/ctxloom.v2.CtxloomService/<Method>`), and every method answering a
response message of its own (a `Get` holds its resource as its one field 1).
A call is judged by the package its `ctxloom-api` header offers: the daemon
accepts `ctxloom` from v1 (floor) to v2 (current), serves the first to a
client that offers it and the second to one that offers it, and echoes which.
A server that accepts v2 alone refuses an offer of v1 as
`ClientRevisionUnliftable`, naming what it accepts. This repo's own clients
offer `ctxloom.v2` and speak it, but for the lifecycle calls (`GetDaemon`,
`StopDaemon`), which speak and offer `ctxloom.v1`, so a newer client can still
ask an older daemon to stop. A refusal is the same typed message in both, its
type URL naming the package of the call (a refusal of the judge itself, before
the call is routed, names `ctxloom.v1`).

### The service (`ctxloom.v1`, `proto/ctxloom/v1/daemon.proto`)

### The packages a client offers: the `ctxloom-api` header and the `Caller`

The daemon judges **every** RPC of the `Ctxloom` service, and every call to
its command coordinator, by the proto packages the call **offers** in its
`ctxloom-api` request header, never by a build stamp and never by the body. It
follows HTTP proactive content negotiation (RFC 9110, section 12) and ALPN: the
client states what it can send, the server picks what it serves and says what
it picked.

```
ctxloom-api = package *( OWS "," OWS package )      ; ASCII metadata, not -bin
package     = family ".v" 1*DIGIT                   ; ctxloom.v1, ctxloom.sessions.v1
family      = "ctxloom" *( "." 1*( lower / DIGIT / "_" ) )
```

- **Request: the offer.** One package per family at most (a family named twice
  does not read); order carries no meaning; a value repeated across header
  lines joins with "," (RFC 9110, section 5.3). **Every kind of client** (`CLI`,
  `MCP`, `HOOK`, `EDITOR`) offers the package of every family it sends
  (`ctxloom.v1`, `ctxloom.sessions.v1`, ...). An editor, released apart from
  ctxloom, offers `ctxloom.v1` alone and sends `client.kind = EDITOR` in its
  `Caller`. It names no ctxloom program: its `program` and `program_dir` are
  ignored, and a launch it asks for runs the daemon's own program.
- **Answer: the agreement.** The daemon publishes `Daemon.accepts` (field 19):
  one range per family. A call is served when every package it offers lies in
  its family's range and the `ctxloom` family is among them; two builds of one
  tree with different stamps are both served. The answer echoes the packages
  agreed, in the daemon's family order, in its own `ctxloom-api` header.
- **Refusal: FAILED_PRECONDITION, naming what the daemon accepts.** A refusal
  echoes nothing; its details carry `accepts`, the ranges, as the 406 of HTTP
  carries what is acceptable.
  - A package newer than the family's current: `ctxloom.v1.ClientRevisionNewer`
    (the CLI shows `daemon-api-contract-client-revision-newer`). A family the
    daemon does not know is refused alike, `current` 0.
  - A package below the family's floor, or an offer with no `ctxloom.v1`:
    `ctxloom.v1.ClientRevisionUnliftable`
    (`daemon-api-contract-client-revision-unliftable`).
  - No offer: no header, a blank one, or one that does not read:
    `ctxloom.v1.ClientRevisionUnoffered`, with `offered` the text as sent
    (`daemon-api-contract-client-revision-unoffered`). A call is never served
    on a guess.
- The bearer gate answers first: a caller that is not the user is a bare
  UNAUTHENTICATED and learns nothing of the API. `grpc.health.v1` is never
  judged.
- A breaking change to a family is a new package (`ctxloom.sessions.v2`),
  never a revision number; an additive change stays in the package. Until a
  family has a second package its floor is its current.
- The lifecycle calls, `GetDaemon` and `StopDaemon`, offer the `ctxloom`
  family alone (a client-side rule; the daemon has no exception for them), so
  a client of a newer revision can still ask an older daemon what it accepts
  and, when it is idle, to stop (OD-3). A command also judges that offer, in
  full, against the `accepts` this answers, before it commits to a daemon of
  another build (section 1, "Admission is by compatibility").

So an editor:

1. Send `ctxloom-api: ctxloom.v1` with every call, and call `GetDaemon`
   (request `name: "daemon"`). Read `Daemon.accepts` (and `Daemon.version`,
   also `Discovery.stamp`, for display).
2. Put `client = {kind: EDITOR}` in every later request's `Caller`.

`Caller` (`proto/ctxloom/v1/needs.proto`): `cwd` (the client's directory; the
daemon resolves the project and checkout from it, empty means the project's
registered root), `env` (the client's whole environment, optional), `globals`,
`presentable`, and `client` (**required**): `kind` (`CLI`, `MCP`, `HOOK` or
`EDITOR`), `program`, `program_dir` and `version` (the build stamp, for
reports and the CLI's hand-over; it decides nothing).

**Callerless RPCs** (they take no `Caller`; the offer is judged all the same):
`GetDaemon`, `StopDaemon`, `GetProject`, `GetSession`, `ListSessions`,
`SearchSessions`, `GetTranscript`, `WatchSession`, `WatchTop`,
`GetRun`, `WatchRun`, `CreateApproval`, `GetApproval`,
`ListApprovals`, `WatchApprovals`, `WaitApproval`, `GetTrust`, `ListTrusts`, `ListHomeWrites`, `UpdateHomeWrite` (the list is
`CALLERLESS_RPCS` in `workspace.test.rs`, which fails any other RPC that lacks
`caller = 98`). Everything else (the library, dependency, remote, container,
config, run, init and setup RPCs, `ListWorktrees` among them) needs the
`Caller`.

A daemon that is draining refuses new calls with `ctxloom.v1.DaemonDraining`
except `GetDaemon`, `StopDaemon`, the project names, the approvals' calls, the
four session actions of section 4 and the hooks' facts (CLAUDE.md, DRAIN).

### What a watcher needs

- `WatchTop(WatchTopRequest)` is a server stream of `TopEvent`: a `snapshot`,
  then `session_changed`, `session_removed`, `approval_asked`,
  `approval_settled` and `log`. Scope, filters and log options are the
  request's; this is what `ctxloom deck` is built on
  (`proto/ctxloom/v1/daemon.proto`, `WatchTopRequest`). It is pushed, not
  polled; drop the stream to end the watch.
- `ListSessions`, `GetSession`, `SearchSessions`, `GetTranscript`,
  `ListApprovals`, `GetApproval`, `WaitApproval`, `GetRun`/`WatchRun`.
- Names: a session is `projects/{project}/sessions/{session}`, a project
  `projects/{project}`, an ask `projects/{project}/approvals/{ask}`;
  `projects/-` lists across projects.

### Metadata on answers

- `ctxloom-version`: the daemon's build stamp (the version `GetDaemon` reports),
  as text, on every answer of the `Ctxloom` service including refusals.
- `ctxloom-api`: the packages the daemon agreed to serve the call in, the
  offered packages in the daemon's family order (`ctxloom.v1,ctxloom.runs.v1`),
  on every answer the daemon serves, an answer of the use case that refused or
  failed too; a call it refused for its offer carries none. Both headers go to
  the user bearer alone, like the warnings.
- `ctxloom-warning-bin`: the daemon's standing warnings, **on every answer**
  including refusals, one value per warning, each a prost-encoded
  `ctxloom.v1.Notice` (`code`, `args`). Binary metadata (the `-bin` suffix),
  base64 on the wire; your gRPC library decodes it.
- `ctxloom-notice-bin`: notices of a read (a read of a projection that is
  behind carries `daemon-api-as-of`), same encoding. Present only when there is
  one.

`Session.state_change_time` means "stream last changed as folded" on the plain
session reads and "last activity" inside `WatchTop` (CLAUDE.md).

### Refusals and failures

A refusal is a typed message packed in the `google.rpc.Status.details` of the
call's status (the `grpc-status-details-bin` trailer), under the gRPC code its
`(refusal_status)` option declares; the details' type URL names it
(`ctxloom.v1.SessionNotFound`, ...). A failure the daemon can explain is
FAILED_PRECONDITION with a `google.rpc.ErrorInfo` of domain
`ctxloom.dev/diagnostic` whose `reason` is the diagnostic code and `metadata`
its args. A refusal of a command sent through the coordinator (section 4)
carries the same typed message beside an `ErrorInfo` whose `metadata` key
`refusal_type` (angzarr's `REFUSAL_TYPE`) names its type, so its fields (a
delegation limit's counts) reach the client.
The CLI maps these in `daemon-client`'s `called`.

## 4. Writes: four actions are RPCs, the rest of the session domains' are commands

This section is about the sessions, approvals, runs and trust domains. A write
outside them, such as a bundle's or fragment's create, update, move
(`MoveBundle`) or push (`PushBundle`), a dependency's hold or release
(`HoldDependency`, `ReleaseDependency`), a remote's create or update, or a
container image's build, is an ordinary RPC of `Ctxloom` that takes a
`Caller`, and is no command to the coordinator. Their reads
(`CheckDependencies`, `DiscoverRemotes`, `GetAuthStatus`, `CheckContainer`,
`ListContainerTooling`) are RPCs likewise. `proto/ctxloom/v1/daemon.proto`
lists them all.

### The four actions

Four writes a console makes are RPCs of `Ctxloom` (`ctxloom.v1`). Each takes
**resource names** and the user's intent, never a command id, a stream root or
evidence: the daemon sends the domain command through its own core, keyed by
the id the request names, and owns the checks a client used to make. Each
carries `Caller caller = 98`, answers the resource plus whether this call
changed anything, and is served while the daemon drains.

| RPC | Request (besides `caller`) | Answer |
| --- | --- | --- |
| `SendMessage` | `name` (the target session), `text`, `delivery` (`wake`, `steer`, `urgent` or `interrupt`; empty is `wake`), `in_reply_to`, `requester` (the sending session's full name; empty is the user), `request_id` | `SendMessageResponse{message_id, applied}` |
| `CloseSession` | `name`, `requester` | `CloseSessionResponse{session, applied}` |
| `StopSession` | `name` | `StopSessionResponse{session, applied}` |
| `RenewLease` | `run` (the run's root, as UUID text), `holder` | `RenewLeaseResponse{}`; a frontend says it is alive: the daemon keeps it in memory and records nothing |
| `AnswerApproval` | `name` (the ask's full name), `option`, `message` (a deny's text), `request_id` | `AnswerApprovalResponse{approval, applied}` |

- **Idempotency.** `request_id` is the message's id (`SendMessage`) or the
  answer's id (`AnswerApproval`): the same id sent again is one message or one
  answer, and the answer says `applied: false`. Empty, the daemon mints one
  (and `SendMessage` answers it as `message_id`); to retry safely, send the id
  you minted. A close is keyed by its session and a stop by the run it stops,
  so repeating either applies nothing (`applied: false`); no id is needed.
- **What the daemon owns.** Which deliveries the target takes, decided by
  the target's own record and not by a read back (a hosted child takes what its
  engine does; a primary takes a wake alone, and only while it names an
  engine; a steer, urgent or interrupt is its owner's or the user's alone), and
  the refusals of a closed session and of a session it hosts no run of.
- **Refusals** are typed (section 3): `ctxloom.v1.NameInvalid` (a name of no
  shape; a delivery that is no word is `reason: "delivery"`),
  `SessionNotFound`, `ctxloom.sessions.v1.SessionIsClosed` and `NotOwner`,
  `ctxloom.sessions.v1.SessionNotWakeable` (a delivery to a terminal session that
  names no engine), `DeliveryUnsupported` (the target's engine takes no wake, so a delivery
  has nothing to be lowered to: any other is delivered as the nearest less urgent kind it takes), `PrimaryIsNotHosted` (a stop of a terminal session: its
  own `ctxloom run` holds its engine) and `SessionRunIsEnded` (a stop of a
  session whose run has ended), and for an answer
  `ctxloom.approvals.v1.ApprovalUnknown`, `ApprovalIsSettled`,
  `OptionNotOffered` and `MessageNotRelayed`.
- **What stays the client's.** Reading first: `GetSession` (to show the
  children a close takes with it and ask the user to confirm; the cascade is
  the daemon's), `GetApproval`/`ListApprovals`. Naming a session by its harp
  alone is the client's shorthand for its project's name.

### Every other write: angzarr's coordinator

The other session writes (`clear`, `keep`, rename, `restart`, a launch's
`LaunchChild`) and the trust commands are not `Ctxloom` RPCs. They are commands
sent to
the coordinator the daemon serves **on the same listener** (same TLS, same
bearer): `io.angzarr.transport.distributed.v1.CommandHandlerCoordinatorService`
with `Handle(CommandBook)` and `HandleSync(HandleSyncRequest)`. The messages
are angzarr's (`io/angzarr/v1/types.proto`, in the `angzarr-project` repository
at the commit `Cargo.lock` names) and the domain messages are this repository's
(`proto/ctxloom/sessions/v1`, `approvals/v1`, `runs/v1`, `trust/v1`).

`CommandBook` is `{cover: Cover{domain, root: UUID{value: 16 bytes}, edition},
page: CommandPage{command: Command{payload: google.protobuf.Any}, command_id:
UUID}}`. `HandleSync` takes `{command: CommandBook, projectors: [names]}` and
answers after the named projectors folded the command's events; the answer's
`projections` hold each projector's view of the stream (an `Any`; unpack to the
`ctxloom.v1` message), and `delivery` says APPLIED or DUPLICATE. `Handle` returns
without waiting for any projector. (Message layouts above are read from
the angzarr protos; the CLI's use is `daemon-client`'s `handle` and
`handle_sync`.)

**The pieces of a book:**

- `Cover.domain`: `sessions` for a session's commands, `approvals` for an
  ask's (`sessions::SESSION_DOMAIN`, `approvals::APPROVALS_DOMAIN`).
- `Cover.root`: the stream's 16 bytes. A session's is the UUIDv5 of its
  resource name (`projects/{project}/sessions/{session}`) in namespace
  `1473f25e-0851-4e01-8741-81055551414f` (`sessions::NAMESPACE`; it never
  changes). An ask's is the `Approval.uid` the daemon answers (the UUIDv5 of
  the asking session's id and the ask's key; read it rather than derive it).
  A project's names are segments of harps (words); a client takes names from
  the daemon's answers, not from its own grammar.
- `command_id`: the UUIDv5 of the key text in the namespace
  UUIDv5(URL namespace, `"ctxloom:command"`)
  (`sessions::command_id`). The key is the caller's: for example
  `clear:<id>` for a clear; the **same key sent again is a DUPLICATE**
  (the answer says so and nothing is recorded twice). Mint one key per user
  action and resend it unchanged on a retry.
- `Any.type_url`: `type.googleapis.com/<package>.<Message>`
  (**unverified** spelling of the prefix; the CLI builds it with angzarr's
  `Any::from_msg`).
- `requester` (on a session command): `SessionRef{project_id, session}` of the
  sending session, **absent for the user**. A client acting as the user leaves it
  unset.

**Projector names** for `HandleSync`: `session-index` (answers `ctxloom.v1.Session`),
`pending-approvals` (answers `ctxloom.v1.Approval`). If no projection comes back,
re-read with `GetSession` / `GetApproval`.

The user's commands the daemon's gate admits are the session domain's commands
and facts, the approvals' `AnswerApproval`, the runs' `RequestStop` and the trust
commands (`user_allowlist`; CLAUDE.md, "ONE PRINCIPAL").

## 5. Worked examples

Both are what `ctxloom session answer` and `ctxloom session send` do
(`daemon-api-client`'s `answer_approval` and `Caller::message`, now one RPC
each). The shapes below are from the protos and the daemon's tests; **a live
exchange was not run for this document**.

### Answer an ask

1. Learn the ask from `WatchTop` (`approval_asked`) or `ListApprovals`: an
   `Approval` with `name`, `state`, `options[].id` (for claude: `allow-once`,
   `allow-session`, `allow-always`, `deny`).
2. Pick an option that is in `options`; only a waiting ask can be answered.
3. `AnswerApproval{name: Approval.name, option, message, request_id: <a fresh
   id>, caller}`. The answer's `approval` is the ask after it, and `applied`
   says whether this call answered it. A settled ask, or an option it does not
   offer, is refused by the approvals domain (section 4).

`allow-always` is one call like any other option: ctxloom writes no rule. The
engine is told to keep it (claude stores it in the repo's
`.claude/settings.local.json`), so there is no separate rule-writing call.

### Send a message to a session

`SendMessage{name: "projects/<p>/sessions/<s>", text, delivery: "wake", caller,
request_id: <a fresh id>}`. The daemon refuses a closed target, a delivery to a
terminal session that names no engine (`SessionNotWakeable`), a delivery the target's
engine cannot take (`DeliveryUnsupported`) and a steer, urgent or interrupt
from a session that does not own the target (`NotOwner`; the user, with no
`requester`, may send them to any session). The answer carries `message_id`
(your `request_id`) and `applied`.

`CloseSession` and `StopSession` are the same shape: the session's full name
and the `caller`.

## 6. What is not here

- Behaviour in a VM or container, and any way to reach the daemon from another
  machine: not designed.
- A conformance run against a live daemon: not done for this document.

## Output contract

The whole contract, with the catalogue of types, is [cli-output.md](cli-output.md); this is its summary.

Under `--format json` (the default when stdout is not a terminal) every
invocation prints ONE document on stdout and nothing on stderr but progress
prose (the waiting word of section 1, for one):

| field      | meaning |
|------------|---------|
| `tidemark` | the version of this shape (an integer; now 1) |
| `source`   | the program, `ctxloom` |
| `type`     | the schema name of `value`: a proto message's full name (`ctxloom.v1.Trust`), or a declared, versioned name for a command's own structure (`ctxloom.cli.v1.Version`); `null` on a failure |
| `value`    | the command's answer; `null` on a failure. A list verb prints its list, `[]` when empty |
| `notes`    | what was noticed on the way, each an OpenTelemetry-severity line (`severity_text`, `severity_number`, `code`, `message`, `ext.args`, `children`); `[]` when none |
| `error`    | `null`, or the line the command ends with, its fix and refusals as `children`; the exit code is `ext.exit` and the process's |

A preview is an answer whose notes hold an `INFO` line coded
`ctxloom-previewed`, with the arg `apply_command`: what was printed is what
that command would apply. A stream (`deck`, `session transcript show`,
`container build` and `prune`) prints one such document a line, `value` one
event, and a failure ends it with a line carrying `error`. A command that owns
stdout for a protocol (`hook`, `mcp serve`), or whose stderr is a log
(`daemon serve`, `daemon supervise`: a spawned daemon's stdout is discarded
and its stderr is `daemon.log`), prints no document: its notes and failure
are one envelope line each on stderr, in any format; every line of `daemon.log` is an envelope. An answer that is also a
failure (a doctor's findings) is ONE document carrying both `value` and
`error`. Help, `completion` and a bare
group's usage are prose on stdout in any format. Under `--format text`
nothing changes: the answer on stdout, notes and errors as words on stderr.
