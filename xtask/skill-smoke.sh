#!/usr/bin/env bash
set -u

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_QUARANTINE_PATH \
  GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR

repo="$(git rev-parse --show-toplevel)"
skills="${repo}/.claude/skills"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
failures=0

expect() {
  local label="$1" want="$2" got="$3"
  if [ "${want}" != "${got}" ]; then
    echo "FAIL ${label}: want ${want}, got ${got}"
    failures=$((failures + 1))
  fi
}

fixture="${work}/fixture"
git init -q -b main "${fixture}"
cd "${fixture}" || exit 1
git config user.email smoke@example.invalid
git config user.name smoke
echo base > file.txt
git add file.txt
git commit -q -m base

run() { bash "${skills}/$1" "${@:2}" > "${work}/out" 2>&1; echo $?; }

expect "suite pass" 0 "$(run xtask-verify/scripts/suite.sh --no-quiet pass true)"
expect "suite fail" 1 "$(run xtask-verify/scripts/suite.sh --no-quiet fail false)"
expect "suite usage" 2 "$(run xtask-verify/scripts/suite.sh --no-quiet onlyname)"
expect "verdict never ran" 3 "$(run xtask-verify/scripts/verdict.sh ghost)"
rm target/suite-logs/pass.end
expect "verdict incomplete" 3 "$(run xtask-verify/scripts/verdict.sh pass)"
grep -q INCOMPLETE "${work}/out" || { echo "FAIL incomplete text"; failures=$((failures + 1)); }
bash "${skills}/xtask-verify/scripts/run-suite.sh" stale true > /dev/null
git commit -q --allow-empty -m moved
bash "${skills}/xtask-verify/scripts/verdict.sh" stale | grep -q STALE-HEAD || { echo "FAIL stale head"; failures=$((failures + 1)); }
expect "rerun refuses a pass" 2 "$(run xtask-verify/scripts/rerun-failed.sh stale --arch x86_64)"
expect "rerun usage" 2 "$(run xtask-verify/scripts/rerun-failed.sh stale)"

git checkout -q -b topic
printf 'fn a() { unsafe { x(); } }\n' > a.rs
git add a.rs
git commit -q -m unsafe
bash "${skills}/record-unsafe-or-baseline-raise/scripts/new-unsafe.sh" main | grep -q 'added   a.rs:1' || { echo "FAIL new-unsafe"; failures=$((failures + 1)); }

printf 'The system must stop. Do not touch the valve.\n' > good.md
printf 'You should not touch the valve, e.g. the big one.\n' > bad.md
expect "ste good" 0 "$(run pr-review/scripts/ste-lint.sh good.md)"
expect "ste bad" 1 "$(run pr-review/scripts/ste-lint.sh bad.md)"

cat > plan.md <<'PLAN'
### M1 — one
### M2 — two
### V — merge
PLAN
git add plan.md
git commit -q -m "M1 first step"
git commit -q --allow-empty -m "Polish the docs" -m "The behaviour M2 builds on lands here."
bash "${skills}/pr-review/scripts/plan-table.sh" plan.md main HEAD > "${work}/table"
grep -q '^| M1 | [0-9a-f]* | no impl file' "${work}/table" || { echo "FAIL plan-table M1"; failures=$((failures + 1)); }
grep -q '^| M2 | none |' "${work}/table" || { echo "FAIL plan-table M2"; failures=$((failures + 1)); }
grep -q '^| V | none |' "${work}/table" || { echo "FAIL plan-table V"; failures=$((failures + 1)); }
git commit -q --allow-empty -m "Fix the RISC-V console input"
bash "${skills}/pr-review/scripts/plan-table.sh" plan.md main HEAD | grep -q '^| V | none |' || { echo "FAIL plan-table RISC-V"; failures=$((failures + 1)); }
git commit -q --allow-empty -m "V record the verdict"
bash "${skills}/pr-review/scripts/plan-table.sh" plan.md main HEAD | grep -q '^| V | [0-9a-f]* |' || { echo "FAIL plan-table V hit"; failures=$((failures + 1)); }

mkdir -p plans
printf '## Friction log\n\n## Other\n' > plans/s-impl.md
expect "friction ok" 0 "$(run retro/scripts/friction.sh s M1 "event | with pipe" ENV-TRAP "1 round")"
expect "friction bad class" 1 "$(run retro/scripts/friction.sh s M1 event NOPE 0)"
grep -q '^M1 | event | with pipe | ENV-TRAP | 1 round$' plans/s-impl.md || { echo "FAIL friction line"; failures=$((failures + 1)); }
expect "recurrence reads it" 0 "$(PLANS_DIR=plans run retro/scripts/recurrence.sh ENV-TRAP)"
grep -q 'plans with a matching entry: 1' "${work}/out" || { echo "FAIL recurrence count"; failures=$((failures + 1)); }

bash "${skills}/record-unsafe-or-baseline-raise/scripts/new-unsafe.sh" --block main | grep -q '^- `a.rs:1` — <reason>' || { echo "FAIL unsafe block"; failures=$((failures + 1)); }
expect "unsafe check unrecorded" 1 "$(run record-unsafe-or-baseline-raise/scripts/new-unsafe.sh --check plans/s-impl.md main)"
echo "a.rs: the reason" >> plans/s-impl.md
expect "unsafe check recorded" 0 "$(run record-unsafe-or-baseline-raise/scripts/new-unsafe.sh --check plans/s-impl.md main)"

git checkout -q main
git checkout -q -b feature-branch
sha="$(git rev-parse --short main)"
mkdir -p plans
cat > plans/feat.md <<PLAN
# Feat — goal

> **Status:** proposed. Written 2026-12-10 against \`main@${sha}\`.
> **Origin:** smoke.
> **Evidence base:** smoke.
> **Audience:** an agent.

## Goal

A.

## Today

Nothing. **Unverified:** a claim.

## Design

D.

## Milestones

### M0 — pin
Gate: \`cargo xtask check\`.

### M1 — change
Gate: \`cargo xtask check\`.

### V — merge evidence
Verify.

## Out of scope

Nothing.
PLAN
printf '# Feat — implementation evidence log\n\nParent document: `plans/feat.md`.\n\n## Friction log\n\nFormat.\n' > plans/feat-impl.md
git add plans
git commit -q -m "Add the plan"
expect "plan-lint good" 0 "$(run plan-feature/scripts/plan-lint.sh plans/feat.md main)"
sed -i 's/^### V — merge evidence$/### W — other/' plans/feat.md
expect "plan-lint missing V" 1 "$(run plan-feature/scripts/plan-lint.sh plans/feat.md main)"
sed -i 's/^### W — other$/### V — merge evidence/' plans/feat.md
printf 'x | y | TASK | 0\n' >> plans/feat-impl.md
expect "plan-lint filled friction log" 1 "$(run plan-feature/scripts/plan-lint.sh plans/feat.md main)"
git checkout -q plans/feat-impl.md 2>/dev/null || true
echo code > code.rs
git add code.rs
git commit -q -m "Add code"
expect "plan-lint code in a plan PR" 1 "$(run plan-feature/scripts/plan-lint.sh plans/feat.md main)"

expect "plan-branch keeps a branch" 0 "$(run plan-feature/scripts/plan-branch.sh feat)"
grep -q 'keeping feature-branch' "${work}/out" || { echo "FAIL plan-branch keep"; failures=$((failures + 1)); }
expect "plan-branch bad slug" 2 "$(run plan-feature/scripts/plan-branch.sh Bad_Slug)"
expect "open-plan-pr bad title" 1 "$(run plan-feature/scripts/open-plan-pr.sh "Add a thing" body.md)"

expect "plan-status runs" 0 "$(run execute-plan/scripts/plan-status.sh plans/feat.md main)"
tail -n 1 "${work}/out" | grep -q '^NEXT: M0$' || { echo "FAIL plan-status first"; failures=$((failures + 1)); }
git commit -q --allow-empty -m "M0 pin the behaviour"
bash "${skills}/execute-plan/scripts/plan-status.sh" plans/feat.md main | tail -n 1 | grep -q '^NEXT: M1$' || { echo "FAIL plan-status M1"; failures=$((failures + 1)); }
git commit -q --allow-empty -m "M1 change it"
bash "${skills}/execute-plan/scripts/plan-status.sh" plans/feat.md main | tail -n 1 | grep -q '^NEXT: V' || { echo "FAIL plan-status V"; failures=$((failures + 1)); }
echo "PASS verify exit=0 head=abc123 seconds=1" >> plans/feat-impl.md
bash "${skills}/execute-plan/scripts/plan-status.sh" plans/feat.md main | tail -n 1 | grep -q '^NEXT: finish' || { echo "FAIL plan-status finish"; failures=$((failures + 1)); }

if [ "${failures}" -ne 0 ]; then
  echo "skill-smoke: ${failures} failure(s)"
  exit 1
fi
echo "==> skill-smoke: skill scripts behave on a fixture repository"
