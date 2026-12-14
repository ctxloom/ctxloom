# The site station: `ctxloom station`

A **site** is a place ctxloom runs work: this machine's ctxloom home is the
host site. One **station** process serves a site (its hooks and its
housekeeping). Which process is the one is decided by an **OS lock** (`flock(2)`
on Unix, `LockFileEx` on Windows) on `<site home>/station/lock`, a file in the
site's own filesystem. A station takes it before it does anything else and
holds it for as long as it lives. The kernel frees it the moment the holder
dies, however it dies, so:

- a station killed outright frees the site at once, and the next station
  attaches;
- a second station is refused while one holds the lock, and exits;
- a station that is hung but alive keeps the role: nothing times it out, and
  only its death (kill the process) frees the site.

The daemon keeps a **record** of the attachment, for the credential and the
audit: that a station attached (its kind and parent site), its credential
digests, and that it was released or the site retired. The record follows the
lock; it does not decide anything. It keeps no epoch, no time to live and no
lapse. A station killed without a release leaves its attachment recorded until
the next station's attach replaces it (and its attach key), and a station's
departure (a clean exit, or the daemon's dropped connection to it) is recorded
as a release.

The lock lives in the site's own filesystem, so a container's station contends
only with processes in that container, and the lock dies with it. A ctxloom
home on a network filesystem with unreliable `flock`, and the takeover of a
hung station on another machine, are out of scope.

The station binds no transport of its own. It reaches the daemon over the same pinned
TLS as every other client, credentialed as clients already are (R-station-tls); the
hook service it will serve comes over that TLS too. There is no challenge-response of
its own and no plaintext loopback endpoint.

The command line is not a client of the station. It asks the daemon, and probes this
machine's lock.

## `ctxloom station status [--site SITE]`

What the daemon records of the site's attachment, and whether a station is
running here. The two are said apart, because they can differ:

```text
Site 74bc3c6e-0fac-5a6f-a071-cb8b5e2691ae
  record: a station holds it
  station: running
```

- `record` is the attachment as recorded: held, free (none ever attached, or the
  last holder was released) or retired.
- `station` is the probe of this machine: `running` when something holds the
  site's lock, `none running` otherwise.

The probe takes the lock for an instant when it is free, so a station started in
that instant is refused as held and starts again.

`--site` names another site, whose lock this machine cannot probe (the `station`
line is then absent); without it, the host's. `--format json` gives one
document, the record with the probe as `running`.

There is no takeover verb. A hung station is ended by killing its process: its
lock is then free, and the next station takes the site. A daemon older than the
command answers UNIMPLEMENTED, and the command says so and tells the fix:
`ctxloom daemon stop`, then run it again.
