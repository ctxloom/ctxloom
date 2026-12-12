# Fan-out by addressee: can angzarr's bus (on JetStream) do it?

Sources: angzarr checkout at /home/babbitt/workspace/angzarr/angzarr (HEAD 2c1f8d9; origin/main f49380c only
moves the App-hosted bus code, not angzarr-bus or angzarr-bus-nats); ctxloom snapshot of origin/main (pins angzarr 82f01b8).
Tags: VERIFIED = read in code/docs (crate+symbol or URL); INFERRED = my reasoning.

## Verdict
**No, the bus does not do it, and by design it should not.** In angzarr a bus subscription is a *component*
(a projector or a policy) over *whole aggregates* (domains). It is not an addressee. Routing to a set of target
streams is the job of the domain model: a policy emits N outputs, one root each, and the *list* of roots
has to be in the trigger event. So "the daemon will need a locator service" is right in spirit. The locator,
though, is not a new kind of service: it is an **ordinary event-sourced registry stream** (an aggregate or
process-manager domain keyed by the *tree root*, not by correlation) plus two or three policies. A JetStream-native
version (per-session consumers with editable `filter_subjects`) is technically possible in the broker,
but angzarr's transport port cannot express it, and it would put routing state in the broker, outside the store.

## 1. The bus model
- VERIFIED `angzarr_bus::Scope` (subscription.rs): "Every stream of a set of aggregates ... A stream that appears
  later is in it from its start". `Scope::holds(stream)` compares `stream.aggregate` only. No root or event-type filter.
- VERIFIED `angzarr_bus::Handler`: `Projector { scope, projector }` or `Policy(Q)`, "a policy over its one input
  aggregate". A subscription is a *handler* plus a `Credit` plus positions. A *stream* or *session* is never a subscriber.
- VERIFIED `angzarr_bus::Opening` (transport.rs): what a transport gets is `name`, `scope: &Scope`, `credit`, `marks`,
  `unmarked`. There is no subject or filter field. So the port cannot express a per-instance filter.
- VERIFIED angzarr-bus-nats `subject::of`: one subject per **stream**, `<prefix>.<aggregate>.<edition>.<root>`.
  But `NatsTransport::consumer` builds `filter_subjects` from `opening.scope.aggregates()` via
  `subject::of_aggregate` = `<prefix>.<aggregate>.>`. Per-stream subjects exist only so that ordering is per stream
  (`OrderingKey::of`). Consumers are ephemeral, made per serve and deleted on close (lib.rs module doc, feed.rs).
- VERIFIED event type: the bus does not filter on it. The policy's coordinator calls React only for "each source event
  whose type the policy names" (docs/design/policies.md §1), which happens in the dispatch, not in the subscription.
- VERIFIED subscriptions are fixed at build time: `AppBuilder::bus_over(transport, subscriptions)` /
  `bus_from_store(every, subscriptions)` (angzarr-embedded-host app.rs). `Bus::subscribe` says "Serve `subscription`
  too, from the next `Bus::serve` on", so adding one means a re-serve. Subscription names key the positions, and a
  policy's name derives its output ids.
- Per aggregate INSTANCE, added or removed at runtime as a recorded fact: **no**. Nothing in Subscription, Scope or
  Opening is per root, and no event records a subscription. (VERIFIED by absence in those types. INFERRED: absent anywhere.)

## 2. Does angzarr route one event to a dynamic set of streams?
- VERIFIED nothing named locator, interest, topic or fan-out exists in angzarr-bus or the design docs (grep of
  bus-interface.md). "fanout" appears only for the old evented design's AMQP fanout exchange (all subscribers, not addressees).
- VERIFIED what it *does* have is the building block. A policy's React answers `repeated Output outputs`, each
  "names only the destination stream's root and the payload" (handler/v1/policy.proto `ReactResponse`, `Output`;
  policies.md §6). Output *i* has id derived from (trigger, policy, index) (policies.md §6; identity-and-streams.md §3.2).
  The destination may be the policy's own source domain at another root (decision 14.69, policies.md intro).
  So **one event, N addressed commands** is native, *if the event carries the N roots*.
- VERIFIED `ReactRequest.trigger` is "A book of the source stream holding exactly the one trigger page" (policy.proto),
  so the policy sees one event and no state. The list must be *in the event*.
- VERIFIED correcting the brief's premise: process managers are **not** keyed only by correlation_id.
  process-managers.md §3: "By convention a policy may set it to its trigger's correlation_id ... Or it names another
  root: a uniqueness PM keyed by username, say, or one "name-identities" instance." A PM is a domain (decision 14.31),
  "served exactly as an aggregate is", and its only output is its own events (§2), which policies (PM domain to target)
  turn into commands.
- VERIFIED the store-only transport (`angzarr_bus::StoreTransport`, store.rs) takes the same `Opening` and filters by
  `scope.holds`, i.e. by aggregate only. It matches the NATS transport, and neither has per-root filtering. ctxloom does
  build a `NatsTransport` (ctxloom-daemon `broker_link.rs`), and pending-launches/daemon-board tests use
  `Scope::of(SESSION_DOMAIN, &[RUN_DOMAIN])` (VERIFIED by grep).

## 3. JetStream-native option
- VERIFIED NATS supports it at broker level:
  - `FilterSubjects`, since 2.10.0, editable. The nats.docs consumer table row: "A set of subjects ... Note: This
    cannot be used with the `FilterSubject` field. | 2.10.0 | Yes", and "the `Editable` column indicates the option can
    be edited after the consumer is created"
    (https://raw.githubusercontent.com/nats-io/nats.docs/master/nats-concepts/jetstream/consumers.md).
  - ADR-34 sets no cap on the number of filters. Filters within one consumer may not overlap (error 10136). There is
    "close to no overhead after the initial buffer fill"
    (https://github.com/nats-io/nats-architecture-and-design/blob/main/adr/ADR-34.md). Also
    https://docs.nats.io/learn/jetstream/filtering ("consumer subject filters cannot overlap").
  - Stream `MaxConsumers`, "-1 for unlimited", is not editable
    (https://raw.githubusercontent.com/nats-io/nats.docs/master/nats-concepts/jetstream/streams.md).
  - Deliver, ack and replay policy are fixed at creation (https://docs.nats.io/learn/jetstream/policies).
  - Ordered consumers are "always ephemeral", have no acks, and are recreated on a gap (consumers.md above).
  - The per-tree subject already exists: `<prefix>.<tree-aggregate>.<edition>.~<root>`.
- INFERRED: a durable consumer per live session, its filters being the viewed trees' subjects and edited on view
  open/close, would *deliver* the right events. In angzarr, though, it costs:
  1. A port change. `Opening` would need per-subscription root filters, a subscription per session would need adding
     and removing *during* a serve (today it is fixed until the next `serve`), and the Hub's positions would be per
     (subscription = session, stream).
  2. `StoreTransport` would need the same filter, or the no-broker mode loses the feature. That is a NATS-specific
     leak past the bus port otherwise.
  3. A session is not a handler. Each delivery still needs a policy (tree to session) to turn it into a command, and
     the policy's output ids derive from the *policy name*, so a per-session policy instance multiplies names.
  4. **The interest set lives in the broker, not the event store.** After a broker reset, a consumer deletion
     (ephemeral or `InactiveThreshold`), a restart, or a rebuild from the store, the set is gone or stale. It has to be
     rebuilt from a projection of view-open/close events anyway, so you need the projection (the locator) regardless,
     and the broker becomes a cache of it. A projection-driven edit of a consumer is also outside any transaction with
     the event, so a race between a view opening and a tree changing is unrecorded and unrepeatable.
  - Verdict on (3): feasible in NATS, wrong layer in angzarr. I would not do it.

## 4. Minimal locator, in angzarr terms (INFERRED design; each rule it relies on is VERIFIED above)
**A registry domain keyed by the addressee's *source*, plus policies.** Use an aggregate, or a PM with
`starting_types`. Either is "a domain" with its own stream.

Case A, tree to viewing sessions:
- Domain `tree-viewers`, root = **tree root** (a PM or aggregate root may be any 16 bytes, process-managers.md §3).
  State: the set of session roots viewing it.
- Policy `session -> tree-viewers`: on `ViewOpened{tree}` emit `AddViewer{session}` to root=tree. On `ViewClosed{tree}`
  emit `RemoveViewer`. On `SessionClosed{views:[..]}` emit one `RemoveViewer` per tree. The session's close event must
  carry its open views, because the policy sees only the event.
- Policy `library-tree -> tree-viewers`: on `TreeChanged` emit `Announce{tree_seq}` to root=tree root.
- Registry handler records `Announced{tree_seq, viewers:[s1..sn]}`. **The list is now a recorded fact.**
- Policy `tree-viewers -> session`: on `Announced` emit N `TreeChanged{tree, seq}` commands, root=s_i, index i. These
  are deterministic ids, and replay is exact because the list is in the event.
- A user-wide tree is the same with root = that tree's root: every live session registers on view open. For "every
  live session on the account", use an `account-sessions` registry keyed by account root, fed by session start and close.
- Cross-stream order is not guaranteed (bus-interface.md §3), so a view opened concurrently with a change may miss the
  announcement. The session's view-open has to read the tree's current head (catch-up) itself. Make the delivered
  command idempotent by `seq`.

Case B, session close to children: if the owner's stream records `ChildLaunched{child}`, the aggregate has the set.
Its `SessionClosed` event carries `children:[..]`, and policy `session -> session` (same domain, other root; decision
14.69) emits one `Close` per child. No locator needed.

Case C, child turn end to owner: the child's stream knows its owner (static), so `TurnEnded{owner}` is addressed by a
policy `session -> session` at root=owner. No locator needed.

**A policy reading a projection to route?** policies.md §5 (VERIFIED): the outbox records outputs, so "Components
using it therefore carry NO purity or determinism requirement: one run's output is recorded once and re-sent as
recorded", and process-managers.md opens with "Can a simple policy + destination queries solve this?". So it is
*tolerated*, but only the outbox makes it safe. A rebuilt or renamed policy, or a new edition, re-runs against
*today's* projection and routes differently. The read is also racy against the projection's lag, and `ReactRequest`
gives it no handle for it. The registry-stream design above needs no such read and replays exactly. Prefer it.
A runner or projector cannot do it, because projectors send nothing (`Handler::Projector`: "the bus routes nothing").

Deferred/not covered: I did not check whether policy outputs per reaction have a cap (large N fan-out), how
ctxloom's session domain currently records children and views, or nats-server source for filter-edit semantics on a
live pull consumer (only the docs' "Editable: Yes").
