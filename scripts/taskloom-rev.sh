#!/usr/bin/env bash
# The taskloom ctxloom is built against: `<repository URL> <rev>`, read from
# TOP's Cargo.lock (the crates ctxloom links, project-registry among them).
# The `taskloom` program ctxloom runs must be built at the same rev: both read
# the one project registry (`<home>/projects/index.yaml`), and a program older
# than the library refuses the schema the library writes.
#
# Refused (exit 1): a lock pinning no taskloom by git rev (a local patch
# points it at a checkout) or pinning it at more than one.
# Usage: taskloom-rev.sh TOP
set -euo pipefail
top=${1:?usage: taskloom-rev.sh TOP}
pins=$(sed -n 's|^source = "git+\(https://github.com/ctxloom/taskloom\)?rev=[0-9a-f]*#\([0-9a-f]*\)"$|\1 \2|p' "$top/Cargo.lock" | sort -u)
case "$(printf '%s' "$pins" | grep -c .)" in
    1) echo "$pins" ;;
    0) echo "FAIL taskloom rev: $top/Cargo.lock pins no taskloom by git rev (a local patch?)" >&2; exit 1 ;;
    *) echo "FAIL taskloom rev: $top/Cargo.lock pins taskloom at more than one rev: $(echo $pins)" >&2; exit 1 ;;
esac
