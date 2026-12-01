# Writing a client of the ctxloom daemon

This is for a program other than the `ctxloom` CLI (an editor extension, for
one) that wants what `ctxloom top` has: sessions, asks, messages. It speaks
gRPC to the user's daemon. Every statement below is read from the repository's
protos and code; what could not be checked is marked **unverified**.

The daemon is one per OS user, serves on `127.0.0.1` over TLS, and trusts one
principal: the user. A client that can read the user's files can do what the
user can. It runs on the daemon's machine; a client in a VM or container is
not covered here.

## 1. Find the daemon

Either run

```
ctxloom daemon ensure --format json
```

which starts a daemon if none serves (detached, as any command's reach does)
and prints

```json
{
  "endpoint": "https://127.0.0.1:41233",
  "pid": 4242,
  "version": "v0.1.0-abc1234",
  "home": "/home/me/.ctxloom",
  "discovery_file": "/home/me/.ctxloom/daemon/daemon.discovery"
}
```

(text form: `serving at <endpoint> (pid N), ctxloom <version>` and the file's
path). It never prints the bearer. It exits 32 if no daemon could be started,
48 if another ctxloom home's daemon serves or the daemon is hung or busy with
an older version (exit codes: CLAUDE.md, "The command line"). Or read the
discovery file yourself.

**The discovery file** is `daemon.discovery`, beside the single-instance lock in
`<account home>/.ctxloom/daemon/` (0600, in a 0700 directory). The account's
home is the system's (the account database's), never `$HOME` and never
`CTXLOOM_HOME`: there is one daemon per OS user, so the file is found there
whichever ctxloom home the daemon serves (the served home is field 8). `ctxloom
daemon ensure` names the exact path. It is one
`ctxloom.v1.Discovery` in protobuf binary encoding
(`proto/ctxloom/v1/discovery.proto`):

| field | name | meaning |
|---|---|---|
| 1 | `format` | 1; any other value: treat the daemon as absent |
| 2 | `pid` | the daemon's process id; not a liveness proof |
| 3 | `endpoint` | `https://127.0.0.1:<port>`, TLS only |
| 4 | `certificate` | the daemon's public certificate, DER |
| 5 | `bearer` | the user bearer, 64 lowercase hex |
| 6 | `started_at` | not written yet |
| 7 | `stamp` | the daemon's full version stamp |
| 8 | `home` | the ctxloom home it serves |

A new certificate and bearer are minted at every daemon start, so re-read the
file when a call is refused or the connection fails. A file that is missing,
unreadable, or of another format means no daemon; run `ctxloom daemon ensure`.
Never log, copy elsewhere or display the bearer.

**Liveness** is the standard `grpc.health.v1.Health/Check` (service name `""`)
answering SERVING; it needs no bearer. The pid and a present file prove nothing.
SERVING means the daemon's loop is making progress.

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

## 3. The `Ctxloom` service (`ctxloom.v1`, `proto/ctxloom/v1/daemon.proto`)

### The version stamp and the `Caller`

The daemon refuses a client whose version stamp is not its own
(`ctxloom.v1.ClientVersionMismatch`, FAILED_PRECONDITION; the CLI shows it as
`daemon-api-contract-client-version`). The check is made for every request whose
message carries a `Caller caller = 98`; a request carrying one with no or a
different `client.version` is refused. So:

1. Call `GetDaemon` (callerless; request `name: "daemon"`). Read `Daemon.version`
   (also `Discovery.stamp`, or `daemon ensure`'s `version`).
2. Put it in every later request's `Caller`.

`Caller` (`proto/ctxloom/v1/needs.proto`): `cwd` (the client's directory; the
daemon resolves the project and checkout from it, empty means the project's
registered root), `env` (the client's whole environment, optional), `globals`,
`presentable`, and `client` (**required**): `kind` (`CLI`, `MCP` or `HOOK`: there
is no editor kind; which a third-party client should send is **unverified**,
the daemon's check reads only `version`), `program`, `program_dir`, and
`version`, the stamp.

**Callerless RPCs** (they take no `Caller`, and no version check): `GetDaemon`,
`StopDaemon`, `GetProject`, `GetSession`, `ListSessions`, `SearchSessions`,
`GetTranscript`, `WatchTranscript`, `WatchSession`, `WatchTop`, `ListWorktrees`,
`ImportSessions`, `GetRun`, `WatchRun`, `CreateApproval`, `GetApproval`,
`ListApprovals`, `WaitApproval`, `GetTrust`, `ListTrusts` (the list is
`CALLERLESS_RPCS` in `workspace.test.rs`, which fails any other RPC that lacks
`caller = 98`). Everything else (the library, config, run, init and setup
RPCs) needs the `Caller`.

A daemon that is draining refuses new calls with `ctxloom.v1.DaemonDraining`
except `GetDaemon`, `StopDaemon`, the project names, the approvals' calls and
the hooks' facts (CLAUDE.md, DRAIN).

### What a watcher needs

- `WatchTop(WatchTopRequest)` is a server stream of `TopEvent`: a `snapshot`,
  then `session_changed`, `session_removed`, `approval_asked`,
  `approval_settled` and `log`. Scope, filters and log options are the
  request's; this is what `ctxloom top` is built on
  (`proto/ctxloom/v1/daemon.proto`, `WatchTopRequest`). It is pushed, not
  polled; drop the stream to end the watch.
- `ListSessions`, `GetSession`, `SearchSessions`, `GetTranscript`,
  `ListApprovals`, `GetApproval`, `WaitApproval`, `GetRun`/`WatchRun`.
- Names: a session is `projects/{project}/sessions/{session}`, a project
  `projects/{project}`, an ask `projects/{project}/approvals/{ask}`;
  `projects/-` lists across projects.

### Metadata on answers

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
carries only an `ErrorInfo` whose `metadata` key `refusal_type` (angzarr's
`REFUSAL_TYPE`) names the refusal's message type, with no fields.
The CLI maps these in `daemon-client`'s `called`.

## 4. Domain commands: angzarr's coordinator

Writes to sessions and asks are not `Ctxloom` RPCs. They are commands sent to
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
  (`sessions::command_id`). The key is the caller's: a message's id, or
  `answer:<id>` for an ask's answer; the **same key sent again is a DUPLICATE**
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

Both are what `ctxloom session approvals answer` and `ctxloom session send` do
(`daemon-api-client`'s `answer_approval` and `Caller::message`). The shapes
below are from that code; **a live exchange was not run for this document**.

### Answer an ask

1. Learn the ask from `WatchTop` (`approval_asked`) or `ListApprovals`: an
   `Approval` with `name`, `uid`, `state`, `options[].id` (for claude:
   `allow-once`, `allow-session`, `allow-always`, `deny`).
2. Pick an option that is in `options`; only a waiting ask can be answered.
3. Send, with `Handle`/`HandleSync`:
   - `cover = {domain: "approvals", root: Approval.uid as 16 bytes}`
   - payload: `ctxloom.approvals.v1.AnswerApproval{ask_id: <last segment of
     Approval.name>, option, message}` (`message` is a deny's text)
   - `command_id` from key `answer:<a fresh id>`
   - `projectors: ["pending-approvals"]`
4. The `pending-approvals` projection is the `Approval` after the answer.
   Refusals: `ApprovalUnknown`, `ApprovalIsSettled`, `OptionNotOffered`,
   `MessageNotRelayed` (named by `refusal_type`).

`allow-always` also writes a permissions rule into the agent's config; the CLI
does that in its own process (`Library::allow_always`), **not** as part of the
command. A client that wants it must ask for it separately; no RPC for it was
verified.

### Send a message to a session

1. `GetSession` the target for its state: it must not be `closed`, and a `wake` to
   a primary session nobody watches is refused.
2. Send:
   - `cover = {domain: "sessions", root: UUIDv5(NAMESPACE, "projects/<p>/sessions/<s>")}`
   - payload: `ctxloom.sessions.v1.SendMessage{message_id, urgency
     (INFORM, WAKE or STEER), text, requester: unset, supported: the urgencies the
     target's engine honours, in_reply_to}`. `supported` is **evidence the
     sender gathers**; with none every urgency is refused
     (`sessions_application::urgencies_of` computes it from the target's
     owner, engine and wakeability; the exact rule for a non-CLI client is
     **unverified**).
   - `command_id` from key = `message_id`
   - `projectors: ["session-index"]`
3. Refusals: `NoSession`, `SessionIsClosed`, `NotOwner` (a steer is the
   owner's alone; the user is always the owner), `UrgencyUnsupported`.

`close`, `clear`, `stop`, rename, keep and the other session commands are the
same shape with their own messages (`proto/ctxloom/sessions/v1/daemon.proto`).

## 6. What is not here

- Which `Client.Kind` a third-party client should send: unverified (above).
- The `supported` evidence for a message from a client that is not the CLI:
  unverified.
- Behaviour in a VM or container, and any way to reach the daemon from another
  machine: not designed.
- A conformance run against a live daemon: not done for this document.
