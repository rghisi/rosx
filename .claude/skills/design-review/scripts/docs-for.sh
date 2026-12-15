#!/usr/bin/env bash
set -u

base_branch="${1:-${RETRO_BASE:-main}}"
head_rev="${2:-}"
root="$(git rev-parse --show-toplevel)"
map="${root}/.claude/skills/design-review/references/subsystem-map.tsv"
checklist="${root}/docs/architecture/design-review-checklist.md"

base_ref=""
for candidate in "origin/${base_branch}" "${base_branch}"; do
  if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then
    base_ref="${candidate}"
    break
  fi
done
if [ -z "${base_ref}" ]; then
  echo "docs-for: no base '${base_branch}' found" >&2
  exit 1
fi
if [ -n "${head_rev}" ]; then
  merge_base="$(git merge-base "${base_ref}" "${head_rev}")"
  changed="$(git diff --name-only "${merge_base}" "${head_rev}" | sort -u)"
else
  merge_base="$(git merge-base "${base_ref}" HEAD)"
  changed="$( { git diff --name-only "${merge_base}"; git ls-files -o --exclude-standard; } | sort -u )"
fi
if [ -z "${changed}" ]; then
  echo "no changed files against ${base_ref}"
  exit 0
fi

docs=""
sections=""
unmatched=""
while IFS= read -r file; do
  hit=0
  while IFS=$'\t' read -r glob doc_list section_list; do
    case "${glob}" in ''|'#'*) continue ;; esac
    # shellcheck disable=SC2053
    if [[ "${file}" == ${glob} ]]; then
      hit=1
      docs="${docs}${doc_list//,/$'\n'}"$'\n'
      sections="${sections}${section_list//,/$'\n'}"$'\n'
    fi
  done < "${map}"
  if [ "${hit}" -eq 0 ]; then
    case "${file}" in
      .claude/*|.github/*|plans/*|docs/*|xtask/*|.gitignore|AGENTS.md|CLAUDE.md|GEMINI.md|README.md|Cargo.lock) ;;
      *) unmatched="${unmatched}${file}"$'\n' ;;
    esac
  fi
done <<<"${changed}"

echo "## architecture docs to read (invariants first)"
sort -u <<<"${docs}" | sed '/^$/d; s|^|docs/architecture/|'

echo
echo "## checklist sections to apply (docs/architecture/design-review-checklist.md)"
for number in $(sort -u <<<"${sections}" | sed '/^$/d'); do
  grep "^## ${number}\. " "${checklist}"
done
echo "always: answer the seven questions in its \"Review questions\" section before you open the PR"

echo
echo "## stop-and-ask triggers by path (confirm each against the real change)"
fired=0
trigger() { echo "- $1"; fired=1; }
grep -qE '^(system|protocol)/' <<<"${changed}" && trigger "system/ or protocol/ changed: an ABI or wire change needs the maintainer's approval first"
grep -qE '(^|/)Cargo\.toml$' <<<"${changed}" && trigger "a Cargo.toml changed: a new third-party dependency needs approval, and a new crate arrow must pass check-arch"
grep -qE '^xtask/arch-rules\.txt$' <<<"${changed}" && trigger "xtask/arch-rules.txt changed: a dependency-arrow change is a design change"
grep -qE '^(arch/x86/x86_32/|arch/x86/x86-bootloader/)' <<<"${changed}" && trigger "x86_32 or bootloader path changed: keep the 486 floor (no FP, no cpuid, atomics up to 32 bits) and run check-isa"
grep -qE '^arch/x86/x86_32/rosx-i486.*\.json$' <<<"${changed}" && trigger "an x86_32 target spec changed: widening the feature floor needs approval"
[ "${fired}" -eq 0 ] && echo "none by path"

if [ -n "${unmatched}" ]; then
  echo
  echo "## changed files with no map entry (no architecture doc applies by path)"
  sed '/^$/d' <<<"${unmatched}"
fi
