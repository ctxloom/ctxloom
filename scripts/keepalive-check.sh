#!/usr/bin/env bash
# HTTP/2 keepalive is ONE setting for every server and client (owner ruling
# R-stream-liveness, 2026-12-13): a peer that goes silent without closing is
# turned into a closed connection, so what holds a stream open to it learns it
# is gone. The setting is rust-support's `local_record::Keepalive`, and the
# only places a gRPC server or channel is built are rust-support's
# `local_serve::LocalServer` (its `Limits` carry the keepalive, default the
# shared one) and `local_dial::pinned_channel` (which takes it as an argument).
# So, in production code (a `*.test.rs` and a `tests/` directory build servers
# of their own):
#   1. no tonic `Server` / `Endpoint` / `Channel` is built by hand;
#   2. every `pinned_channel(` call passes `Keepalive::default()`;
#   3. every `Limits { .. }` literal keeps the default keepalive
#      (`..Limits::default()`) and sets none of its own.
#
# Usage: keepalive-check.sh [root]   (root defaults to the repository)
set -euo pipefail
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
command -v perl >/dev/null 2>&1 || { echo "FAIL lint-keepalive: perl is not on PATH" >&2; exit 1; }
[ -d crates ] || { echo "ok   lint-keepalive (nothing to scan)"; exit 0; }

files=$(find crates -name '*.rs' -not -name '*.test.rs' -not -path '*/tests/*' | sort)
[ -n "$files" ] || { echo "ok   lint-keepalive (no source to scan)"; exit 0; }

found=0
report() { echo "$1"; found=$((found + 1)); }

while IFS= read -r finding; do
  [ -n "$finding" ] && report "$finding"
done < <(
  # shellcheck disable=SC2086
  perl -0777 -ne '
    my $file = $ARGV;
    my $src = $_;
    # Comments are not code.
    (my $code = $src) =~ s{//[^\n]*}{}g;
    sub line_of { my ($text, $at) = @_; return 1 + (() = substr($text, 0, $at) =~ /\n/g); }
    while ($code =~ /(?:\bServer::builder\s*\(|transport::Server\b|\bEndpoint::(?:from_shared|from_static|new)\s*\(|\bChannel::(?:from_shared|from_static|builder)\s*\()/g) {
      my $m = $&;
      printf "%s:%d: %s: a tonic server or channel built by hand; use local_serve::LocalServer or local_dial::pinned_channel\n", $file, line_of($code, $-[0]), $m;
    }
    while ($code =~ /\bpinned_channel\s*\(/g) {
      my $start = $+[0]; my $depth = 1; my $i = $start;
      while ($depth > 0 && $i < length($code)) {
        my $c = substr($code, $i, 1);
        $depth++ if $c eq "("; $depth-- if $c eq ")";
        $i++;
      }
      my $call = substr($code, $start, $i - $start - 1);
      unless ($call =~ /\bKeepalive::default\(\)\s*,?\s*$/) {
        printf "%s:%d: pinned_channel dialed without the shared Keepalive::default()\n", $file, line_of($code, $-[0]);
      }
    }
    # Only the server library Limits (others are other limits of the same name).
    while ($code =~ /\blocal_serve\b/ && $code =~ /\bLimits\s*\{/g) {
      my $start = $+[0]; my $depth = 1; my $i = $start;
      while ($depth > 0 && $i < length($code)) {
        my $c = substr($code, $i, 1);
        $depth++ if $c eq "{"; $depth-- if $c eq "}";
        $i++;
      }
      my $body = substr($code, $start, $i - $start - 1);
      if ($body =~ /\bkeepalive\s*:/) {
        printf "%s:%d: a server sets its own keepalive; the shared one is the Limits default\n", $file, line_of($code, $-[0]);
      } elsif ($body !~ /\.\.\s*Limits::default\(\)/) {
        printf "%s:%d: Limits built without ..Limits::default(), so without the shared keepalive\n", $file, line_of($code, $-[0]);
      }
    }
  ' $files
)

if [ "$found" -gt 0 ]; then
  echo "FAIL lint-keepalive: $found place(s) build an HTTP/2 server or channel outside the shared keepalive (local_record::Keepalive: LocalServer's Limits default, pinned_channel's argument)" >&2
  exit 1
fi
echo "ok   lint-keepalive (every server and channel carries the shared keepalive)"
