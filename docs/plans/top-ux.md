# `ctxloom top`: layout and legibility cleanups (PROPOSAL)

Status: a PROPOSAL for the owner. Nothing here is built except the colour
(Part 1, on `feat/top-colour`). Scope, as the owner set it: make the screen
look good and be easy to read; incremental cleanups, no new modes or panes,
no redesign. Where a cleanup can be made by the display alone (`tui.rs`), it
is, and the text seam that scenarios read does not change.

## What the screen is today

100 columns, three sessions, one waiting ask, as `tui.rs` paints it (the seam
draws the same lines):

```
ctxloom top  scope: this project  filter: none  sort: tree
  NAME                STATE      AGENT    PROFILES ENGINE      OWNER
  amber-quiet-heron   live 4m             default  claude-code
> brisk-copper-moth   ! ASK 12s  reviewer          claude-code amber-quiet-heron
  quiet-silver-fern   ended 2h   fixer             claude-code reclusive-flyab
--- asks of brisk-copper-moth
> ask-calm-wolf Bash rm -rf build/
    1 allow-once
    2 allow-session
    3 allow-always
    4 deny
--- log of brisk-copper-moth
  14:02:11 user: please review the build script
  14:02:19 assistant: Looking at it now.
  14:02:20 tool Bash: ls build/
```

Problems seen: the header is one run-on line and says nothing of the keys;
the table's right edge is whatever the widest cell is, so a long OWNER is cut
by the terminal, not by the table (`reclusive-flyab`); `PROFILES` is empty
for most rows and still takes its width; the section titles are ordinary
text, easily mistaken for rows; the options are one per line, four lines for
every ask; an empty log is just nothing under the title; under `--all` rows
of different projects are interleaved with no sign of which project is which.

## What the best TUIs do (short survey, ideas only)

Read for this proposal: htop's manual, aerc's `aerc-config(5)`, lazygit's
`Config.md`, btop's README, k9s's commands page. Where a page did not say
(k9s crumbs and header, tig, mutt), the point below is from general
familiarity and is marked.

- htop: a key bar at the bottom lists the keys by number and name, always
  visible; the sorted column's header is highlighted; colour carries a small
  fixed vocabulary and monochrome falls back to bold/dim. (man page)
- aerc: columns have explicit alignment and width (`name<20%`, `date>=`,
  fixed, percent, auto, fit), and a status line has left, centre and right
  parts; the centre holds pending keys. (aerc-config(5))
- lazygit: a bottom line of key hints for the focused panel, panel titles
  with the position of the cursor in them, a coloured active border. The
  hint line can be switched off. (Config.md)
- k9s: `/` filters the view, `?` shows help, keys are listed in a table of
  action, key, comment. (commands page; header and crumbs from familiarity)
- btop: truecolour with a 256 and a 16-colour fallback; every box has a
  titled border. (README)
- tig and mutt (from familiarity, not fetched): a one-line status bar names
  the view and the position (`[main] 3 of 120`); a rule separates the list
  from the pager.

The pattern repeated: a fixed key-help line at the bottom, titled rules
between regions, fixed column widths with explicit truncation, and colour
reserved for a few meanings.

## Cleanups, ranked by legibility gain for their cost

Each gives a BEFORE and AFTER at 100 columns, the cost, and whether the text
seam changes.

### 1. A key-help line at the bottom (display alone)

BEFORE: nothing says what the keys are.

AFTER (the last lines of the screen, dim; shown at 80 columns, asks waiting adds `1-9 answer`):

```
 enter details  m msg  t set title  g auto-title  c close  x stop  f filter  s sort
 r reverse  e ended
 tab next pane  q quit
```

The upper row is the screen's own keys and follows the focus (table, asks, log,
or the open details); the lower row is the general keys, the same everywhere.
Both are read from one table (`bindings::BINDINGS`), each hint carrying its
scope and the keys it names; a screen test presses those keys, so a hint for a
key the screen ignores fails. A scope's own hints that do not fit
the width wrap onto more rows, cut only between hints, so no hint is hidden;
the general row is always last. `t` types a title (`session rename`), `g` has
the titler generate one again (`session retitle`); self-evident keys
(up/down select) are not hinted.

- Cost: two or more terminal rows (the bar grows as the screen's own hints wrap); a test that every hint of every scope is painted at 80 columns.
- Seam: unchanged (the seam names its keys already, `the_seam_names_its_keys`).
- Gain: high. It is the one thing every tool above has and `top` lacks.

### 2. Titled rules instead of `--- ` lines (display alone)

BEFORE:

```
--- asks of brisk-copper-moth
--- log of brisk-copper-moth
```

AFTER (the display draws a rule the width of the screen with the title in
it; bold title, dim rule):

```
── asks of brisk-copper-moth ─────────────────────────────────────────────────────────
── log of brisk-copper-moth ──────────────────────────────────────────────────────────
```

In an ASCII terminal (`Look::utf8` false) the rule is `-`. The model keeps
the titles as they are; `tui.rs` strips the leading `--- ` and draws the
rule. The count of waiting asks can go into the asks rule (`asks of
brisk-copper-moth (1 waiting)`) if the owner wants it, which would be a
model change (seam change: yes, one title).

- Cost: small, `paint` only for the plain version.
- Seam: unchanged for the plain version.
- Gain: high. The regions become visible at a glance.

### 3. A bounded table: fixed widths, one place for the cut (display, small model change)

BEFORE: OWNER is the last column and runs off the edge; names of 22
characters push everything right.

```
  NAME                STATE      AGENT    PROFILES ENGINE      OWNER
> brisk-copper-moth   ! ASK 12s  reviewer          claude-code amber-quiet-heron-with-a-long-na
```

AFTER: the display fits the table to the width. The last column takes what is
left and is cut with an ellipsis; the empty PROFILES column is dropped when
no row has a value; a one-column gutter between columns widens to two.

```
  NAME                STATE       AGENT     ENGINE       OWNER
> brisk-copper-moth   ! ASK 12s   reviewer  claude-code  amber-quiet-heron-with-a-long…
```

- Cost: the width is known to the display only, but the rows are already
  padded by the model to the widest cell, so the display would have to cut
  and re-pad; the clean way is for `Frame` to carry cells (a `Vec<Vec<String>>`)
  and let the display lay out the columns. That is a model change and a
  moderate one. The cheap version (the display cuts the line at the terminal
  width and puts `…` at the last column) is display alone and gets most of the
  gain.
- Seam: the cheap version, unchanged. The cells version keeps the seam's
  lines the same as long as the seam lays out with the same rule (it can: the
  seam has no width, it keeps the padded form).
- Gain: medium to high on a narrow terminal, none on a wide one.

### 4. Options on one line (display or model)

BEFORE: five lines for an ask.

```
> ask-calm-wolf Bash rm -rf build/
    1 allow-once
    2 allow-session
    3 allow-always
    4 deny
```

AFTER: the ask, then its options in a row, each number highlighted (Part 1
already highlights the numbers):

```
> ask-calm-wolf  Bash  rm -rf build/
    1 allow-once   2 allow-session   3 allow-always   4 deny
```

- Cost: the asks pane gets two lines an ask instead of five; more asks fit.
  The model builds the lines, so this is a model change in `ask_lines`.
- Seam: YES. `top.feature` has "the options "1 allow-once", "2 allow-session",
  ..." which reads substrings, so those would still match; but a scenario that
  reads one option a line would not. Check before doing it.
- Gain: medium; it matters most with several asks waiting.

### 5. Group rows by project under `--all` (model)

BEFORE: rows of two projects, nothing says which is which.

```
  NAME                STATE      AGENT    ENGINE       OWNER
> amber-quiet-heron   live 4m             claude-code
    brisk-copper-moth ! ASK 12s  reviewer claude-code  amber-quiet-heron
  tidy-green-otter    live 9m    fixer    claude-code
```

AFTER: a dim project line above each group (the table is already a tree by
owner, so grouping by project first costs no reorder inside a group):

```
  NAME                STATE      AGENT    ENGINE       OWNER
  api
> amber-quiet-heron   live 4m             claude-code
    brisk-copper-moth ! ASK 12s  reviewer claude-code  amber-quiet-heron
  web
  tidy-green-otter    live 9m    fixer    claude-code
```

- Cost: a group row is a row the selection must step over, or a header the
  selection never lands on; `rows`, `selected` and `alerts` index into the
  rows, so this is a real model change (a `Frame` row kind) and a new place
  for bugs.
- Seam: YES. The seam gains the group lines; scenarios that count rows or
  say "exactly one row is marked" need review. Only under `--all`.
- Gain: high under `--all`, none otherwise. Rank it by how often the owner
  uses `--all`.

### 6. An empty log says so (display or model)

BEFORE: the title and nothing under it.

AFTER:

```
── log of brisk-copper-moth ──────────────────────────────────────────────────────────
  (nothing logged yet)
```

and an empty asks pane is not drawn at all (owner 2026-12-02): the display
leaves it out when the frame's asks list is empty, the log takes the room, Tab
skips the asks, and the answer hint is not said. The seam still holds the
(empty) asks section, which scenarios read ("an empty asks section").

- Cost: tiny. Seam: unchanged if display alone.
- Gain: low to medium; it removes a "is it broken?" moment.

### 7. Header split into a title line and a status segment (display alone)

BEFORE:

```
ctxloom top  scope: this project  filter: none  sort: tree
```

AFTER: bold name on the left, the facts dim on the right, the count of
sessions and of asks waiting in the middle:

```
ctxloom top      3 sessions, 1 ask waiting          scope: this project  filter: none  sort: tree
```

- Cost: the counts come from `rows.len()` and `alerts.len()`, both in the
  frame, so the display can say them; the header string is cut at the
  `  ` separators to place the parts.
- Seam: unchanged.
- Gain: low to medium. It gives the ask count a fixed place.

## Ranking

By legibility gain for cost, best first:

1. Key-help line (1). Display alone, tiny, most missed.
2. Titled rules (2). Display alone, tiny.
3. Cut at the width with an ellipsis (3, cheap version). Display alone.
4. Empty-pane placeholders (6, display version). Display alone.
5. Header with counts (7). Display alone.
6. Options on one line (4). Model change, a seam check.
7. Grouping under `--all` (5). Model and seam change; only worth it if
   `--all` is the daily view.

1 to 5 together touch `tui.rs` and its tests and nothing the scenarios read.

## Recommendation

Do 1, 2 and 3 first, as one change in `tui.rs`: the screen then has the
regions, the keys and a clean right edge. Do 6 and 7 with them if the owner
likes the look. Hold 4 and 5 until the owner has used the screen with colour
for a while: both change what the scenarios read, and 5 is a new row kind.

## Sources

- htop(1): https://man.archlinux.org/man/htop.1
- aerc-config(5): https://man.archlinux.org/man/aerc-config.5
- lazygit configuration: https://github.com/jesseduffield/lazygit/blob/master/docs/Config.md
- btop README: https://github.com/aristocratos/btop
- k9s commands: https://k9scli.io/topics/commands/
