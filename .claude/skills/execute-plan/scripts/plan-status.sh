#!/usr/bin/env bash
set -u

if [ "$#" -lt 1 ]; then
  echo "usage: plan-status.sh <plan-file> [base]" >&2
  exit 2
fi
plan="$1"
base="${2:-${RETRO_BASE:-main}}"
here="$(cd "$(dirname "$0")" && pwd)"
impl="${plan%.md}-impl.md"

base_ref=""
for candidate in "origin/${base}" "${base}"; do
  if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then base_ref="${candidate}"; break; fi
done
if [ -z "${base_ref}" ]; then
  echo "plan-status: no base '${base}' found" >&2
  exit 1
fi

table="$(bash "${here}/../../pr-review/scripts/plan-table.sh" "${plan}" "${base_ref}" HEAD)" || exit 1
echo "${table}"
echo

verified=no
if [ -f "${impl}" ] && grep -qE '^(PASS) .* exit=0 head=' "${impl}"; then
  verified=yes
fi

next=""
while IFS='|' read -r _ step hits _; do
  step="$(echo "${step}" | tr -d ' ')"
  hits="$(echo "${hits}" | sed 's/^ *//; s/ *$//')"
  case "${step}" in
    Step | ---* | "") continue ;;
    V) continue ;;
  esac
  if [ "${hits}" = "none" ] && [ -z "${next}" ]; then
    next="${step}"
  fi
done <<<"${table}"

if [ -n "${next}" ]; then
  echo "NEXT: ${next}"
elif [ "${verified}" = "no" ]; then
  echo "NEXT: V (run cargo xtask verify through xtask-verify, then write the verdict lines in ${impl})"
else
  echo "NEXT: finish (the impl log holds a PASS verdict; refresh the PR body, retitle the PR, report)"
fi
