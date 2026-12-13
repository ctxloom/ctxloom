# Home writes

A run is enqueued with a **footprint**: the trees it may write, and how.
Part of it is the **home write set**, a short list declared in ctxloom's code
and nowhere a run can write to (not a library file, a profile or
`config.yaml`). Today it holds one entry:

| entry            | operations     | limit              | what it is                      |
|------------------|----------------|--------------------|---------------------------------|
| `distill-target` | `replace-file` | 1 change per run   | a distill run's own target file |

The set is not a second gate. It fills in the default footprint; the run's
own grant and the daemon's checks still decide each write.

## Turning an entry off

    ctxloom home-write                        # list the set (same as `list`)
    ctxloom home-write disable distill-target
    ctxloom home-write enable distill-target
    ctxloom home-write list --format json

`list` shows each entry with its operations, its limit and whether it is
enabled. `disable` leaves the entry out of the footprint of every run
**enqueued after it**; a run already enqueued keeps the footprint it was
given. Without `distill-target` a distill run can still read and propose, but
nothing is written to its target.

## Undoing it

`ctxloom home-write enable <entry>` takes the narrowing back: runs enqueued
after it are given the entry again. Disabling an entry that is disabled, or
enabling one that is enabled, records nothing and succeeds, so either is safe
to repeat or retry.

An entry the set does not hold is refused
(`daemon-api-contract-unknown-home-write`, exit 48), and the message names the
entries it holds.

## Where it is kept

The narrowing is a fact on the user's settings stream in the daemon's one
store, so it is the user's alone: it follows the user to every project, and
no project can set it. The command acts on the user's daemon and needs no
project. A daemon older than this command answers `UNIMPLEMENTED`; the command then
says the daemon does not serve it, and that stopping the daemon (`ctxloom
daemon stop`) lets the next command start a current one.

This page is the same for the default `ctxloom` build and `ctxloom-purge`:
nothing here destroys event-store history.
