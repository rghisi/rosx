#!/usr/bin/env bash
set -u

if [ "$#" -lt 1 ]; then
  echo "usage: plan-lint.sh <plan-file> [base]" >&2
  exit 2
fi
plan="$1"
base_branch="${2:-${RETRO_BASE:-main}}"
problems=0
problem() { echo "PROBLEM: $1"; problems=$((problems + 1)); }

if [ ! -f "${plan}" ]; then
  echo "plan-lint: no plan file ${plan}" >&2
  exit 2
fi
case "${plan}" in
  plans/*.md) ;;
  *) problem "the plan is not under plans/" ;;
esac
impl="${plan%.md}-impl.md"

head -n 1 "${plan}" | grep -q '^# ' || problem "line 1 is not a title"
for label in Status Origin "Evidence base" Audience; do
  grep -q "^> \*\*${label}:\*\*" "${plan}" || problem "the header has no '${label}' line"
done
for heading in Goal Today Design Milestones "Out of scope"; do
  grep -q "^## ${heading}\$" "${plan}" || problem "missing section '## ${heading}'"
done
grep -qE '^### M0\b' "${plan}" || problem "missing milestone M0 (characterisation tests)"
grep -qE '^### V\b' "${plan}" || problem "missing milestone V (merge evidence)"

milestones="$(grep -cE '^### (M[0-9]+|V)\b' "${plan}")"
gates="$(grep -cE '^(Gate:|\*\*Done when:\*\*)' "${plan}")"
if [ "${gates}" -lt $((milestones - 1)) ]; then
  problem "${milestones} milestones but only ${gates} 'Gate:' lines; each milestone except V needs one"
fi

sha="$(sed -n 's/^> \*\*Status:\*\*.*main@\([0-9a-f]\{7,40\}\).*/\1/p' "${plan}" | head -n 1)"
if [ -z "${sha}" ]; then
  problem "the Status line names no base as main@<sha>"
elif ! git cat-file -e "${sha}^{commit}" 2>/dev/null; then
  problem "base ${sha} is not a commit in this clone"
fi

if grep -nE '<(Title|slug|sha|date|one-line goal|os|arch|n)>' "${plan}" >/dev/null; then
  problem "placeholder text is left in the plan: $(grep -noE '<(Title|slug|sha|date|one-line goal|os|arch|n)>' "${plan}" | head -n 3 | tr '\n' ' ')"
fi

if [ ! -f "${impl}" ]; then
  problem "no evidence log ${impl} (run new-plan-step/scripts/new-impl.sh)"
else
  grep -q '^## Friction log' "${impl}" || problem "${impl} has no '## Friction log' section"
  grep -q "$(basename "${plan}")" "${impl}" || problem "${impl} does not name its parent plan"
  filled="$(awk '/^## Friction log/ { in_log = 1; next } /^## / { in_log = 0 } in_log && /^[^`>#]* \| .* \| [A-Z-]+ \| / { n++ } END { print n + 0 }' "${impl}")"
  [ "${filled}" -eq 0 ] || problem "${impl} has ${filled} friction entries; a new plan starts with an empty log"
  grep -qE '<(Title|slug|sha|os|arch|n|rustc version)>|<n> cores' "${impl}" && problem "placeholder text is left in ${impl}"
fi

base_ref=""
for candidate in "origin/${base_branch}" "${base_branch}"; do
  if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then base_ref="${candidate}"; break; fi
done
if [ -n "${base_ref}" ]; then
  outside="$(git diff --name-only "$(git merge-base "${base_ref}" HEAD)" HEAD | grep -vE '^(plans/|docs/)' || true)"
  count="$(grep -c . <<<"${outside}")"
  [ -z "${outside}" ] || problem "a plan PR carries no code, but ${count} changed file(s) are outside plans/ and docs/, for example: $(echo "${outside}" | head -n 3 | tr '\n' ' ')"
fi

if [ "${problems}" -gt 0 ]; then
  echo "plan-lint: ${problems} problem(s)"
  exit 1
fi
echo "plan ok: ${plan}"
