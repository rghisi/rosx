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
mkdir -p xtask/container
cat > xtask/container/run.sh <<'SH'
#!/usr/bin/env bash
echo container-wrapper-ran
SH
expect "suite wrapper skips quiet" 0 "$(run xtask-verify/scripts/suite.sh --wait 0 wrapper bash xtask/container/run.sh)"
grep -q container-wrapper-ran "${fixture}/target/suite-logs/wrapper.log" || { echo "FAIL wrapper command"; failures=$((failures + 1)); }
if grep -q '^quiet:' "${work}/out"; then
  echo "FAIL wrapper quiet check"
  failures=$((failures + 1))
fi
expect "suite env wrapper skips quiet" 0 "$(run xtask-verify/scripts/suite.sh --wait 0 env-wrapper env ROSX_ARCH=x86_64 bash xtask/container/run.sh)"
grep -q container-wrapper-ran "${fixture}/target/suite-logs/env-wrapper.log" || { echo "FAIL env wrapper command"; failures=$((failures + 1)); }
if grep -q '^quiet:' "${work}/out"; then
  echo "FAIL env wrapper quiet check"
  failures=$((failures + 1))
fi
rm -rf xtask
mkdir -p "${work}/wrapper-repo/xtask/container" "${work}/wrapper-bin" "${work}/wrapper-tmp"
git init -q -b main "${work}/wrapper-repo"
cp "${repo}/xtask/container/run.sh" "${work}/wrapper-repo/xtask/container/run.sh"
cat > "${work}/wrapper-repo/xtask/container/build.sh" <<'SH'
#!/usr/bin/env bash
if [ "${1:-}" = --tag ]; then
  printf '%s\n' rosx-test:stub
fi
SH
cat > "${work}/wrapper-bin/podman" <<'SH'
#!/usr/bin/env bash
set -u
printf '%s\n' "$*" >> "${PODMAN_LOG}"
case "${1:-}" in
  image)
    exit 0
    ;;
  ps)
    case "$*" in
      *org.rosx.test.run=*) printf 'stub-id\n' ;;
    esac
    ;;
  run)
    printf '%s\n' "$*" > "${PODMAN_RUN_LOG}"
    cidfile=
    while [ "$#" -gt 0 ]; do
      if [ "$1" = --cidfile ]; then
        cidfile="$2"
        shift 2
      else
        shift
      fi
    done
    if [ -n "${cidfile}" ]; then
      printf 'stub-id\n' > "${cidfile}"
    fi
    ;;
esac
exit 0
SH
chmod +x "${work}/wrapper-bin/podman"
wrapper_case() {
  local name="$1" arch="$2"
  shift 2
  : > "${work}/${name}.log"
  : > "${work}/${name}.run"
  (
    cd "${work}/wrapper-repo" || exit 1
    PATH="${work}/wrapper-bin:${PATH}" TMPDIR="${work}/wrapper-tmp" \
      PODMAN_LOG="${work}/${name}.log" PODMAN_RUN_LOG="${work}/${name}.run" \
      ROSX_ARCH="${arch}" ROSX_QEMU_ACCEL=kvm ROSX_QEMU_ICOUNT=1 \
      ROSX_PCSX_REDUX=/host/pcsx ROSX_TEST_CONTAINERS=1 \
      bash xtask/container/run.sh "$@"
  ) > "${work}/${name}.out" 2>&1
  expect "wrapper ${name}" 0 "$?"
}
wrapper_absent() {
  local name="$1" pattern="$2"
  if grep -q -e "${pattern}" "${work}/${name}.run"; then
    echo "FAIL wrapper ${name} contains ${pattern}"
    failures=$((failures + 1))
  fi
}
wrapper_present() {
  local name="$1" pattern="$2"
  if ! grep -q -e "${pattern}" "${work}/${name}.run"; then
    echo "FAIL wrapper ${name} missing ${pattern}"
    failures=$((failures + 1))
  fi
}
wrapper_dropped() {
  local name="$1"
  shift
  local count output knob
  count="$(grep -c '^container wrapper: dropping QEMU knobs:' "${work}/${name}.out")"
  if [ "${count}" -ne 1 ]; then
    echo "FAIL wrapper ${name} dropped-knob line count: ${count}"
    failures=$((failures + 1))
    return
  fi
  output="$(grep '^container wrapper: dropping QEMU knobs:' "${work}/${name}.out")"
  for knob in "$@"; do
    case "${output}" in
      *"${knob}"*) ;;
      *)
        echo "FAIL wrapper ${name} dropped-knob line lacks ${knob}"
        failures=$((failures + 1))
        ;;
    esac
  done
}
wrapper_case verify-psx x86_64 cargo xtask verify psx
wrapper_absent verify-psx 'ROSX_QEMU_'
wrapper_absent verify-psx 'ROSX_PCSX_REDUX'
wrapper_case verify-all x86_64 cargo xtask verify all
wrapper_absent verify-all 'ROSX_QEMU_'
wrapper_case verify-x86 psx cargo xtask verify x86_64
wrapper_present verify-x86 '--env ROSX_QEMU_ACCEL=tcg'
wrapper_case test-psx psx cargo xtask test
wrapper_absent test-psx 'ROSX_QEMU_'
wrapper_case direct-test-psx psx cargo test -p tests-integration
wrapper_absent direct-test-psx 'ROSX_QEMU_'
wrapper_case env-test-psx x86_64 env ROSX_ARCH=psx cargo xtask test
wrapper_absent env-test-psx 'ROSX_QEMU_'
wrapper_case env-test-x86 psx env ROSX_ARCH=x86_64 cargo test -p tests-integration
wrapper_present env-test-x86 '--env ROSX_QEMU_ACCEL=tcg'
wrapper_case unknown-command x86_64 cargo xtask unknown
wrapper_absent unknown-command 'ROSX_QEMU_'
wrapper_case unknown-kvm x86_64 --kvm timeout 900 cargo test
wrapper_absent unknown-kvm 'ROSX_QEMU_'
wrapper_dropped unknown-kvm ROSX_QEMU_ACCEL ROSX_QEMU_ICOUNT
wrapper_case run-psx x86_64 cargo xtask run psx
wrapper_absent run-psx 'ROSX_QEMU_'
wrapper_case run-x86 x86_64 cargo xtask run x86_64
wrapper_present run-x86 '--env ROSX_QEMU_ACCEL=tcg'
if grep -q '^ps -a' "${work}/verify-psx.log"; then
  echo "FAIL wrapper startup used podman ps -a"
  failures=$((failures + 1))
fi
if ! grep -q '^ps --filter label=org.rosx.test.run=' "${work}/verify-psx.log"; then
  echo "FAIL wrapper startup did not query the running label"
  failures=$((failures + 1))
fi
expect "verdict never ran" 3 "$(run xtask-verify/scripts/verdict.sh ghost)"
rm target/suite-logs/pass.end
expect "verdict incomplete" 3 "$(run xtask-verify/scripts/verdict.sh pass)"
grep -q INCOMPLETE "${work}/out" || { echo "FAIL incomplete text"; failures=$((failures + 1)); }
bash "${skills}/xtask-verify/scripts/run-suite.sh" scoped bash -c 'echo "==> verify scope: ran gate, x86_64; left to CI: x86_32"' > /dev/null
bash "${skills}/xtask-verify/scripts/verdict.sh" scoped > "${work}/out"
expect "verdict scope" "==> verify scope: ran gate, x86_64; left to CI: x86_32" "$(sed -n '2p' "${work}/out")"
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

mkdir -p "${work}/bin"
cat > "${work}/bin/gh" <<'GH'
#!/usr/bin/env bash
set -u
printf '%s\n' "$*" >> "${FAKE_GH_LOG:-/dev/null}"
if [ "${1:-}" = "api" ] && [ "${2:-}" = "graphql" ]; then
  case "$*" in
    *resolveReviewThread*)
      printf '%s\n' '{"data":{"resolveReviewThread":{"thread":{"id":"T1","isResolved":true}}}}'
      ;;
    *)
      printf '%s\n' '{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":[{"id":"T1","isResolved":false,"isOutdated":false,"comments":{"nodes":[{"databaseId":101,"body":"**Required.** Fix inline.","author":{"login":"bot"}}]}},{"id":"T2","isResolved":true,"isOutdated":false,"comments":{"nodes":[{"databaseId":102,"body":"**Note.** Done.","author":{"login":"bot"}}]}}],"pageInfo":{"hasNextPage":false,"endCursor":null}}}}}}'
      ;;
  esac
  exit 0
fi
[ "${1:-}" = "api" ] || exit 2
shift
method=GET
if [ "${1:-}" = "-X" ]; then
  method="$2"
  shift 2
fi
if [ "${1:-}" = "--paginate" ]; then
  shift
fi
endpoint="${1:-}"
pr_json='{"number":7,"head":{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","ref":"topic"},"base":{"repo":{"full_name":"owner/repo"}}}'
case "${method}:${endpoint}" in
  "GET:repos/{owner}/{repo}")
    printf '%s\n' 'owner/repo'
    ;;
  "GET:repos/owner/repo/pulls/7")
    printf '%s\n' "${pr_json}"
    ;;
  "GET:repos/owner/repo/pulls/7/reviews?per_page=100")
    printf '%s\n' '[{"id":10,"submitted_at":"2026-01-01T00:00:00Z","body":"<!-- pr-review:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb -->"},{"id":11,"submitted_at":"2026-01-02T00:00:00Z","body":"## Review\n\n## Comments outside the diff\n\n**Required.** Fix the summary.\n\n<!-- pr-review:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa -->"}]'
    ;;
  "GET:repos/owner/repo/pulls/7/reviews/11/comments?per_page=100")
    printf '%s\n' '[{"id":101,"in_reply_to_id":null,"body":"**Required.** Fix inline.","path":"file.txt","line":1,"original_line":1,"side":"RIGHT","commit_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},{"id":102,"in_reply_to_id":null,"body":"**Note.** Done.","path":"file.txt","line":2,"original_line":2,"side":"RIGHT","commit_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]'
    ;;
  "GET:repos/owner/repo/issues/7/comments?per_page=100")
    printf '%s\n' '[]'
    ;;
  "POST:repos/owner/repo/pulls/7/comments/101/replies")
    printf '%s\n' '{"html_url":"https://example.invalid/reply"}'
    ;;
  "POST:repos/owner/repo/issues/7/comments")
    printf '%s\n' '{"html_url":"https://example.invalid/summary"}'
    ;;
  *)
    echo "fake gh: unexpected ${method} ${endpoint}" >&2
    exit 1
    ;;
esac
GH
chmod +x "${work}/bin/gh"
export PATH="${work}/bin:${PATH}"
export FAKE_GH_LOG="${work}/gh.log"
: > "${FAKE_GH_LOG}"
expect "review context" 0 "$(run pr-review-check/scripts/review-context.sh 7 "${work}/context")"
grep -q 'inline comments: 2; unresolved: 1; answered: 0' "${work}/out" || { echo "FAIL review context counts"; failures=$((failures + 1)); }
grep -q 'summary findings: present; answered: false' "${work}/out" || { echo "FAIL review context summary"; failures=$((failures + 1)); }
expect "finish head mismatch" 3 "$(run pr-review-check/scripts/finish-review.sh 7 "${work}/context" bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb --dry-run)"
expect "finish missing reply" 2 "$(run pr-review-check/scripts/finish-review.sh 7 "${work}/context" aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa --dry-run)"
mkdir -p "${work}/context/replies"
printf 'Fixed in `ccccccc`; `cargo xtask check` passed.\n' > "${work}/context/replies/101.md"
printf 'Addressed the summary finding in `ccccccc`.\n' > "${work}/context/summary-reply.md"
expect "finish dry run" 0 "$(run pr-review-check/scripts/finish-review.sh 7 "${work}/context" aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa --dry-run)"
grep -q 'would reply to comment 101' "${work}/out" || { echo "FAIL finish dry-run reply"; failures=$((failures + 1)); }
grep -q 'would resolve thread T1' "${work}/out" || { echo "FAIL finish dry-run resolve"; failures=$((failures + 1)); }
: > "${FAKE_GH_LOG}"
expect "finish posts" 0 "$(run pr-review-check/scripts/finish-review.sh 7 "${work}/context" aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa)"
grep -q 'POST repos/owner/repo/pulls/7/comments/101/replies' "${FAKE_GH_LOG}" || { echo "FAIL finish reply request"; failures=$((failures + 1)); }
grep -q 'resolveReviewThread' "${FAKE_GH_LOG}" || { echo "FAIL finish resolve request"; failures=$((failures + 1)); }
grep -q 'POST repos/owner/repo/issues/7/comments' "${FAKE_GH_LOG}" || { echo "FAIL finish summary request"; failures=$((failures + 1)); }

if [ "${failures}" -ne 0 ]; then
  echo "skill-smoke: ${failures} failure(s)"
  exit 1
fi
echo "==> skill-smoke: skill scripts behave on a fixture repository"
