#!/usr/bin/env bash
# Make a global OOM kill take only the runaway process, not the whole systemd
# scope it lives in: `user-oom-policy.sh apply|check|remove`.
#
# Why: a terminal's processes, the ctxloom daemon and every engine it starts
# share the terminal's transient scope. When memory is exhausted and the
# kernel kills one runaway, systemd's default OOMPolicy=stop then stops the
# WHOLE scope (`Failed with result 'oom-kill'`): the terminal, the daemon and
# every session in it. The user manager's own default,
# `DefaultOOMPolicy=continue` (systemd-user.conf(5), systemd 243 and later;
# not used for units with Delegate= on), makes every scope it creates from then
# on lose only the killed process. No ctxloom code is involved, and nothing
# has to start the daemon in a scope of its own: the policy is the scope's.
#
#   apply   write <config home>/systemd/user.conf.d/ctxloom-oom.conf (idempotent);
#           it takes effect when the user manager next starts, or at
#           `systemctl --user daemon-reexec`, which this script does NOT run
#           (it reloads the manager under a live session; yours to choose)
#   check   say what the running user manager's default is; exit 0 only for
#           `continue`
#   remove  delete the drop-in
#
# Environment: XDG_CONFIG_HOME (default: .config in the account's home) names the config home.
# Self-test: scripts/user-oom-policy.selftest.sh.
set -euo pipefail
# The user manager reads the ACCOUNT's config home, not a session's HOME.
account=$(getent passwd "$(id -u)" | cut -d: -f6)
[ -n "${XDG_CONFIG_HOME:-}" ] || [ -n "$account" ] || { echo "FAIL user-oom-policy: the account's home is unknown" >&2; exit 1; }
conf_dir=${XDG_CONFIG_HOME:-$account/.config}/systemd/user.conf.d
conf=$conf_dir/ctxloom-oom.conf
text='# Written by ctxloom'"'"'s scripts/user-oom-policy.sh: a global OOM kill takes the
# killed process only, never the whole scope (terminal, daemon, sessions).
[Manager]
DefaultOOMPolicy=continue'
case "${1:-}" in
    apply)
        if [ -f "$conf" ] && [ "$(cat "$conf")" = "$text" ]; then
            echo "ok   unchanged $conf"
        else
            mkdir -p "$conf_dir"
            printf '%s\n' "$text" > "$conf.new"
            mv -f "$conf.new" "$conf"
            echo "ok   wrote $conf"
        fi
        echo "note takes effect when the user manager restarts, or at: systemctl --user daemon-reexec"
        ;;
    remove)
        rm -f "$conf"
        echo "ok   removed $conf"
        ;;
    check)
        have=$(systemctl --user show -p DefaultOOMPolicy --value 2>/dev/null) || {
            echo "unknown: no systemd user manager answers here (no user bus)"
            exit 2
        }
        if [ "$have" = continue ]; then
            echo "ok   the user manager's DefaultOOMPolicy is continue"
        else
            echo "warn the user manager's DefaultOOMPolicy is ${have:-unknown}: a global OOM kill stops the whole scope of the process killed (run \`just guard-user-oom\`, then \`systemctl --user daemon-reexec\`)"
            exit 1
        fi
        ;;
    *)
        echo "usage: user-oom-policy.sh apply|check|remove" >&2
        exit 2
        ;;
esac
