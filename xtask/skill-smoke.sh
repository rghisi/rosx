#!/usr/bin/env bash
set -u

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
bash "${skills}/pr-review/scripts/plan-table.sh" plan.md main HEAD > "${work}/table"
grep -q '^| M1 | [0-9a-f]* | no impl file' "${work}/table" || { echo "FAIL plan-table M1"; failures=$((failures + 1)); }
grep -q '^| M2 | none |' "${work}/table" || { echo "FAIL plan-table M2"; failures=$((failures + 1)); }
grep -q '^| V | n/a |' "${work}/table" || { echo "FAIL plan-table V"; failures=$((failures + 1)); }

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

if [ "${failures}" -ne 0 ]; then
  echo "skill-smoke: ${failures} failure(s)"
  exit 1
fi
echo "==> skill-smoke: skill scripts behave on a fixture repository"
