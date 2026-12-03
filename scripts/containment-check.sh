#!/usr/bin/env bash
# The containment gate (design containerization r11, section 7): the container
# boundary is a type and a dependency first, text second, and this check holds
# the text. Rules:
#   G1 dependency: only ctxloom-compose lists container-runtime (any dependency
#      table of a crate's Cargo.toml); container-runtime does not list
#      run-launcher.
#   G2 engine names: `(?i)\b(podman|docker|wsl)` in a Rust string literal or
#      identifier, and in user-facing text (Fluent messages, Markdown docs).
#      Only container-runtime, container-application and container-cli may
#      name an engine (owner ruling 2026-12-02).
#   G3 axis words: the literals `container-rootless`/`container-rootful`, and a
#      runtime compared with a string literal or matched on its string form.
#   G4 variants: `Runtime::Container|Host`, `Ownership::Rootless|Rootful`.
#   G5 decide: `isolation_axes::decide` called or imported.
#   G6 strict zone: any G2-G5 hit, or the types ContainerLauncher, MountTable
#      or ContainerSpec, in crates/adapters/driven/engine-*,
#      crates/adapters/driving/* (but container-cli) or run-launcher's
#      src/launch.rs. NO allowance covers production code there.
#   G7 seal key: the names `CTXLOOM_SEAL_KEY` and `CTXLOOM_SEAL_KEY_PREVIOUS`
#      (any Rust string containing them, and user-facing text). The project's
#      `.env` is no key source and a project has one key: nothing outside test
#      code and fixtures spells the names, and there is no allowance for it.
#   G9 root flags: `--privileged`, `--cap-add`, `--device`, `--security-opt`,
#      `--userns`, `docker.sock`, `podman.sock` as literals.
# The Rust rules are ast-grep's (scripts/containment-rules/); comments are not
# scanned, and code under `#[cfg(test)]`/`#[cfg(any(test, ..))]` is test code.
#   G10 one place spawns: inside container-runtime, `Command::new`,
#      `Spec::new` and `.spawn(` only in exec.rs; no allowance.
# G8, G11, G12 land with the files they govern (r11 7.2-7.3).
#
# Scanned: crates/**/*.rs, crates/**/Cargo.toml, and as user-facing text
# crates/**/*.ftl, README.md and docs/**/*.md but for docs/reviews, docs/plans
# and docs/decisions (dated records). Agent prompts and other Markdown are not
# user-facing text and are not scanned.
#
# An allow entry is `<path pattern> | <rules> | <why>`. The pattern is a glob
# whose `*` also matches `/`; <rules> is a comma-separated list of rule ids
# (G1, G2, ...) or `*`. It covers every hit of those rules in the paths it
# matches. An entry fails when it has no why, names an unknown rule or G6,
# matches no existing file, or covers no hit, so the list only shrinks. A
# `why` starting `test:` exempts test code, fixtures or features by path; only
# such an entry may cover a hit in the strict zone.
#
# Usage: containment-check.sh [root]   (root defaults to the repository)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"

command -v ast-grep >/dev/null 2>&1 || {
  echo "FAIL lint-containment: ast-grep is not on PATH (cargo install ast-grep)" >&2
  exit 1
}

python3 -I - "$here/containment-rules/sgconfig.yml" <<'PY'
import fnmatch, json, os, re, subprocess, sys, tomllib

config = sys.argv[1]
ALLOW = "scripts/containment-allow.txt"
RULES = {"G1", "G2", "G3", "G4", "G5", "G6", "G7", "G9", "G10", "G8b"}
ENGINE = re.compile(r"(?i)\b(podman|docker|wsl)")
ZONE = ("crates/adapters/driven/engine-*", "crates/adapters/driving/*", "crates/*/run-launcher/src/launch.rs")
ZONE_OUT = ("crates/adapters/driving/container-cli/*",)
ZONED = {"G2", "G3", "G4", "G5", "G6"}
SPAWN_CRATE = "crates/adapters/driven/container-runtime/"
SPAWN_OK = ("exec.rs", ".test.rs")
MAPS_OK = "crates/root/compose/ctxloom-compose/src/project_maps.rs"
MAPS_TEST = (".test.rs", "_test_support.rs")


def fail(msg):
    print(f"FAIL lint-containment: {msg}", file=sys.stderr)
    sys.exit(1)


def files():
    roots = [r for r in ("crates", "docs") if os.path.isdir(r)]
    for root in roots:
        for dirpath, dirs, names in os.walk(root):
            dirs[:] = [d for d in dirs if d not in ("target", ".git")]
            for name in names:
                yield os.path.join(dirpath, name).replace(os.sep, "/")
    if os.path.isfile("README.md"):
        yield "README.md"


def in_zone(path):
    return any(fnmatch.fnmatchcase(path, z) for z in ZONE) and not any(
        fnmatch.fnmatchcase(path, z) for z in ZONE_OUT
    )


RECORDS = ("docs/reviews/", "docs/plans/", "docs/decisions/")


def is_user_text(path):
    if path.endswith(".ftl"):
        return path.startswith("crates/")
    if not path.endswith(".md"):
        return False
    return path == "README.md" or (path.startswith("docs/") and not path.startswith(RECORDS))


all_files = sorted(set(files()))
hits = []  # (rule id, display rule, file, line, text)

# G2-G7, G9 in Rust: ast-grep.
if os.path.isdir("crates"):
    out = subprocess.run(
        ["ast-grep", "scan", "--config", config, "--json=stream", "crates"],
        capture_output=True, text=True,
    )
    if out.returncode not in (0, 1):
        fail(f"ast-grep failed: {out.stderr.strip()}")
    for row in out.stdout.splitlines():
        m = json.loads(row)
        rule = m["ruleId"].split("-", 1)[0]
        hits.append((rule, m["ruleId"], m["file"], m["range"]["start"]["line"] + 1, " ".join(m["text"].split())))

# G1: dependency edges.
for path in all_files:
    if not path.endswith("/Cargo.toml"):
        continue
    with open(path, "rb") as f:
        manifest = tomllib.load(f)
    name = manifest.get("package", {}).get("name", "")
    tables = [manifest.get(k, {}) for k in ("dependencies", "dev-dependencies", "build-dependencies")]
    for target in manifest.get("target", {}).values():
        tables += [target.get(k, {}) for k in ("dependencies", "dev-dependencies", "build-dependencies")]
    deps = {d for t in tables for d in t}
    if "container-runtime" in deps and name != "ctxloom-compose":
        hits.append(("G1", "G1-dependency", path, 1, f"{name} lists container-runtime"))
    if name == "container-runtime" and "run-launcher" in deps:
        hits.append(("G1", "G1-dependency", path, 1, "container-runtime lists run-launcher"))

# G2 in user-facing text.
for path in all_files:
    if not is_user_text(path):
        continue
    with open(path, encoding="utf-8", errors="replace") as f:
        for i, line in enumerate(f, 1):
            if ENGINE.search(line):
                hits.append(("G2", "G2-engine-name", path, i, " ".join(line.split())))
            if "CTXLOOM_SEAL_KEY" in line:
                hits.append(("G7", "G7-seal-key-name", path, i, " ".join(line.split())))

# G6: the strict zone. A G2-G5 hit there becomes G6; a container type outside it is none.
judged = []
for rule, rid, path, line, text in hits:
    zone = in_zone(path)
    if rule == "G6" and not zone:
        continue
    if rule == "G8b" and (path == MAPS_OK or path.endswith(MAPS_TEST)):
        continue
    if rule == "G10" and not (path.startswith(SPAWN_CRATE) and not path.endswith(SPAWN_OK)):
        continue
    if zone and rule in ZONED:
        rule, rid = "G6", rid if rid.startswith("G6") else f"G6 ({rid})"
    judged.append((rule, rid, path, line, text))

# The allow file.
entries = []
if os.path.isfile(ALLOW):
    for raw in open(ALLOW, encoding="utf-8"):
        entry = raw.strip()
        if not entry or entry.startswith("#"):
            continue
        parts = [p.strip() for p in entry.split("|", 2)]
        if len(parts) != 3 or not all(parts):
            fail(f"{ALLOW}: an entry needs a path pattern, its rules and why: {entry}")
        pattern, rules, why = parts
        ids = {r.strip() for r in rules.split(",")}
        if ids != {"*"} and not ids <= RULES:
            fail(f"{ALLOW}: unknown rule in '{rules}' (known: {', '.join(sorted(RULES))} or *): {entry}")
        if "G6" in ids:
            fail(f"{ALLOW}: G6, the strict zone, takes no allowance: {entry}")
        if "G10" in ids:
            fail(f"{ALLOW}: G10, the one place that spawns, takes no allowance: {entry}")
        if "G8b" in ids:
            fail(f"{ALLOW}: G8b, the one place that builds a user map, takes no allowance: {entry}")
        if not any(fnmatch.fnmatchcase(p, pattern) for p in all_files):
            fail(f"{ALLOW}: the pattern names no existing file or crate: {entry}")
        entries.append({"pattern": pattern, "ids": ids, "test": why.startswith("test:"), "used": 0, "text": entry})

found, zone_allowed = [], []
for rule, rid, path, line, text in judged:
    allowed = False
    for e in entries:
        if rule in ("G10", "G8b"):
            break
        if not fnmatch.fnmatchcase(path, e["pattern"]):
            continue
        if rule == "G6":
            if e["test"]:
                e["used"] += 1
                allowed = True
            elif e["ids"] == {"*"} or ZONED & e["ids"]:
                zone_allowed.append(f"{path}:{line}: {rid}: covered by '{e['text']}'")
            continue
        if rule == "G7" and not e["test"]:
            continue  # the seal-key names take an allowance for test paths alone
        if e["ids"] == {"*"} or rule in e["ids"]:
            e["used"] += 1
            allowed = True
    if not allowed:
        found.append(f"{path}:{line}: {rid}: {text}")

for f in found:
    print(f)
for z in zone_allowed:
    print(z)
stale = [e for e in entries if e["used"] == 0]
for e in stale:
    print(f"FAIL lint-containment: stale entry in {ALLOW} (it covers nothing): {e['text']}", file=sys.stderr)
if zone_allowed:
    print(f"FAIL lint-containment: {len(zone_allowed)} allowance(s) cover the strict zone (G6), which takes none: move the code out of the zone", file=sys.stderr)
if found:
    print(f"FAIL lint-containment: {len(found)} hit(s) outside the container boundary; move the word or type behind it (r11 section 7), or list a path in {ALLOW} with why", file=sys.stderr)
if found or stale or zone_allowed:
    sys.exit(1)
tests = sum(e["used"] for e in entries if e["test"])
print(f"ok   lint-containment ({sum(e['used'] for e in entries) - tests} allowed, {tests} in test code, listed in {ALLOW})")
PY
