# Messages for the crate's errors and notices. Each id is a code, which begins
# with the crate's name; the variables are its args. An id ending in -fix is
# the remedy of the error whose code it follows.

library-application-config-unparsable = failed to load config: config layer cannot be parsed: { $path }: yaml: { $cause }
library-application-config-unknown-key = failed to load config: the config breaks its schema:{ $violations }
library-application-config-unknown-key-fix = remove or rename the key in config.yaml (ctxloom config edit)
library-application-config-breaks-schema = failed to load config: the config breaks its schema:{ $violations }
library-application-config-breaks-schema-fix = give the key a value the schema accepts, or remove it (ctxloom config edit)
library-application-infrastructure-agent-unknown = failed to load config: infrastructure.{ $function } names the agent { $agent }, which the config does not declare
library-application-infrastructure-agent-unknown-fix = declare agents.{ $agent } in config.yaml, or name another agent under infrastructure.{ $function } (ctxloom config edit)
library-application-infrastructure-off = { $function } is off: the config names no agent for it under infrastructure
library-application-infrastructure-off-fix = name one in config.yaml (infrastructure.{ $function }: <agent name>), an agent declared under agents (ctxloom config edit)
library-application-secret-file-missing = the secret file { $path } that a file: source in the config names is not there
library-application-secret-file-missing-fix = create the file holding the secret (the whole file is the value; one trailing newline is ignored), or correct the path in the engine's env entry
library-application-unknown-section =
    unknown section: { $section }

    Available: { $available }
library-application-bundle-unreadable = bundle unreadable: { $ask }: { $cause }
library-application-bundle-unreadable-fix = fix or remove the bundle file
library-application-no-bundles-dir = no bundles directory found
library-application-view-path = invalid path format: { $cause } (expected fragments, commands, mcp, skills, or profiles)
library-application-view-missing = { $kind } not found: { $name }
library-application-not-viewable = { $dir } items are not viewable: { $path }
library-application-item-missing =
    { $kind } "{ $name }": item not found

    Available { $kind }s: { $available }
library-application-operational-prompt-missing = the project's bundle "{ $bundle }" ({ $dir }) overrides ctxloom's built-in one whole, and has no prompt "{ $prompt }"
library-application-operational-prompt-missing-fix = add prompts/{ $prompt }.md to it, or rename that bundle to use ctxloom's own
library-application-bad-reference = invalid reference format: expected { $expected } (got "{ $got }")
library-application-wrong-kind = "{ $ask }" selects a { $got }/, not a { $want }/ (expected { $expected })
library-application-unsupported-format = { $command }: --format { $format } was accepted but this command does not support it yet (nothing was rendered through it)
library-application-unsupported-format-fix = rerun without --format
library-application-skill-not-found = skill not found: "{ $name }" in bundle "{ $bundle }"
library-application-skill-name-not-found = skill not found: { $name }
library-application-no-bundle-named = no bundle named "{ $name }" (bundles: { $known })
library-application-search-nothing = please provide a search query or tags — e.g. ctxloom search cache, or ctxloom search --tag golang
library-application-search-type = unknown type "{ $value }" (valid: fragment, command, skill, profile, bundle, mcp_server) — see 'ctxloom search --help'
library-application-search-remote = search --remote reads the remote registry, which this build does not read yet
library-application-search-remote-fix = search the project's own content with --local
library-application-agent-not-found = agent "{ $name }" not found
library-application-launch-no-agent = launch: the named agent is not found: "{ $name }" (agents defined: { $known })
library-application-launch-no-agent-fix = create it with `ctxloom agent create <name> --profile <profile>` (`ctxloom profile list` names the profiles)
library-application-launch-no-project = launch: the named agent is not found: no project here, so no default agent
library-application-launch-no-project-fix = run `ctxloom init` here to set up a project and its default agent
library-application-launch-no-default = launch: the named agent is not found: no default agent is set
library-application-launch-no-default-fix = choose one with `ctxloom agent default <name>` (`ctxloom agent list` names them)
library-application-launch-no-agents = launch: the named agent is not found: no agents are configured
library-application-launch-no-agents-fix = create it with `ctxloom agent create <name> --profile <profile>` (`ctxloom profile list` names the profiles)
library-application-mcp-not-found = MCP server "{ $name }" not found
library-application-unknown-engine = unknown engine "{ $engine }"; ctxloom drives: { $known }
library-application-engine-auth = engines.{ $engine }.auth: { $why }
library-application-compose = assemble context: profile { $profile }: { $cause }
library-application-no-fragments = no fragments loaded: { $detail }
library-application-agent-exclusive = if any flags in the group [agent { $other }] are set none of the others can be; [agent { $other }] were all set
library-application-no-context-exclusive = --no-context gives the engine no context, so it cannot be asked with { $other }, which selects context
library-application-no-context-exclusive-fix = drop { $other }, or run without --no-context
library-application-distill-failed = distilling { $reference } failed: agent run: { $cause }; nothing was written, so it keeps the distilled form it had (or none)
library-application-distill-failed-fix = check the engine can run a one-shot (`ctxloom run --one-shot --no-context hello`), then distill it again
library-application-distill-source-moved = the source of { $reference } changed while it was being distilled, so the answer, which distills what it was before, was not written; it keeps the distilled form it had (or none)
library-application-distill-source-moved-fix = distill it again, now that its source is as it is to stay
library-application-distill-unanswered = run { $run } recorded no answer, so there is nothing to write
library-application-distill-unanswered-fix = distill it again
library-application-saved-command = failed to load command: command not found: { $name }
library-application-workspace = invalid workspace "{ $value }": workspace is one of none or worktree
library-application-run-needs-dry-run = run launches the engine for a session, which this build does not do yet: run it with --one-shot for one turn, or with --dry-run to see what a launch would carry
library-application-startup-aborted = aborting startup: { $count } fatal finding(s); fix them, or rerun with --degraded (env CTXLOOM_DEGRADED=1) to launch anyway:{ $findings }

# The remedy is the fix's; the message names it so that it is an arg of both.
library-application-notice-finding =
    { $text }{ $remedy ->
       *[other] { "" }
    }
library-application-notice-finding-fix = { $remedy }
library-application-notice-remotes-unreadable = the dependencies installed from remotes cannot be read: { $cause }
library-application-notice-remotes-unreadable-fix = fix or delete the lockfile, then run `ctxloom deps pull`
library-application-notice-bundle-skipped = skipping bundle { $manifest }: bundles: reading the tree at { $dir }: { $cause }
library-application-notice-bundle-skipped-fix = fix or remove the bundle file
library-application-config-newer = { $path }: ctxloom config: schema_version { $found }: written by a newer format than this binary reads; upgrade the binary (this binary reads up to { $current })
library-application-config-newer-fix = upgrade ctxloom: { $path } was written by a newer one
library-application-config-older = { $path }: ctxloom config: schema_version { $found }: older than the oldest format this binary can migrate (the oldest is { $oldest })
library-application-config-older-fix = back up { $path }, then re-run `ctxloom init` to scaffold a current one and re-apply your settings
library-application-config-version-unreadable = { $path }: ctxloom config: format version cannot be read: schema_version is not an integer
library-application-config-version-unreadable-fix = back up { $path }, then re-run `ctxloom init` to scaffold a current one and re-apply your settings
library-application-companion-not-on-path = companion "{ $name }" is registered but its program { $program } is not on PATH here, so the guidance it brings (its context, hooks and MCP servers) is left out; nothing else is
library-application-companion-not-on-path-fix = install { $program } on this machine to bring that guidance, or turn the companion off: ctxloom companion disable { $name }
library-application-companion-hints-intro = Optional companions, not installed. The ctxloom author uses these alongside ctxloom and has already configured ctxloom for them; install any you find useful:
library-application-companion-not-installed = { $name }: { $name ->
    [ltk] redirects shell commands such as raw build and test tools to the project's task runner
    [taskloom] the project's task log
    [reprise] finds duplicated code
    [local-pins] develops a Rust project against local checkouts of its git dependencies
   *[other] a ctxloom companion
  }. Install: { $install }
library-application-loadout-probe-failed = companion "{ $name }": loadout probe failed ({ $detail }), so its hooks, MCP servers and context are unknown and it contributes nothing this time
library-application-loadout-probe-failed-fix = make the companion's `loadout --format yaml` answer (repair or reinstall it), then re-apply
library-application-loadout-unparseable = companion "{ $name }": unparseable loadout, withholding: { $cause }
library-application-loadout-unparseable-fix = fix the loadout the companion prints for `loadout --format yaml`, or unregister it: ctxloom companion remove { $name }
library-application-loadout-unknown-key =
    companion "{ $name }": its loadout has the key `{ $key }` (line { $line }, in { $site }), which this ctxloom does not know; it is skipped and the rest of the loadout is used{ $near ->
        [1] { " — did you mean `" }{ $suggestion }{ "`?" }
       *[other] { "" }
    }
library-application-loadout-unknown-key-fix = update ctxloom if the companion is newer, or fix the companion's loadout (`<program> loadout --format yaml`)
library-application-profile-hook-unread = profile "{ $profile }": the hook at { $at } does not read as a hook ({ $detail }), so it is left out
library-application-profile-hook-unread-fix = fix the hook in the profile's file, or remove it
library-application-notice-config-keyless = config file { $path } defines no keys
library-application-notice-runtime-weakens = runtime { $runtime } replaces { $key } { $replaced }: weakens isolation
library-application-notice-runtime-strengthens = runtime { $runtime } replaces { $key } { $replaced }: strengthens isolation
library-application-notice-default-engine-block = agent { $agent } names no engine: its settings were written to agents.{ $agent }.{ $block }, the default engine's block
library-application-notice-default-engine-block-fix = to write another engine's block, name it with --engine
library-application-notice-user-settings-left-out = { $path } is not a JSON object, so the { $engine } session started without these settings of yours
library-application-notice-user-settings-left-out-fix = make { $path } a JSON object, or move it aside
# DRAFT (dogfood fix 1, 2026-11-21).
library-application-notice-no-editor = no editor could be opened: `ctxloom { $verb }` is not on a terminal, so nothing was edited
library-application-notice-no-editor-fix = run it in a terminal, or { $instead }
library-application-notice-no-editor-template = no editor could be opened: `ctxloom { $verb }` is not on a terminal, so the template was stored as it is
library-application-notice-no-editor-template-fix = run it in a terminal, or { $instead }
library-application-notice-session-home-host = { $engine } runs in your own home ({ $place }.session_home: host): it reads and changes your own memory, MCP servers and history, and a session home is a relocation, not confinement
library-application-notice-session-home-host-fix = to give each run a session home of its own, remove session_home: host from { $place } in your home config
library-application-notice-mcp-server-shadowed = the launch carries an MCP server named { $name }, and ctxloom's own server takes that name in every session: it shadows yours
library-application-notice-mcp-server-shadowed-fix = give your server another name in its bundle (mcp/<name>.yaml)
# Step 8 texts.md §3 (D14): accepted verbatim (owner, 2026-11-16; reviewed before release).
library-application-notice-prompt-untrusted = This project's own `ctxloom` bundle replaces ctxloom's { $prompt } prompt, but you have not trusted this project, so ctxloom used its built-in { $prompt } prompt.
library-application-notice-prompt-untrusted-fix = Look at what trusting the project allows with `ctxloom project trust`, then say yes to use the project's own prompts.
library-application-notice-untrusted-setting = { $path } in { $file } is held back until you trust this project, so this answer is as if it were not set
library-application-notice-untrusted-setting-fix = see what trusting the project allows with `ctxloom project trust`, then say yes; or set it in your home config ({ $home_file })
library-application-notice-checkout-left = the session's checkout { $path } (branch { $branch }) was left in place: { $reason }
library-application-notice-checkout-left-fix = commit or discard its work; the session's next run re-enters it, and `ctxloom session remove` takes it once it is clean
# A DRAFT wording, the owner's to approve: said once an interactive session's
# TUI is over and the session can be resumed.
library-application-notice-session-ended = session { $harp } ended; resume it with: ctxloom run --session { $harp }
# DRAFT wordings (docs/plans/engine-env-templating.plan.md), the owner's to approve.
library-application-notice-overlay-not-private = the secrets overlay { $path } can be read by others (mode { $mode }); it is used as it is
library-application-notice-overlay-not-private-fix = make it private if you want to: `chmod 600 { $path }`
library-application-notice-overlay-unreadable = the secrets overlay of server { $server } of bundle { $bundle } could not be read ({ $cause }); its references are left as written
library-application-notice-overlay-unreadable-fix = check that the file exists and that you can read it, then launch again
library-application-notice-governed-env-in-project = { $path } in { $file } sets { $variable }, a credential this engine's auth setting governs: it is ignored, for only your home config may hand it on
library-application-notice-governed-env-in-project-fix = set it in your home config, { $home_file }, if you mean it
library-application-notice-env-server-withheld = server { $server } is not started: it reads { $variable }, a credential this engine's auth setting governs, and a server's reference does not widen that setting
library-application-notice-env-server-withheld-fix = give the server a variable of its own to read (a different name, set in your environment), or remove the reference
library-application-notice-env-secret-literal = { $path } in { $file } is a literal that looks like a secret
library-application-notice-env-secret-literal-fix = keep the secret in your environment and name it with a reference such as { "${env:NAME}" }
library-application-notice-file-source-untrusted = { $path } in { $file } reads a secret file, which a project's config may do only once you trust it: it is held back and the file was not opened
library-application-notice-file-source-untrusted-fix = see what trusting the project allows with `ctxloom project trust`, then say yes; or put the entry in your home config
library-application-notice-env-unset = { $reference } is not set, so the engine's { $variable } was left out
library-application-notice-env-unset-fix = set { $reference } in your environment, or in the trusted project's .env, or give the entry a default with { "${env:NAME:-default}" }
library-application-notice-env-not-passed = env { $variable } was not passed on: ctxloom sets it for the engine
library-application-notice-env-not-passed-fix = remove the entry; the launch owns this name
library-application-notice-untrusted-dotenv = the project's .env is held back until you trust this project, so the env entries that read it were left out
library-application-notice-untrusted-dotenv-fix = see what trusting the project allows with `ctxloom project trust`, then say yes
library-application-stale-distilled = the distilled form of the { $kind } { $reference } is stale: it does not match its source as it is now, or records no digest of it, so the original was used
library-application-stale-distilled-fix = run `ctxloom bundle { $kind } distill { $reference }` to distill it again
library-application-stale-distilled-count = { $count } distilled form(s) are stale, so their originals were used
library-application-stale-distilled-count-fix = run `ctxloom doctor` to list them
library-application-notice-root-ignored = CTXLOOM_ROOT={ $root } is not a directory; ignoring it

## Writes (S2). A refused write has written nothing.

library-application-write-not-wired = this build was composed without the write side's ports
library-application-write-no-project = no .ctxloom directory configured: there is no project here to write into
library-application-write-no-project-fix = run `ctxloom init` here to make one
library-application-write-bundle-exists = bundle already exists: { $path }
library-application-write-builtin-read-only = bundle "{ $bundle }" is built into ctxloom ({ $origin }) and is read-only; a project bundle of its name, in { $dir }, overrides it
library-application-write-builtin-read-only-fix = copy it into the project and change that copy: ctxloom bundle export { $bundle } --to { $dir }
library-application-write-bad-bundle-name = invalid bundle name: path traversal not allowed
library-application-write-item-exists = { $kind } already exists: { $name }
library-application-write-bad-item-name = { $kind } name "{ $name }" must be a single path segment
library-application-write-bad-id = { $kind } name "{ $name }" is not an ID: one to 63 lowercase letters, digits and hyphens, starting with a letter and not ending with a hyphen (no uppercase, underscore, dot, space or "/"; a bundle is not nested)
library-application-write-bad-id-fix = choose a name such as "house-rules": lowercase it, and write each underscore, dot, space or "/" as a hyphen
library-application-write-item-not-found = { $kind } not found: { $name }
library-application-write-empty-edit = refusing to overwrite { $kind } "{ $name }" with an empty buffer — the editor returned no content (crash, truncated write, or a wrapper that never saved); the item is unchanged
library-application-write-export-needs-dest = either an output file or a destination directory must be specified
library-application-write-move-destination-exists = bundle already exists at destination: { $dest }; a move never replaces it
# DRAFT (step 10b, owner 2026-11-18, night: a move onto a bundle there is
# refused, `--force` or not; the fix names the removal, then the move).
library-application-write-move-destination-exists-fix = remove the bundle there first (`ctxloom bundle remove { $bundle }` in { $dir }), then move it again
library-application-write-move-destination-itself = destination is the bundle's own directory: { $dest }
library-application-write-export-destination-exists = { $path } is already there; nothing was exported
library-application-write-export-destination-exists-fix = export to a path that is not there, or move what is there aside first
library-application-write-export-exists = { $path } already exists (pass --force to overwrite)
library-application-write-import-exists = { $what } already exists: { $path } (use --force to overwrite)
library-application-write-not-a-bundle = { $path } is not a bundle: it holds no bundle.yaml
library-application-write-import-unreadable = { $path } is not a bundle this build reads: { $cause }
library-application-write-profile-exists = profile "{ $name }" already exists
library-application-write-profile-empty = at least one parent (--add-parent) or included bundle (--add-bundle) is required
library-application-write-parent-not-found = parent profile "{ $name }" not found
library-application-write-bad-profile-name = profile "{ $name }": a bundle profile is addressed as <bundle>#profiles/<name>
library-application-write-profile-name-segment = invalid profile name "{ $name }": a profile name is a single path segment; rename it, e.g. "a-b"
library-application-write-profile-invalid = the profile does not read after the change: { $cause }
library-application-write-agent-missing = no agent named "{ $name }" — create it with `ctxloom agent create { $name }`
library-application-write-agent-exists = agent "{ $name }" already exists — change it with `ctxloom agent edit { $name }`
library-application-write-agent-not-defined = agent "{ $name }" is not defined
library-application-write-agent-not-in-config = agent "{ $name }" not found in config.yaml
library-application-write-unknown-engine = agent "{ $name }": unknown engine "{ $engine }"; valid engines: { $valid }
library-application-write-unknown-runtime = agent "{ $name }": unknown runtime axis "{ $value }" (known: host|container-rootless|container-rootful)
library-application-write-unknown-session-home = agent "{ $name }": unknown session_home "{ $value }" (known: session|host)
library-application-write-session-home-host-in-project = agent { $verb } "{ $name }": session_home: host is said only in your home config: a project cannot hand your home to an agent
library-application-write-session-home-host-in-project-fix = send the same write to your home config: ctxloom agent { $verb } { $name } ... --session-home host --home
library-application-write-agent-without-engine = agent "{ $name }": an agent needs an engine or at least one profile to bind an engine; neither was given
library-application-write-bad-env = agent "{ $name }": { $detail }
library-application-write-surface-refused = agent "{ $name }": { $detail }
library-application-write-surface-needs-engine = agent "{ $name }": a surface preference needs a known engine — set --engine in the same command, since which approaches exist is the engine's answer, not ctxloom's
library-application-write-root-refused = agent "{ $name }": { $detail }
library-application-write-root-needs-engine = agent "{ $name }": a root selection needs a known engine — set --engine in the same command, since which roots an approach offers is the engine's answer, not ctxloom's
library-application-write-companion-name = invalid companion name: "{ $name }" (a companion is registered under a plain name, e.g. `ctxloom companion add acme`, which runs ctxloom-companion-acme)
library-application-write-companion-program-missing = companion "{ $name }" not added: its program { $program } is not on PATH ({ $path })
library-application-write-companion-program-missing-fix = install { $program } where ctxloom runs, then `ctxloom companion add { $name }` again
library-application-write-not-a-companion = { $command } does not answer the companion loadout probe: `{ $command } loadout --format yaml`: { $detail }
library-application-write-companion-silent = { $command } does not answer the companion loadout probe: `{ $command } loadout --format yaml` printed no loadout
library-application-write-companion-not-registered = companion not registered: "{ $name }" (see `ctxloom companion list`)
library-application-write-mcp-server-not-found = MCP server not found: { $name }
library-application-write-mcp-invalid = mcp "{ $name }": { $detail }
library-application-write-editor-unparsable = the editor command "{ $command }" has an unbalanced quote or a trailing backslash; fix quoting in editor.command, VISUAL or EDITOR
library-application-write-mcp-edit-empty = aborted: the edited MCP config is empty; bundle "{ $bundle }" was not changed
library-application-write-mcp-edit-invalid = { $detail }
library-application-write-mcp-reference = invalid reference format: expected <bundle>#mcp/<name> (got "{ $got }")
library-application-write-mask-reference = invalid mask: expected <bundle>#fragments/<name> or <bundle>#mcp/<name> (got "{ $got }")
library-application-write-skill-exists = skill "{ $name }": item already exists
library-application-write-skill-not-found = skill "{ $name }": item not found
library-application-write-bad-skill-name = skill name "{ $name }" must be a single path segment
library-application-write-skill-invalid = skill "{ $name }": { $detail }
library-application-write-skill-reference = invalid reference format: expected <bundle>#skills/<name> (got "{ $got }")
library-application-write-config-missing = no config at { $path } — run 'ctxloom init' first
library-application-write-config-engine = unknown engine "{ $engine }"; valid engines: { $valid }
library-application-write-config-corrupt = refusing to write over { $path }: it does not parse as YAML, and saving would replace it with a truncated file — fix or move it first: { $cause }
library-application-write-config-breaks = the change would leave the config breaking its schema, so nothing was written:{ $violations }
library-application-write-loadout-format = unknown format "{ $format }" (supported: yaml)
library-application-write-flag-pair = { $flag }: expected NAME=value, got "{ $got }"

library-application-notice-skill-withheld = skill "{ $name }" withheld: { $why }
library-application-notice-dotenv-lines-skipped = the project's .env has lines it could not read (line { $lines }); they were skipped
library-application-notice-agent-unbound = agents.{ $agent } in { $path } declares neither an engine nor profiles, so nothing could resolve an engine for it — an agent bound to nothing is not an agent; the entry is ignored
library-application-notice-config-override-problem = config override: { $cause }
library-application-notice-config-advice = { $key }: { $advice }
library-application-notice-local-matches-hidden = { $hidden } more local match(es) hidden by the { $limit }-result cap — narrow with --type or --tag to see the rest
library-application-notice-remote-search-warning = remote search: { $cause }
library-application-notice-remote-search-failed = remote search error: { $cause }
library-application-notice-dependencies-installed = installed { $count } missing dependencies at the start of the run (sync.on_run: missing)
library-application-notice-dependencies-not-installed = could not install the missing dependencies at the start of the run: { $cause }; the run goes on with what is installed
library-application-notice-dependencies-not-installed-fix = run `ctxloom deps pull` once the remotes are reachable, or set `sync.on_run: none` to skip this
library-application-notice-signals-deaf = cannot listen for signals ({ $cause }): a signal ends ctxloom without asking the daemon to stop the engine
library-application-notice-signals-deaf-session = cannot listen for signals ({ $cause }): a signal ends ctxloom without stopping the engine
library-application-notice-feed-unconfirmed = a message to this session was sent and its delivery is not confirmed ({ $detail }); it is not sent again
library-application-notice-feed-unconfirmed-fix = look in the session for the message, and send it again yourself if it is not there
library-application-notice-stopped-by-daemon = asked to stop by `ctxloom daemon stop`: the session's engine was stopped
library-application-notice-agent-not-defined-yet = agent "{ $agent }" is not defined yet; define it with `ctxloom agent create { $agent }`
library-application-notice-stop-not-sent = the stop ({ $signal }) was not sent: { $cause }; the run goes on under the daemon until its turn ends
library-application-notice-stop-not-delivered = the stop ({ $signal }) could not be delivered to the daemon ({ $cause }); the run goes on under the daemon until its turn ends
library-application-notice-follow-refused = this terminal no longer follows its session: the daemon now serving does not accept what this ctxloom offers ({ $cause }); a stop asked of the daemon will not reach the session's engine until a daemon that accepts it serves
library-application-notice-follow-refused-fix = install the ctxloom build this session runs under, or `ctxloom daemon stop` so a daemon of that build starts; this terminal looks again by itself
library-application-notice-follow-not-found = this terminal no longer follows its session: the daemon now serving still does not know what it watches ({ $cause }); a stop asked of the daemon will not reach the session's engine
library-application-notice-follow-not-found-fix = `ctxloom daemon stop` so a daemon that knows this session starts, or finish here and exit, then run this session again
library-application-notice-run-ended-under-terminal = ctxloom no longer follows this session: its run has ended, though the engine is still open here. Messages and stops sent to it will not arrive.
library-application-notice-run-ended-under-terminal-fix = Finish here and exit, then `ctxloom run --session { $harp }` to continue this session.
library-application-notice-body-escaped = { $reference } is publisher-authored and was rendered inert for this terminal ({ $count } control character(s) escaped); use --format json for the raw bytes
library-application-notice-body-collapsed = { $reference } is publisher-authored and was rendered inert for this terminal ({ $count } blank line(s) collapsed); use --format json for the raw bytes
library-application-notice-body-truncated = { $reference } is publisher-authored and was rendered inert for this terminal (truncated to { $shown } of { $from } bytes); use --format json for the raw bytes
library-application-notice-distilled-stale = distilled: stale (run `ctxloom bundle { $kind } distill { $reference }`)
