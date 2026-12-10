#!/usr/bin/env bash
set -u

mode=list
impl=""
case "${1:-}" in
  --block) mode=block; shift ;;
  --check)
    mode=check
    impl="${2:?--check needs an impl file}"
    shift 2
    ;;
esac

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

report="$(git diff -U0 "${merge_base}" -- '*.rs' | awk '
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
      printf "ADDED\t%s\t%d\t%s\n", file, line, substr($0, 2)
    }
    line++
    next
  }
  /^-/ {
    text = substr($0, 2)
    if (text ~ /(^|[^A-Za-z0-9_])unsafe([^A-Za-z0-9_]|$)/) removed++
  }
  END { printf "SUMMARY\t%d\t%d\n", added, removed }
')"

case "${mode}" in
  list)
    awk -F'\t' '
      $1 == "ADDED" { printf "added   %s:%d: %s\n", $2, $3, $4 }
      $1 == "SUMMARY" { printf "lines with unsafe: added %d, removed %d (compare with the check-style baseline for the exact token count)\n", $2, $3 }
    ' <<<"${report}"
    ;;
  block)
    awk -F'\t' '
      $1 == "ADDED" { printf "- `%s:%d` — <reason>\n", $2, $3 }
      $1 == "SUMMARY" { printf "\nlines with unsafe: added %d, removed %d\n", $2, $3 }
    ' <<<"${report}"
    ;;
  check)
    missing=0
    while IFS=$'\t' read -r kind file line _; do
      [ "${kind}" = "ADDED" ] || continue
      if ! grep -qF "${file}" "${impl}"; then
        echo "UNRECORDED ${file}:${line} is not named in ${impl}"
        missing=$((missing + 1))
      fi
    done <<<"${report}"
    if [ "${missing}" -gt 0 ]; then
      exit 1
    fi
    echo "every file with an added unsafe line is named in ${impl}"
    ;;
esac
