#!/usr/bin/env sh
# Enforce the ≤300-line file limit on Rust and QML sources.
# Function length is clippy's job (`too-many-lines-threshold = 50`
# in clippy.toml, denied in the lint:* tasks).
#
# Fails closed: a missing directory or a failed `find` is an error,
# never a silent pass. Takes directories to scan; defaults to all
# five crates. (Windows twin: scripts/check-limits.ps1.)
set -eu
max_file=300
if [ "$#" -eq 0 ]; then
  set -- crates apps/gui apps/cli
fi
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT INT TERM
for dir in "$@"; do
  if [ ! -d "$dir" ]; then
    echo "check-limits: not a directory: $dir" >&2
    exit 1
  fi
  find "$dir" \( -name '*.rs' -o -name '*.qml' \) \
    -not -path '*/bin/*' -not -path '*/target/*' >>"$tmp" || {
      echo "check-limits: find failed under $dir" >&2
      exit 1
    }
done
bad=0
sort -u "$tmp" -o "$tmp"
while IFS= read -r f; do
  n=$(wc -l <"$f")
  n=$(printf '%s' "$n" | tr -d '[:space:]')
  if [ "$n" -gt "$max_file" ]; then
    echo "too long ($n > $max_file): $f"
    bad=1
  fi
done <"$tmp"
if [ "$bad" -eq 0 ]; then
  echo "size limits ok"
else
  exit 1
fi
