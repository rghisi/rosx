#!/usr/bin/env bash
set -u

base_branch="${1:-${RETRO_BASE:-main}}"
base_ref=""
for candidate in "origin/${base_branch}" "${base_branch}"; do
  if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then
    base_ref="${candidate}"
    break
  fi
done
if [ -z "${base_ref}" ]; then
  echo "new-unsafe: no base '${base_branch}' found" >&2
  exit 1
fi
merge_base="$(git merge-base "${base_ref}" HEAD)"

git diff -U0 "${merge_base}" -- '*.rs' | awk '
  /^\+\+\+ b\// { file = substr($0, 7); next }
  /^--- / { next }
  /^@@/ {
    split($3, parts, ",")
    line = substr(parts[1], 2) + 0
    next
  }
  /^\+/ {
    text = substr($0, 2)
    if (text ~ /(^|[^A-Za-z0-9_])unsafe([^A-Za-z0-9_]|$)/) {
      count = gsub(/(^|[^A-Za-z0-9_])unsafe([^A-Za-z0-9_]|$)/, "&", text)
      added += count
      printf "added   %s:%d: %s\n", file, line, substr($0, 2)
    }
    line++
    next
  }
  /^-/ {
    text = substr($0, 2)
    if (text ~ /(^|[^A-Za-z0-9_])unsafe([^A-Za-z0-9_]|$)/) removed++
  }
  END { printf "lines with unsafe: added %d, removed %d (compare with the check-style baseline for the exact token count)\n", added, removed }
'
