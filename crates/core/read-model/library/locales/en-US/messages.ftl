# Messages for the crate's errors. Each id is an error's code, which begins
# with the crate's name; the variables are its args. An id ending in -fix is
# the remedy of the error whose code it follows.

library-ref-syntax = malformed bundle reference: { $detail }
library-ref-selector = selector "{ $selector }" must be <kind>/<name>
library-ref-unknown-kind = unknown item kind "{ $kind }" (want fragments|commands|mcp|hooks|skills)

## Profiles. $cause of a syntax error is the YAML reader's own message.

library-profile-syntax = invalid YAML: { $cause }
library-profile-unknown-key =
    profile does not match the profile schema: `/`: additional property `{ $key }` (line { $line }) is not a key a profile declares{ $near ->
        [1] { " — did you mean `" }{ $suggestion }{ "` for `" }{ $key }{ "`?" }
       *[other] { "" }
    } (the keys there are: { $valid }); correct the named keys and values
library-profile-bad-value = profile does not match the profile schema: `/{ $key }`: { $detail }; correct the named keys and values
library-profile-empty-fragment = empty fragment reference in profile fragments list (line { $line }): a fragments entry must name a fragment
library-profile-cross-repo = profile { $profile }: a remote profile may refer only to bundles in its own repository: { $reference }
library-profile-bad-name = invalid profile name "{ $name }": '#' is reserved for bundle refs (<bundle>#profiles/<name>)
library-profile-not-found = profile not found: { $name }
library-profile-circular = circular profile inheritance detected: { $name }
library-profile-depth-exceeded = profile inheritance depth exceeds maximum ({ $max }): possible misconfiguration
library-profile-parent = failed to resolve parent { $parent }: { $cause }
library-profile-unreadable = profile { $name } cannot be read: { $ext_err_txt }

## Bundles.

library-bundle-empty = bundle is empty: { $bytes } bytes parsed to a document declaring no version and no items (fragments, commands, skills, mcp, profiles or hooks) — an empty, truncated, comment-only or `null` file parses as valid YAML but is not a bundle
library-bundle-loadout-empty = loadout is empty: { $bytes } bytes parsed to a document declaring neither a run: nor an init: section
library-bundle-newer = bundle: schema_version { $generation }: written by a newer format than this binary reads; upgrade the binary (this binary reads up to { $current })
library-bundle-not-integer = bundle: format version cannot be read: schema_version is not an integer
library-bundle-syntax = invalid bundle YAML: { $cause }
library-bundle-unknown-key =
    invalid bundle YAML: unknown key `{ $key }` on line { $line } (at { $site }): a bundle may not declare a key ctxloom does not model — it would be dropped in silence and the bundle would quietly ship less than it declares{ $near ->
        [1] { " — did you mean `" }{ $suggestion }{ "`?" }
       *[other] { "" }
    } (valid keys there: { $valid })
library-bundle-bad-value = invalid bundle YAML: { $path }: { $detail }
library-bundle-secret-outside-env-headers = invalid bundle YAML: { $path }: { $field } holds a secret reference (a `secret:` template), and a secret can be carried only in env and headers (a value in { $field } would travel in a launch's record in the clear)
library-bundle-secret-outside-env-headers-fix = move it to an env variable or a header of the server, and name that in { $field } as the server reads it
library-bundle-no-manifest = bundles: tree bundle "{ $bundle }" has no bundle.yaml, so it carries no version or description and cannot be read as a bundle
library-bundle-inline-and-items = bundles: bundle.yaml of tree bundle "{ $bundle }" still declares { $keys } inline while the tree also holds item files; a half-migrated bundle has two answers for one item and no rule for which wins — finish the migration by removing the inline keys
library-bundle-item = bundles: { $item } in tree bundle "{ $bundle }": { $detail }
library-bundle-unclaimed = content: bundle "{ $bundle }" has a file that no surface type recognises: { $path }
library-bundle-unexplained-meta = content: { $kind } item { $item } carries the metadata file { $path }, but { $kind } items keep no separate metadata file (the .<name>.meta.yaml name is reserved for ctxloom metadata, so the file is refused rather than silently ignored; remove or rename it)
library-bundle-hook-matcher = content: hook { $hook }: matcher "{ $matcher }" names an engine's own tools; narrow the hook with `tool:` (one of shell, file_edit, skill) instead
library-bundle-skill-empty = bundles: skill "{ $skill }" in tree bundle "{ $bundle }": the package has NO files; refusing to read it as an empty skill (an empty skill materializes without complaint and delivers nothing)

## The catalog.

library-catalog-bundle-not-found = bundle not found: { $ask }
library-catalog-ambiguous = bundle name resolves to more than one bundle: "{ $ask }" names more than one bundle: { $candidates }
library-catalog-fragment-not-found = fragment not found: "{ $item }" in bundle "{ $bundle }"
library-catalog-fragment-name-not-found = fragment not found: { $name }
library-catalog-command-not-found = command not found: "{ $item }" in bundle "{ $bundle }"
library-catalog-command-name-not-found = command not found: { $name }
library-catalog-bad-item-ref = bad item reference: "{ $ask }" selects a { $kind }, not a { $wanted }
library-catalog-item-syntax = invalid item reference "{ $ask }": { $cause }
library-catalog-item-not-bundle = "{ $ask }" selects one item of a bundle, not the bundle
library-bundle-profile = invalid bundle YAML: profile { $name }: { $cause }

## The config.

library-config-syntax = yaml: { $cause }
library-config-not-a-mapping = the config's root must be a mapping
library-config-unwritable = the config could not be edited in place: { $detail }
library-config-home-only-key-in-project-layer = { $key } cannot be set in a project's config ({ $path }): { $reason }
library-config-home-only-key-in-project-layer-fix = set it in the home config: `ctxloom config set { $key } <value> --home`, or edit the home config.yaml
library-config-layers = the config layers could not be combined: { $cause }
library-config-bad-stamp = the config's schema_version is { $found }, which is not a whole number
library-config-bad-stamp-fix = write schema_version as a whole number, the generation of the file
library-config-too-new = the config is generation { $found }, newer than the { $current } this build reads
library-config-too-new-fix = upgrade ctxloom, or write the file at an older generation
library-config-too-old = the config is generation { $found }, older than the { $oldest } this build migrates
library-config-too-old-fix = stamp the file with `schema_version: { $oldest }` or newer after checking its keys
library-config-auth-ambiguous = { $path } lists { $names } and does not say which credential it is
library-config-auth-ambiguous-fix = write `use: subscription` and put CLAUDE_CODE_OAUTH_TOKEN under `subscription.env` for a subscription token, or `use: api-key` and put ANTHROPIC_API_KEY under `api-key.env` for a metered key; each entry is an env template that names where its value comes from
library-config-unknown-variant = { $path } is { $found }, which is not one of: { $known }
library-config-unknown-variant-fix = use one of the names listed, or declare the variant in its engine adapter
library-profile-not-found-fix = `ctxloom profile list` names every profile you can use

## Skill archives (a zip is adversarial input).

library-archive-nothing-to-pack = skill archive: skill "{ $name }" has no files, so there is nothing to pack — refusing to write an empty archive
library-archive-unrecognized = skill archive: unrecognized format (not a zip)
library-archive-invalid = skill archive: invalid zip: { $detail }
library-archive-repeated = skill archive: the archive lists the same entry name more than once — rejected
library-archive-overlap = skill archive: entries share bytes of the archive — rejected (decompression-bomb guard)
library-archive-encrypted = skill archive: entry "{ $name }" is encrypted
library-archive-method = skill archive: entry "{ $name }" is compressed with method { $method }, which is neither stored nor deflate, the only methods read
library-archive-too-many-entries = skill archive: more than { $max } entries — rejected (entry-count bomb guard)
library-archive-too-big = skill archive: more than { $max } bytes once decompressed — rejected (decompression-bomb guard)
library-archive-absolute = skill archive: entry "{ $name }" has an absolute path — rejected
library-archive-traversal = skill archive: entry "{ $name }" climbs out of the package with ".." — rejected
library-archive-bad-name = skill archive: entry "{ $name }" is not a path a package may hold (an empty segment, a backslash, a NUL or bytes that are not UTF-8) — rejected
library-archive-link = skill archive: entry "{ $name }" is a symbolic link — rejected (no link may exist in a skill)
library-archive-special = skill archive: entry "{ $name }" is a device, FIFO or socket — rejected
library-archive-duplicate = skill archive: entry "{ $name }" appears twice — rejected
library-archive-foreign-top = skill archive: entry "{ $name }" is outside the archive's one top-level directory "{ $top }" — rejected
library-archive-empty = skill archive: empty archive, no top-level skill directory found
library-archive-no-files = skill archive: contained no files under its top-level directory "{ $top }" — rejected
library-archive-checksum = skill archive: entry "{ $name }" does not match its checksum — rejected

library-found-fragment-not-loaded = fragment { $name } failed to load ({ $message }); skipping
library-found-fragment-not-loaded-fix = fix the fragment ref in the referencing profile, or install its bundle (ctxloom deps pull)
library-found-pin-withheld = withholding { $name }@{ $version }: { $message }
library-found-pin-withheld-fix = fix the pinned version in the referencing profile, or ctxloom deps pull
library-found-parent-missing-suggest = profile "{ $profile }": parent { $parent } does not exist; skipping
    .suggestion = { $suggestion }
library-found-parent-missing-suggest-fix = did you mean { $suggestion }? Another bundle's profile is named by its full ref; otherwise create the profile { $parent }, or correct or remove that parent in profile { $profile }
library-found-parent-missing = profile "{ $profile }": parent { $parent } does not exist; skipping
library-found-parent-missing-fix = `ctxloom profile list` names every profile you can use; otherwise create the profile { $parent }, or correct or remove that parent in profile { $profile }
library-found-parent-not-installed = profile "{ $profile }": parent { $parent } not installed; skipping (run `ctxloom deps pull` to install)
library-found-parent-not-installed-fix = ctxloom deps pull
library-found-parent-unreadable = profile "{ $profile }": parent { $parent } failed to load ({ $detail }); skipping
library-found-parent-unreadable-fix = fix or remove the parent profile file
library-found-bundle-not-loaded = failed to load bundle "{ $reference }"; the MCP servers and hooks it ships are not applied: bundle not found: { $reference }
library-found-bundle-not-loaded-fix = run `ctxloom deps pull` or fix the bundle ref, or pass --degraded
library-found-server-name-claimed = MCP server name "{ $name }" is claimed by two different sources: "{ $first }" claimed it first and "{ $second }" also declares it; "{ $second }"'s server is withheld so one bundle's server cannot silently answer for another's declared name
library-found-server-name-claimed-fix = rename the server in one of the two bundles, or exclude it with `exclude_mcp:` in your profile
library-found-bundle-unresolved = skipping unresolved bundle "{ $reference }": { $why }
library-found-template-said = { $message } (fragment "{ $fragment }")
library-found-duplicate-item = "{ $kept }" and "{ $reference }" both name the item { $identity } and carry identical content, so it was assembled once, from the first: both references are valid, and nothing was lost
