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
  echo "body-skeleton: no base '${base_branch}' found" >&2
  exit 1
fi
merge_base="$(git merge-base "${base_ref}" HEAD)"
root="$(git rev-parse --show-toplevel)"

cat <<'TEXT'
## What this is

<One or two sentences: the plan, issue or goal, and what changes at the highest level. Name the plan file under `plans/` when there is one.>

## Commits

| Commit | Step |
|---|---|
TEXT
git log --reverse --format='| `%h` | %s |' "${merge_base}..HEAD"

cat <<'TEXT'

## Semantics

<Behaviour, contracts and decisions the diff does not make obvious. Name each decision or deferral in `docs/decisions/` or `docs/todo/`.>

TEXT

unsafe_lines="$(bash "${root}/.claude/skills/record-unsafe-or-baseline-raise/scripts/new-unsafe.sh" "${base_branch}" 2>/dev/null | grep '^added' || true)"
if [ -n "${unsafe_lines}" ]; then
  echo "<New \`unsafe\` tokens, each with its reason:>"
  echo
  echo "${unsafe_lines}" | sed 's/^added   /- /'
  echo
fi

cat <<'TEXT'
## Where reality differed from the plan

<Omit this section when nothing differed.>

## Verification

<Exact commands and results. Suite name, head SHA, exit code and elapsed seconds come from the `xtask-verify` verdict.>

TEXT
if ls "${root}/target/suite-logs/"*.log >/dev/null 2>&1; then
  for log in "${root}/target/suite-logs/"*.log; do
    name="$(basename "${log}" .log)"
    echo "- $(bash "${root}/.claude/skills/xtask-verify/scripts/verdict.sh" "${name}" | head -1)"
  done
  echo
fi

cat <<'TEXT'
## Not verified

<What was not run or cannot be shown here, stated plainly.>

## Out of scope

<What the PR leaves unbuilt, and where the follow-up is tracked.>
TEXT
