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
# but github.com/angzarr-io/angzarr, or at a commit on no `origin` branch of the
# checkout $NEXT_ANGZARR_CHECKOUT (default ~/workspace/angzarr); holds no package
# by path that is neither a member of next/ nor named in next/old-crates.allow;
# and no manifest of next/ depends by path outside next/ on a crate that file
# does not name. With --next, what is IN FORCE when next/ builds is judged as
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

NEXT_FIX = ("next/ pins angzarr by a pushed commit and takes old crates only by path, "
            "named in next/old-crates.allow")

def pushed(sha):
    checkout = os.environ.get("NEXT_ANGZARR_CHECKOUT") or os.path.expanduser("~/workspace/angzarr")
    if not os.path.isdir(checkout):
        return "no angzarr checkout at %s to show it pushed (NEXT_ANGZARR_CHECKOUT)" % checkout
    r = subprocess.run(["git", "-C", checkout, "for-each-ref", "--contains", sha, "refs/remotes/origin"],
                       capture_output=True)
    if r.returncode != 0:
        return "commit %s is not in the checkout %s" % (sha[:12], checkout)
    if not r.stdout.strip():
        return "commit %s is on no origin branch of %s" % (sha[:12], checkout)
    return None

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
        is_az = name.startswith("angzarr") or (source is not None and "angzarr-io/angzarr" in source)
        if source is None:
            if is_az:
                findings.append("next/Cargo.lock: %s is an angzarr by path, not a pushed commit" % name)
            elif name not in members and name not in allow:
                findings.append("next/Cargo.lock: %s is a package by path that is neither a member of next/ nor named in next/old-crates.allow" % name)
            continue
        if not is_az:
            continue
        m = re.fullmatch(r"git\+https://github\.com/angzarr-io/angzarr(?:\.git)?\?rev=([0-9a-f]{40})#([0-9a-f]{40})", source)
        if not m or m.group(1) != m.group(2):
            findings.append("next/Cargo.lock: %s comes from %s, not a full commit of github.com/angzarr-io/angzarr" % (name, source))
            continue
        why = pushed(m.group(1))
        if why:
            findings.append("next/Cargo.lock: %s: %s" % (name, why))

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
        check_in_force()
elif want_next == "next":
    findings.append("--next: next/Cargo.toml is not tracked, there is no second workspace to judge")

if findings:
    print("%d path findings: a dependency path reaches outside the repository, or a local-only cargo config is tracked" % len(findings))
    for f in findings[:38]:
        print(f)
    if len(findings) > 38:
        print("+%d more, see the log" % (len(findings) - 38))
    print("fix: " + FIX)
    if any("next/" in f for f in findings):
        print("next/: " + NEXT_FIX + "; a local angzarr (cargo local-pins, .cargo/local-pins.toml) is for the old side: build next/ where no config of it is in force")
    sys.exit(1)
' "$mode" "$top"
