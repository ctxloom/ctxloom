# ctxloom

The Rust ctxloom, ported from the Go ctxloom (preserved on the `go-final` branch of ctxloom/ctxloom-legacy), piece by piece,
with architect review of each piece as it is ported.

How the parts talk (the message-flow rules, the feed port, the outbox, the daemon's lifecycle, admission, typed errors): [docs/architecture.md](docs/architecture.md).

## Notes on using it

These cover behaviour a command's `-h` does not spell out. Each was run
against a built binary in a fresh `HOME` and `CTXLOOM_DATA_DIR`, except where a
line says it is pinned by a test.

### The library needs no git

The library works in any directory, a git repository or not: `ctxloom init`
makes `.ctxloom/` where it is run, and nothing under the project or in
ctxloom's home is a git repository. Creating, editing and removing content
makes no commit, and ctxloom keeps no home repository. (git is used for
what is about remotes and scratch checkouts, not the library.)

### Looking again: `ctxloom context refresh`

The daemon remembers what it has seen of your library. `context refresh`
makes it forget that and read the library again now; use it after editing
files behind its back. In text it prints `the library was observed afresh:
what changed is recorded`; in json its `value` is `null`. It takes no argument.

### Removing a bundle: the preview

`bundle remove <bundle>` without `--yes` changes nothing and says what it
would take out, and which profiles and agents include the bundle, because a
run of each is refused until it is edited:

    Would remove bundle "demo":
      1 fragment(s), 1 command(s)
      profile dp includes it
      agent ag includes it
      a run of each is refused until it is edited

The json carries them as `dependents`. `--yes` applies it.

### The daemon

One daemon per user serves every command. `ctxloom daemon stop` asks it to
exit and says so, in text `stopped the ctxloom daemon (pid 1234), ctxloom
<version>`, or `no ctxloom daemon was serving: nothing to stop` when none
was; in json the `value` is the daemon it stopped (`name`, `pid`, `endpoint`,
`start_time`, `version`, `idle_limit_seconds`), or `{}`. Both exit 0. A
daemon that hosts live runs refuses unless you pass `--even-if-live`, which
ends them first; `--drain` hands them to the next daemon.

The daemon agrees to a call by revision, not by build. Every call carries
the proto packages its client offers in a `ctxloom-api` request header, and
the daemon serves it when every one lies in the range the daemon accepts for
that family, so two builds of one tree are both served; the answer echoes the
packages agreed. An offer of a package newer than the daemon's is refused,
`this client offers <package>, newer than the serving daemon's newest of its
family (<current>); this daemon accepts <ranges>`; one below the daemon's floor
is refused, `this client offers <package>, below the serving daemon's oldest
accepted version of its family (<floor>); this daemon accepts <ranges>`; a call
that offers nothing is refused too. All exit 48, the code of a refusal. The
rule is in `docs/clients.md`, "The packages a client offers".

A command still compares build stamps before it calls. A command of another
build than the serving daemon's stops an idle daemon and starts its own. A
daemon that hosts live runs is not replaced: the command is refused, exit 48,
`the serving daemon is ctxloom X, not this ctxloom Y (it hosts: <runs>)`, and
the fix it names is `stop it with `ctxloom daemon stop` (`--even-if-live`
ends what it hosts), then run the command again`. `ctxloom mcp serve` never
ends what a daemon hosts and does not go by the stamp: a daemon that accepts
what it offers serves it. Only when it offers a newer package than the daemon
accepts does it stop an idle daemon so its own can start, and it is refused,
with the same message, by one that hosts runs. (Pinned by tests; showing it by
hand needs two builds.)

A command that needs a daemon and finds none starts it under
`ctxloom daemon supervise` (a hidden verb: nobody types it). The supervisor
holds its own lock (`supervisor.lock`, one supervisor per daemon directory),
runs `daemon serve` as its child, and looks at the child's health and
lifecycle phase every 2 seconds. The single-instance lock is the SERVER's: it
takes it before it opens the store and holds it for as long as it runs, so a
supervisor that dies leaves the server serving under the lock, and no second
daemon can open the store. A newer build's server waits for the older one to
drain and let go.

- A clean exit of the server, or its finding the single-instance lock held by
  another daemon, ends supervision; so does the ctxloom executable being replaced (the next client
  starts the new one).
- The home config (`config.yaml` in ctxloom's home) is read before every start
  of the server, and a home config that does not read ends supervision with no
  server started: the command exits 32 (a failure, never the 48 a client reads
  as "another daemon holds the lock, wait") and the last line of `daemon.log`
  names the config and why. A home config the daemon used to ignore now
  blocks its start. `daemon serve` run by hand checks it the same way.
- A first server that exits, or is killed as wedged, before it was ever seen
  serving also ends supervision, with the cause: starting it again would be
  the same start. A server that served keeps the rule below.
- Any other end of the server (an error exit, a panic, a signal) is a crash.
  The server is started again after 1 second; each further crash within the
  window doubles the wait, to a longest of 30 seconds. After 5 crashes within
  60 seconds the supervisor gives up and logs why.
- A server that does not answer, or says NOT_SERVING while it should serve,
  is killed by its pid after 10 seconds of it and restarted as a crash. One
  that has not yet become ready is given 120 seconds to start before that
  counts. A server that is draining or stopping is never killed for it.

It writes `supervisor.pid` and `server.pid` beside the locks in the daemon's
directory (`daemon/` under ctxloom's data directory); the server's pid is
recorded while it runs and cleared when it is gone, and a supervisor clears
only pids it wrote. `daemon.log` takes the supervisor's stderr, and a ctxloom daemon verb's
notes and failure there are one envelope line each, whatever `--format` says; every line of `daemon.log` is an envelope.

A plain `ctxloom daemon stop` of a daemon that holds the store but does not
answer its health check waits 10 seconds in case it answers again, then
kills its process by pid, without checking what the process is. A supervisor
over it is asked to end supervision first, so the kill is not read as a crash.
If the process cannot be killed, the stop is refused as `a ctxloom daemon (pid
<pid>) holds the store at <endpoint> but does not answer its health check, so
it cannot be asked to stop`. With a supervisor but no server (the server is in
backoff or has not advertised yet), `daemon stop` ends supervision and says
`stopped the ctxloom supervisor (pid <pid>): no daemon was serving`.

### Messaging a session: `session send`

`ctxloom session send --session <session> <delivery> <text>` takes one of four
deliveries:

- `wake`: start a turn when the session is idle; when one is running, wait for
  it to end and then start one.
- `steer`: join the turn in flight without cutting it; read once its running
  tools finish.
- `urgent`: end the turn in flight at its next point, without an error, then
  start a turn on the message. Not every engine has it.
- `interrupt`: cut the turn in flight now, killing its running tools, then
  start a turn on the message. What the cut turn had said is recorded in full;
  agents are told only "interrupted by <sender>".

`steer`, `urgent` and `interrupt` act on a running turn, so they are for your
own children and from the user. A hosted child takes the deliveries its engine
does (`claude-code`: all four; `opencode`: no `urgent`); a delivery the engine
cannot take is refused, `sessions-delivery-unsupported`, never weakened. A
primary session (the one running in your terminal) takes `wake` alone, and only
while its ctxloom MCP server is connected (a session started with
`--no-context` has none): otherwise it is refused, `sessions-not-wakeable`. A
wake is a nudge: the messages are delivered when the session's next prompt
starts, as added context. Any other session takes none.

A child's `wake` to its owner is held until the child's turn ends and arrives
in one message with how the turn ended; `urgent`, `steer` and `interrupt` are
delivered at once.

### Doctor and credentials

`ctxloom doctor` checks that each engine in use has a credential. When the
interactive session can still sign in with the engine's own login but a child
agent run is refused (no token in the environment), it is a warning, not a
failure, and its fix names the variables to export (for claude-code, `claude
setup-token` makes `CLAUDE_CODE_OAUTH_TOKEN`).

### Moving a project's seal key: `ctxloom project key`

A project's seal key is what its sealed credentials open with; ctxloom makes
it when it is first needed and keeps it under its home, never in the project.
To carry it to another machine:

```
ctxloom project key export [--root R] <file>    # writes a NEW file, mode 0600
ctxloom project key import [--root R] <file>    # installs it where the project has none
```

The daemon reads and writes the file itself, so the key is never printed,
logged or passed on a command line; the answer names it by its public id. A
relative file is taken from the directory you ran the command in. Export
refuses to overwrite a file and refuses a project that has no key yet. Import
of the key a project already has changes nothing; a different key is refused.

`ctxloom project key import --replace <file>` installs a key over the project's own,
after which anything the old key sealed no longer opens. Not available in the
default `ctxloom` build; this exists only in `ctxloom-purge`.

### Exporting the store: `ctxloom store export`

The store (`~/.ctxloom/ctxloom.db`) holds every session, run and approval the
daemon has recorded. A ctxloom whose stored format changes cannot open an
older store; it imports an export of it instead, written by the older
ctxloom:

```
ctxloom store export                 # writes ~/.ctxloom/ctxloom.db.export
ctxloom store export --to <dir>      # writes a NEW directory <dir>
```

The daemon reads the store and writes the directory itself; the store is only
read, so this is in every build. The directory holds `store.jsonl` (every row),
`digest.jsonl` (every stream folded as this build folds it, which the importing
build compares with its own fold), `descriptors.binpb` (the message
descriptors the rows are read through) and `manifest.json` (each file with its
size and SHA-256, written last). An export never writes into or over an
existing directory, and is refused, leaving nothing behind, for a store this
build did not migrate, a message still waiting to be delivered, or a stream
written while it ran (export again once nothing is running).

## Licence

Apache-2.0 OR BSD-3-Clause, at your option: see [LICENSE-APACHE](LICENSE-APACHE) and
[LICENSE-BSD](LICENSE-BSD).
