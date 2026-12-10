#!/usr/bin/env bash
set -u

if [ "$#" -lt 1 ]; then
  echo "usage: check-body.sh <body-file> [base]" >&2
  exit 2
fi

body_file="$1"
base_branch="${2:-${RETRO_BASE:-main}}"
base_ref=""
for candidate in "origin/${base_branch}" "${base_branch}"; do
  if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then
    base_ref="${candidate}"
    break
  fi
done
if [ -z "${base_ref}" ]; then
  echo "check-body: no base '${base_branch}' found" >&2
  exit 1
fi
merge_base="$(git merge-base "${base_ref}" HEAD)"
root="$(git rev-parse --show-toplevel)"
problems=0
problem() { echo "PROBLEM: $1"; problems=$((problems + 1)); }

for heading in "What this is" "Commits" "Semantics" "Verification" "Not verified" "Out of scope"; do
  grep -q "^## ${heading}\$" "${body_file}" || problem "missing section: ${heading}"
done

if grep -qE '^<[A-Z].*>$|^<Omit|^<One or two|^<Behaviour|^<Exact|^<What ' "${body_file}"; then
  problem "a template placeholder is still in the body"
fi

in_range="$(git log --format=%h "${merge_base}..HEAD")"
for sha in ${in_range}; do
  grep -q "${sha}" "${body_file}" || problem "commit ${sha} ($(git log -1 --format=%s "${sha}")) is not in the body"
done
for sha in $(grep -oE '`[0-9a-f]{7,12}`' "${body_file}" | tr -d '`' | sort -u); do
  if ! git merge-base --is-ancestor "${sha}" HEAD 2>/dev/null; then
    problem "body names ${sha}, which is not reachable from HEAD (rewritten by a rebase or amend, or unknown here)"
  fi
done

verification="$(awk '/^## Verification/{f=1; next} /^## /{f=0} f' "${body_file}")"
if ! grep -q '`' <<<"${verification}"; then
  problem "Verification names no command in backticks"
fi
if grep -qiE 'no testing needed|tests? pass(ed)?\.?$|all tests pass' <<<"${verification}"; then
  problem "Verification uses a vague phrase; state exact commands and results"
fi

added_unsafe="$(bash "${root}/.claude/skills/record-unsafe-or-baseline-raise/scripts/new-unsafe.sh" "${base_branch}" 2>/dev/null | grep -c '^added' || true)"
if [ "${added_unsafe}" -gt 0 ] && ! grep -qi 'unsafe' "${body_file}"; then
  problem "the diff adds ${added_unsafe} unsafe line(s) and the body does not mention unsafe"
fi

if [ "${problems}" -eq 0 ]; then
  echo "body ok against ${base_ref}..HEAD"
fi
[ "${problems}" -eq 0 ]
