# The loadout document

> DRAFT for the owner's review. The wording is a draft; the key lists are
> held to the parser by a test (`crates/core/read-model/library/src/
> loadout.test.rs`), so a key added to or taken out of the parser fails it
> until this page says so too.

This page specifies the document a companion prints for `<program> loadout
--format yaml`. How a companion is registered and found, and what happens when
it fails, is in [companions.md](companions.md).

The parser is `library::loadout::parse_loadout`. It is TOLERANT OF KEYS and
STRICT OF STRUCTURE (owner ruling, 2026-11-28). A key it does not list below
is skipped, at every level, and said: one warning,
`loadout-unknown-key`, for each, naming the key, its line, where it stands
and the nearest valid key; the rest of the loadout is used. A companion can
therefore add a field without breaking a ctxloom that does not know it yet.
What is still refused is structure: text that is no YAML, a section or field
of the wrong type, a value outside its allowed words, and a document that
has neither section once its unknown keys are skipped (a bare bundle at the
top level is that: all unknown keys). A refused loadout is lost whole (the
warning `loadout-unparseable`).

## The document

One YAML mapping. A bare bundle at the top level is not a loadout.

<!-- keys: top -->
| key | type | what ctxloom does with it |
|---|---|---|
| `run` | mapping, a bundle | consumed by every session; see "The `run:` section" |
| `init` | mapping | consumed once, at setup; see "The `init:` section" |
| `container` | mapping | consumed at each start in a container; see "The `container:` section" |

An empty document, or one with none of the sections, is refused (cause
`library-bundle-loadout-empty`). A `run:`, `init:` or `container:` that is empty (null) counts as not
given. A top-level value that is not a mapping is refused.

## The `run:` section

`run:` is an ordinary inline bundle document, read by the same code as any
other bundle, so it takes the bundle's keys and no others. A `run:` that
declares no `version` and no item is refused as an empty bundle. Strings are
text; a list of strings is a YAML sequence of text.

<!-- keys: run -->
| key | type | what ctxloom does with it |
|---|---|---|
| `schema_version` | integer, at most 4 | read; a newer one is refused, none is generation 0 |
| `name` | string | read, not used for a companion (it is named by its registration) |
| `version` | string | read; one of `version` or an item makes the bundle non-empty |
| `tags` | list of strings | read, not used for a companion |
| `author` | string | read, not used for a companion |
| `description` | string | read, not used for a companion |
| `notes` | string | read, not used for a companion |
| `installation` | string | read, not used for a companion |
| `fragments` | mapping, name to fragment | delivered into every assembly |
| `commands` | mapping, name to command | delivered to the engine, named `<companion>/<command>` |
| `mcp` | mapping, name to MCP server | delivered to the engine |
| `hooks` | mapping, event to list of hooks | delivered to the engine |
| `skills` | mapping, name to skill | read and kept; no skill is delivered (a loadout carries no skill files) |
| `profiles` | mapping, name to profile | read and kept; a companion's profiles are not selectable |
| `requires` | mapping | read and kept; see below |

Delivery is as `companions.md` says: unconditional, after the profiles'
own, companions by name, and `--no-companions` delivers none of it. The
loadout is fetched fresh at each command, within 3 seconds.

### `run.fragments.<name>`

A fragment is text for the assembled context. A fragment with a `premise` is
held back and offered in the premise index.

<!-- keys: fragment -->
| key | type | what ctxloom does with it |
|---|---|---|
| `content` | string | the fragment's text |
| `premise` | string | when set, the fragment loads only when the premise applies, and is listed in the premise index |
| `tags` | list of strings | read, as any fragment's tags |
| `notes` | string | read, not delivered |
| `installation` | string | read, not delivered |
| `content_hash` | string | read, not checked for a companion |
| `distilled` | string | read; a loadout's distilled form is always stale (it records no source digest), so the original is served |
| `distilled_by` | string | read, not used |
| `no_distill` | boolean | read |

### `run.commands.<name>`

<!-- keys: command -->
| key | type | what ctxloom does with it |
|---|---|---|
| `content` | string | the command's text |
| `description` | string | the command's description |
| `exports` | mapping, engine name to mapping | per-engine settings, kept as written |
| `tags` | list of strings | read |
| `notes` | string | read, not delivered |
| `installation` | string | read, not delivered |
| `content_hash` | string | read, not checked for a companion |
| `distilled` | string | read; always stale, as for a fragment |
| `distilled_by` | string | read, not used |
| `no_distill` | boolean | read |

### `run.mcp.<name>`

A server is exactly one of: a command (`command`, with its `args`), a remote
`url` (`http://` or `https://`), or `served_by: session-endpoint`. None, or
more than one, is refused. A companion's server claims its name before the
profiles' bundles do.

<!-- keys: mcp -->
| key | type | what ctxloom does with it |
|---|---|---|
| `command` | string | a stdio server's program |
| `args` | list of strings | its arguments |
| `env` | mapping, string to string | its environment |
| `url` | string | a remote server's address |
| `headers` | mapping, string to string | sent to a remote server |
| `served_by` | string, only `session-endpoint` | a server the session itself serves |
| `tags` | list of strings | read |
| `notes` | string | read, not delivered |
| `installation` | string | read, not delivered |

### `run.skills.<name>`

Read, not delivered. An entry carrying `content:` (a command's shape) is
refused as a skill.

<!-- keys: skill -->
| key | type | what ctxloom does with it |
|---|---|---|
| `path` | string | read, not delivered |
| `exports` | mapping, engine name to mapping | kept as written |
| `tags` | list of strings | read |
| `notes` | string | read |

### `run.hooks`

Each key is an event naming a list of hooks.

<!-- keys: hooks -->
| key | type | what ctxloom does with it |
|---|---|---|
| `session_start` | list of hooks | the hook runs when a session starts |
| `session_end` | list of hooks | when a session ends |
| `turn_start` | list of hooks | when a turn starts (the prompt is submitted) |
| `turn_end` | list of hooks | when a turn ends |
| `pre_tool` | list of hooks | before a tool runs; may narrow by `tool` |
| `post_tool` | list of hooks | after a tool runs |
| `pre_shell` | list of hooks | before a shell command |
| `post_file_edit` | list of hooks | after a file edit |

An engine that has no form for an event does not carry it; the loss is
reported (`agent show`, `doctor`), never silent.

### `run.hooks.<event>[]`

<!-- keys: hook -->
| key | type | what ctxloom does with it |
|---|---|---|
| `command` | string | the program to run |
| `args` | list of strings | its arguments |
| `type` | string | the hook's kind, as the bundle format names it |
| `prompt` | string | a prompt, for a hook that is one |
| `tool` | string: `shell`, `file_edit` or `skill` | narrows a `pre_tool` hook to a tool class; the engine maps it to its own tool names; any other word is refused |
| `order` | integer | the hook's place among its event's |
| `timeout` | integer | the hook's time limit, in the engine's unit |
| `async` | boolean | the hook does not hold the engine |
| `pre_tool_fallback` | boolean | read |
| `tags` | list of strings | read |

### `run.requires`

<!-- keys: requires -->
| key | type | what ctxloom does with it |
|---|---|---|
| `commands` | list of strings | programs the bundle needs on the `PATH`; each must be a plain command name (letters, digits, `.`, `_`, `+`, `-`; no path separator). In this build nothing reads it for a companion |

### `run.profiles.<name>`

A profile as a bundle declares it. A companion's profiles are read and not
selectable; a companion needing curation uses its fragments.

<!-- keys: profile -->
| key | type | what ctxloom does with it |
|---|---|---|
| `description` | string | read |
| `parents` | list of strings | read |
| `bundles` | list of strings | read |
| `bundle_items` | list | read |
| `fragments` | list | read |
| `commands` | list | read |
| `skills` | list | read |
| `hooks` | mapping, see below | read |
| `select_tags` | list of strings | read |
| `tags` | list of strings | read |
| `variables` | mapping, string to string | read |
| `exclude_fragments` | list of strings | read |
| `exclude_mcp` | list of strings | read |
| `deny_tools` | list of strings | read |

### `run.profiles.<name>.hooks`

A profile's own hooks, in two parts. A key not listed is skipped and said, like
any unknown key.

<!-- keys: profile-hooks -->
| key | type | what ctxloom does with it |
|---|---|---|
| `unified` | mapping, event to list of hooks | neutral events, read |
| `ext` | mapping, engine to (native event to list of hooks) | an engine's own events, read |

## The `init:` section

Typed fields consumed once, at setup. Every field is optional. A field of the
wrong type is refused naming its path (`init.<key>`).

<!-- keys: init -->
| key | type | what ctxloom does with it |
|---|---|---|
| `setup_guidance` | string | spliced into the setup interview `ctxloom init` opens with, after ctxloom's own text and a `---` separator, for each enabled companion, as written |
| `tooling` | string | what `container tooling` reads: the tools the companion's content needs where agents run, text, written as the container build's lines (for example `RUN apk add jq`) |
| `legacy_context` | list of strings | read: where the companion's pre-existing project context lives. Not used yet |
| `questions` | list of mappings | read: what init should put to the human. Not used yet; see below |

### `init.questions[]`

<!-- keys: question -->
| key | type | what ctxloom does with it |
|---|---|---|
| `id` | string | names the question; keep it stable across releases |
| `prompt` | string | the question as the person sees it |

`questions` is parsed and kept, but nothing yet puts a question to the person
or reads an answer. A companion that needs one asked says so in
`setup_guidance` (next section) and names the question's `id` there.

### Asking the setup interview for configuration

`setup_guidance` is text addressed to the agent that runs the setup
interview. The agent reads it with ctxloom's own interview and acts on it
with the person present. A companion uses it to ask for configuration ctxloom
does not model. The pattern, as taskloom's loadout uses it:

- say what the companion needs and why, in plain words;
- name the exact command or setting that makes the change;
- tell the agent to show the person the change before writing it, and to
  apply it only on their agreement;
- say what to do when the person declines (often: nothing).

taskloom's paragraph on its data directory is the example: it says taskloom
keeps its stores in `TASKLOOM_HOME` (else `$HOME/.ctxloom`), that an agent
with a session home of its own must map `TASKLOOM_HOME` to the person's own
`~/.ctxloom` in ctxloom's environment config so every session reads the same
stores, what goes wrong without it (an empty, unregistered project and no
error), and to show the person the change before writing it.

## What is skipped, and what is refused

| where | skipped (warning `loadout-unknown-key`, the rest used) |
|---|---|
| every level of the document | a key not listed in the tables above |

| where | refused | warning |
|---|---|---|
| top level | not a mapping; neither section (a document of unknown keys alone has neither) | `loadout-unparseable` |
| `run` | an empty bundle; a newer `schema_version`; a value of the wrong type; an MCP server with no target or more than one; a `tool` that is no class; a command name in `requires.commands` that is not plain | `loadout-unparseable` |
| `init` | not a mapping; a field of the wrong type; a question that is not a mapping | `loadout-unparseable` |
| any | text that is no YAML | `loadout-unparseable` |

A loadout that is refused contributes nothing; the command that asked for it
still runs, with one warning. A loadout with skipped keys contributes all it
knows, with one warning for each key.

## The `container:` section

What the companion needs inside a container, worked out by the companion itself for the project where it is asked, at each start
there: ctxloom fills nothing in (no `~`, no places) and knows nothing special of any companion. Which of it is given is the page
Isolation's (ISO-WALL-005): directories only for a companion that the person registered in her own settings, never ctxloom's own
directory, what lies in it or above it, never what the box is made of.

```yaml
container:
  directories:
    - path: /finished/path     # absolute; one that is not is not mounted, and named
      writable: true           # left out: false
  variables:
    NAME: value
```

<!-- keys: container -->
| key | type | what ctxloom does with it |
|---|---|---|
| `directories` | list of mappings | mounted at the same path inside, read-only or writable as each says |
| `variables` | mapping, name to text | set in the container under the name |

<!-- keys: container-directory -->
| key | type | what ctxloom does with it |
|---|---|---|
| `path` | string, not empty | the directory as a finished, absolute path; the same path inside |
| `writable` | boolean | whether the agent may change it; false where left out |

A `container:` of the wrong shape (not a mapping, a directory that is no mapping or has no path, a value of a variable that is no text)
is refused as any value of the wrong shape is. Keys it does not know are skipped and said.
