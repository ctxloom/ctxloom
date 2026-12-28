#!/usr/bin/env bash
# No dependency reaches outside the repository by path. A `path = "..."` in a
# dependency table ([dependencies], [dev-dependencies], [build-dependencies],
# [workspace.dependencies], [target.*.*dependencies], [patch.*], [replace]) of
# a tracked Cargo.toml or .cargo/*.toml, or a `paths = [...]` override, that is
# absolute or climbs out of the repository root once normalized, is refused: a
# path to a sibling checkout builds on one machine only. Local co-development
# is `cargo local-pins`: the gitignored .cargo/local-pins.toml, included by the
# gitignored .cargo/config.toml; a tracked .cargo/config.toml, .cargo/config or
# .cargo/local-pins.toml is refused too.
#
# It judges the INDEX (the staged content, or the commit once committed), never
# the working copy. Paths in a Cargo.toml are relative to its directory; those
# in a .cargo file are relative to the directory holding .cargo (cargo's rule).
#
# Limits: a symlink inside the repository that points outside is not followed;
# a path assembled any other way than a TOML string is not seen; a line number
# is found by text search of the path's value, so it is the first such line.
#
# The second workspace, next/ (when next/Cargo.toml is tracked), is judged too,
# from the index: its Cargo.lock holds no angzarr that is a path, from anywhere
# but github.com/angzarr-io (angzarr, angzarr-project) by full commit (a package cargo fetched from
# there by commit, with nothing patched, can only be pushed: no checkout of angzarr
# is looked at); holds no package
# by path that is neither a member of next/ nor named in next/old-crates.allow;
# and no manifest of next/ depends by path outside next/ on a crate that file
# does not name. A crate of next/ that does depend on an old crate is judged by
# role as well: the old crate's role is where it lies in the root
# (crates/<ring>/<role>/<crate>), and the table is next/arch-rules.toml's (its
# roles, its @classes, its dev_checked: a dev edge is judged only for those),
# so an edge to the old workspace has the same rule as an edge within next/
# (arch-lint reads one workspace and cannot see it). An edge the owner admitted
# is an [[edge]] (from, to, optional kind, reason) of next/old-edges.toml; one
# that no refused edge uses is stale and fails. Only with --next, which is
# what the gate of next/ runs. With --next, what is IN FORCE when next/ builds is judged as
# well, from the working copy: no cargo config cargo reads for next/ (next/.cargo
# and every directory above it, and $CARGO_HOME) holds a [patch] or `paths`,
# directly or through an `include`. That is how a local angzarr (`cargo
# local-pins`, .cargo/local-pins.toml) would reach next/, which the old side is
# free to use. `just next-build`, `next-test` and `next-lint` run it with --next.
#
# Usage: path-deps-check.sh [--next] [root]   (root defaults to the repository)
# Silent on a pass; on a failure the first line is the summary, then a line
# per finding; exit 1.
set -euo pipefail
mode=
if [ "${1:-}" = --next ]; then mode=next; shift; fi
top=${1:-$(git rev-parse --show-toplevel)}
exec python3 -I -c '
import os, posixpath, re, subprocess, sys, tomllib

want_next = sys.argv[1]
root = sys.argv[2]
FIX = ("use the git dependency pinned by full commit; keep local paths in the "
       "gitignored .cargo/local-pins.toml (cargo local-pins)")

def git(*args):
    return subprocess.run(["git", "-C", root, *args], check=True,
                          capture_output=True).stdout

staged = git("ls-files", "-z", "--stage").decode().split("\0")
entries = {}
for rec in staged:
    if not rec:
        continue
    meta, path = rec.split("\t", 1)
    mode, blob, _ = meta.split()
    if mode in ("100644", "100755"):
        entries[path] = blob

findings = []
next_docs = {}

def blob_text(path):
    return git("cat-file", "blob", entries[path]).decode("utf-8", "replace")

def is_cargo_config(path):
    parts = path.split("/")
    return (len(parts) >= 2 and parts[-2] == ".cargo"
            and (parts[-1] in ("config", "config.toml", "local-pins.toml")))

def outside(base, value):
    if not isinstance(value, str):
        return False
    if value.startswith("/") or value.startswith("\\") or value.startswith("~") \
            or (len(value) > 1 and value[1] == ":"):
        return True
    joined = posixpath.normpath(posixpath.join(base, value))
    return joined == ".." or joined.startswith("../")

def dep_tables(doc):
    for key in ("dependencies", "dev-dependencies", "build-dependencies"):
        if isinstance(doc.get(key), dict):
            yield key, doc[key]
    ws = doc.get("workspace")
    if isinstance(ws, dict) and isinstance(ws.get("dependencies"), dict):
        yield "workspace.dependencies", ws["dependencies"]
    tg = doc.get("target")
    if isinstance(tg, dict):
        for cfg, sub in tg.items():
            if isinstance(sub, dict):
                for name, t in dep_tables(sub):
                    yield "target." + cfg + "." + name, t
    pt = doc.get("patch")
    if isinstance(pt, dict):
        for src, t in pt.items():
            if isinstance(t, dict):
                yield "patch." + src, t
    if isinstance(doc.get("replace"), dict):
        yield "replace", doc["replace"]

def line_of(text, value):
    for n, line in enumerate(text.splitlines(), 1):
        s = line.lstrip()
        if s.startswith("#"):
            continue
        if ("\"" + value + "\"") in line or ("\x27" + value + "\x27") in line:
            return n
    return 0

def report(path, text, table, name, value):
    n = line_of(text, value)
    findings.append("%s:%s: [%s] %s -> %s" % (path, n or "?", table, name, value))

for path, blob in sorted(entries.items()):
    base_name = path.rsplit("/", 1)[-1]
    if is_cargo_config(path):
        findings.append("%s: a cargo config is local-only and is never tracked" % path)
    is_manifest = base_name == "Cargo.toml"
    in_cargo_dir = "/.cargo/" in "/" + path and path.endswith(".toml") \
        and ".cargo" in path.split("/")[:-1]
    if not (is_manifest or in_cargo_dir):
        continue
    text = subprocess.run(["git", "-C", root, "cat-file", "blob", blob], check=True,
                          capture_output=True).stdout.decode("utf-8", "replace")
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        findings.append("%s: does not parse (%s); it cannot be checked" % (path, e))
        continue
    if is_manifest and path.startswith("next/"):
        next_docs[path] = doc
    d = posixpath.dirname(path)
    base = d if is_manifest else posixpath.dirname(d)
    for table, deps in dep_tables(doc):
        for name, dep in deps.items():
            if isinstance(dep, dict) and "path" in dep and outside(base, dep["path"]):
                report(path, text, table, name, dep["path"])
    if not is_manifest and isinstance(doc.get("paths"), list):
        for p in doc["paths"]:
            if outside(base, p):
                report(path, text, "paths", "paths", p)

NEXT_FIX = ("next/ pins angzarr by a full commit of github.com/angzarr-io/angzarr and takes old crates only by path, "
            "named in next/old-crates.allow")

def check_next():
    if "next/Cargo.toml" not in entries:
        return
    allow = set()
    if "next/old-crates.allow" in entries:
        for line in blob_text("next/old-crates.allow").splitlines():
            line = line.strip()
            if line and not line.startswith("#"):
                allow.add(line)
    members = set()
    for doc in next_docs.values():
        pkg = doc.get("package")
        if isinstance(pkg, dict) and isinstance(pkg.get("name"), str):
            members.add(pkg["name"])
    # A dependency by path that leaves next/ names an old crate that is listed.
    for path, doc in sorted(next_docs.items()):
        base = posixpath.dirname(path)
        for table, deps in dep_tables(doc):
            for name, dep in deps.items():
                if not (isinstance(dep, dict) and isinstance(dep.get("path"), str)):
                    continue
                target = posixpath.normpath(posixpath.join(base, dep["path"]))
                if target == "next" or target.startswith("next/") or outside(base, dep["path"]):
                    continue
                crate = dep.get("package", name)
                if crate not in allow:
                    findings.append("%s: [%s] %s -> %s: an old crate not named in next/old-crates.allow" % (path, table, name, dep["path"]))
    if "next/Cargo.lock" not in entries:
        return
    try:
        lock = tomllib.loads(blob_text("next/Cargo.lock"))
    except tomllib.TOMLDecodeError as e:
        findings.append("next/Cargo.lock: does not parse (%s); it cannot be checked" % e)
        return
    for p in lock.get("package", []):
        name, source = p.get("name", "?"), p.get("source")
        is_az = name.startswith("angzarr") or (source is not None and "github.com/angzarr-io/" in source)
        if source is None:
            if is_az:
                findings.append("next/Cargo.lock: %s is an angzarr by path, not a pushed commit" % name)
            elif name not in members and name not in allow:
                findings.append("next/Cargo.lock: %s is a package by path that is neither a member of next/ nor named in next/old-crates.allow" % name)
            continue
        if not is_az:
            continue
        m = re.fullmatch(r"git\+https://github\.com/angzarr-io/[A-Za-z0-9_.-]+?(?:\.git)?\?rev=([0-9a-f]{40})#([0-9a-f]{40})", source)
        if not m or m.group(1) != m.group(2):
            findings.append("next/Cargo.lock: %s comes from %s, not a full commit of a repository of github.com/angzarr-io" % (name, source))
            continue

def glob_re(pattern):
    return re.compile("".join(".*" if c == "*" else re.escape(c) for c in pattern) + "\\Z")

def permitted(allow_list, classes, role, crate):
    for entry in allow_list:
        if entry.startswith("@"):
            if any(glob_re(g).match(crate) for g in classes.get(entry[1:], [])):
                return True
        elif glob_re(entry).match(role):
            return True
    return False

def check_old_edges():
    ws = next_docs.get("next/Cargo.toml", {}).get("workspace", {})
    ws_deps = ws.get("dependencies", {}) if isinstance(ws, dict) else {}
    edges = []  # (manifest, source role, kind, dep name, old crate, old role, member)
    for path, doc in sorted(next_docs.items()):
        m = re.fullmatch(r"next/crates/([^/]+/[^/]+)/[^/]+/Cargo\.toml", path)
        if not m:
            continue
        base = posixpath.dirname(path)
        tables = [("normal", doc.get("dependencies")), ("build", doc.get("build-dependencies")),
                  ("dev", doc.get("dev-dependencies"))]
        for cfg in (doc.get("target") or {}).values():
            if isinstance(cfg, dict):
                tables += [("normal", cfg.get("dependencies")), ("build", cfg.get("build-dependencies")),
                           ("dev", cfg.get("dev-dependencies"))]
        for kind, deps in tables:
            for name, dep in (deps or {}).items():
                if not isinstance(dep, dict):
                    continue
                where, spec = base, dep
                if dep.get("workspace") is True:
                    where, spec = "next", ws_deps.get(name)
                if not (isinstance(spec, dict) and isinstance(spec.get("path"), str)):
                    continue
                target = posixpath.normpath(posixpath.join(where, spec["path"]))
                if target == "next" or target.startswith("next/") or outside(where, spec["path"]):
                    continue
                crate = spec.get("package", dep.get("package", name))
                t = target.split("/")
                role = "/".join(t[1:3]) if len(t) == 4 and t[0] == "crates" else None
                edges.append((path, m.group(1), kind, name, crate, role, doc.get("package", {}).get("name")))
    admitted = []
    if "next/old-edges.toml" in entries:
        try:
            listed = tomllib.loads(blob_text("next/old-edges.toml")).get("edge", [])
        except tomllib.TOMLDecodeError as e:
            findings.append("next/old-edges.toml: does not parse (%s); the admitted edges cannot be read" % e)
            listed = []
        for entry in listed:
            if all(isinstance(entry.get(k), str) and entry[k] for k in ("from", "to", "reason")):
                admitted.append([entry, False])
            else:
                findings.append("next/old-edges.toml: an [[edge]] needs from, to and a reason: %s" % entry)
    if not edges:
        for entry, _ in admitted:
            findings.append("next/old-edges.toml: stale, no edge of %s to %s" % (entry["from"], entry["to"]))
        return
    if "next/arch-rules.toml" not in entries:
        findings.append("next/arch-rules.toml: not tracked, so the edges to the old workspace cannot be judged by role")
        return
    try:
        rules = tomllib.loads(blob_text("next/arch-rules.toml"))
    except tomllib.TOMLDecodeError as e:
        findings.append("next/arch-rules.toml: does not parse (%s); the edges to the old workspace cannot be judged" % e)
        return
    roles, classes = rules.get("roles", {}), rules.get("classes", {})
    dev_checked = rules.get("dev_checked", [])
    for path, src_role, kind, name, crate, role, member in edges:
        if kind == "dev" and src_role not in dev_checked:
            continue
        if role is not None and src_role in roles and not permitted(roles[src_role].get("allow", []), classes, role, crate):
            hit = [a for a in admitted if a[0]["from"] == member and a[0]["to"] == crate and a[0].get("kind", kind) == kind]
            if hit:
                for a in hit:
                    a[1] = True
                continue
        label = "%s: [%s-dependencies] %s -> the old crate %s" % (path, kind, name, crate)
        if role is None:
            findings.append("%s: it does not lie at crates/<ring>/<role>/<crate> of the root, so its role is unknown" % label)
        elif src_role not in roles:
            findings.append("%s (%s): %s has no rule in next/arch-rules.toml" % (label, role, src_role))
        elif not permitted(roles[src_role].get("allow", []), classes, role, crate):
            findings.append("%s (%s): refused for %s: %s" % (label, role, src_role, roles[src_role].get("rule", "no reason given")))
    for entry, used in admitted:
        if not used:
            findings.append("next/old-edges.toml: stale, no refused edge of %s to %s" % (entry["from"], entry["to"]))

def config_files(start):
    seen, out = set(), []
    d = os.path.realpath(start)
    homes = []
    while True:
        homes.append(os.path.join(d, ".cargo"))
        if os.path.dirname(d) == d:
            break
        d = os.path.dirname(d)
    cargo_home = os.environ.get("CARGO_HOME") or os.path.join(os.path.expanduser("~"), ".cargo")
    homes.append(os.path.realpath(cargo_home))
    for h in homes:
        for n in ("config.toml", "config"):
            f = os.path.join(h, n)
            if f not in seen and os.path.isfile(f):
                seen.add(f)
                out.append(f)
    return out

def judge_config(path, depth=0):
    try:
        with open(path, "rb") as fh:
            doc = tomllib.load(fh)
    except (OSError, tomllib.TOMLDecodeError) as e:
        findings.append("%s: cannot be read (%s); it cannot be checked" % (path, e))
        return
    for key in ("patch", "paths", "replace"):
        if key in doc:
            findings.append("%s: [%s] is in force for next/, which builds on pushed pins only" % (path, key))
    incs = doc.get("include", [])
    for inc in incs if isinstance(incs, list) else []:
        target = inc.get("path") if isinstance(inc, dict) else inc
        if isinstance(target, str) and depth < 8:
            target = os.path.join(os.path.dirname(path), target)
            if os.path.isfile(target):
                judge_config(target, depth + 1)

def check_in_force():
    for f in config_files(os.path.join(root, "next")):
        judge_config(f)

if "next/Cargo.toml" in entries:
    check_next()
    if want_next == "next":
        check_old_edges()
        check_in_force()
elif want_next == "next":
    findings.append("--next: next/Cargo.toml is not tracked, there is no second workspace to judge")

if findings:
    print("%d path findings: a dependency path reaches outside the repository, or a local-only cargo config is tracked" % len(findings))
    for f in findings[:38]:
        print(f)
    if len(findings) > 38:
        print("+%d more, see the log" % (len(findings) - 38))
    if any(": refused for " in f or " has no rule in " in f for f in findings):
        print("an edge to an old crate: pass the trait or function in from the composition root, or move the test to where it may name both; the table is next/arch-rules.toml, admitted only in next/old-edges.toml, with its reason")
    print("fix: " + FIX)
    if any("next/" in f for f in findings):
        print("next/: " + NEXT_FIX + "; a local angzarr (cargo local-pins, .cargo/local-pins.toml) is for the old side: build next/ where no config of it is in force")
    sys.exit(1)
' "$mode" "$top"
