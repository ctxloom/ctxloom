# The site station: `ctxloom station`

A **site** is a place ctxloom runs work: this machine's ctxloom home is the
host site. One **station** process serves a site (its hooks and its
housekeeping), and the daemon holds the site's **attachment**: which station
process is the one. The attachment has an **epoch** that rises by one at each
attach; every call a station makes carries its epoch, and a station whose
epoch is stale stops itself. A station that stops renewing lapses: after its
time (the daemon's lease time, 60 seconds) the daemon records the lapse and the site is free again.

The command line is not a client of the station. It asks the daemon, and
probes the address a station published.

## `ctxloom station status [--site SITE]`

What the daemon records of the site's attachment, and what answers at the
address its station published. The two are said apart, because they can
differ:

```text
Site 74bc3c6e-0fac-5a6f-a071-cb8b5e2691ae
  record: a station holds it at epoch 3 (time 30 s)
  holder: renewed 4 s ago
  endpoint: listening at 127.0.0.1:41234
```

- `record` is the attachment as recorded: held at an epoch, free (none ever
  attached, or the last holder lapsed, released or was taken over) or retired.
- `holder` is the daemon's own liveness: when it last heard the holder renew,
  `silent` when that is past its time (a lapse is due), and `not heard since
  the daemon started` for a holder this daemon has not heard yet.
- `endpoint` is the station's published address, probed: `listening`, `stale`
  (the file names an address nothing answers at: a station that died without
  retracting it), `none published`, or a file that names no loopback address.

`--site` names another site, whose address this machine cannot probe (the
`endpoint` is then absent); without it, the host's. `--format json` gives one
document, the record with the probe under `endpoint`.

## `ctxloom station takeover [--site SITE] [--even-if-live]`

The way past a station that hangs: a new station is attached to the site and
the old attachment is ended in the same decision. The old station learns its
epoch is stale at its next renewal and stops.

- A holder that has **lapsed** (silent past its time, and past the daemon's
  start plus that time) is replaced at once.
- A holder still **inside its time** is refused with `station-held`: wait for it
  to exit or lapse, or take it from a hung station that still renews with
  `--even-if-live` (the same word `ctxloom daemon stop` uses for a stop that
  ignores live work).
- The same takeover asked twice (a retry, a second daemon) is one takeover. The
  attachment records the request that made it, so a request seen again is told
  apart by reading the site: if it took effect, the answer is the site as it is
  now ("held at epoch N", or "no station holds it now") and nothing more is
  done; if the first attempt was cut short before its attach, nothing says it
  took effect, and the retry carries it out. A takeover cut short after its
  attach is answered from the site too, and starts no process (the attach key
  died with the first attempt): the attachment lapses unrenewed and a new
  request takes the site.

A takeover is the user's alone: a run's or a station's credential is refused
it. It destroys nothing: an attachment ends, no record does, so the verb is in
every build (no destructive-build caveat applies).

The new station process is started with the attach key the takeover recorded.
A station that reads an attach key where a launch gives it a bootstrap waits
on the holder gate's admission of stations; until then the process started
exits at once and the site holds the attachment until it lapses.

A daemon older than the command answers UNIMPLEMENTED, and the command says so
and tells the fix: `ctxloom daemon stop`, then run it again.
