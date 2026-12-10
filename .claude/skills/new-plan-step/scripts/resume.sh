#!/usr/bin/env bash
set -u

if [ "$#" -lt 1 ]; then
  echo "usage: resume.sh <PR number|branch> [base]" >&2
  exit 2
fi
target="$1"
base_branch="${2:-${RETRO_BASE:-main}}"
root="$(git rev-parse --show-toplevel)"
cd "${root}" || exit 2

if [[ "${target}" =~ ^[0-9]+$ ]]; then
  repo="$(git remote get-url origin | sed -E 's#(git@github.com:|https://github.com/|.*/git/)##; s#\.git$##')"
  branch="$(gh api "repos/${repo}/pulls/${target}" --jq '.head.ref')" || {
    echo "resume: cannot read PR ${target}" >&2
    exit 1
  }
else
  branch="${target}"
fi

git fetch origin "${branch}" "${base_branch}" >/dev/null 2>&1 || {
  echo "resume: cannot fetch origin ${branch}" >&2
  exit 1
}
if [ -n "$(git status --porcelain)" ]; then
  echo "resume: the tree has uncommitted changes; commit or stash them first" >&2
  exit 1
fi
if [ "$(git rev-parse --abbrev-ref HEAD)" != "${branch}" ]; then
  git checkout -B "${branch}" "origin/${branch}" >/dev/null 2>&1 || {
    echo "resume: cannot check out ${branch}" >&2
    exit 1
  }
fi

head_sha="$(git rev-parse HEAD)"
remote_sha="$(git rev-parse "origin/${branch}")"
echo "branch: ${branch}"
echo "head: ${head_sha:0:12}"
if [ "${head_sha}" != "${remote_sha}" ]; then
  if git merge-base --is-ancestor "${head_sha}" "${remote_sha}"; then
    git merge --ff-only "origin/${branch}" >/dev/null && echo "fast-forwarded to origin/${branch}"
    head_sha="$(git rev-parse HEAD)"
  else
    echo "WARNING: local ${branch} has commits that origin/${branch} lacks, or the branches diverged"
  fi
fi

merge_base="$(git merge-base "origin/${base_branch}" HEAD)"
echo "base: ${base_branch}@$(git rev-parse --short "${merge_base}")"
echo "commits on the branch: $(git rev-list --count "${merge_base}..HEAD")"

plans="$(git diff --name-only --diff-filter=A "${merge_base}" HEAD -- 'plans/*.md' | sort -u)"
if [ -z "${plans}" ]; then
  echo "plan: none added on this branch (not plan-driven, or the plan is on the base; name it yourself)"
else
  echo "plan files:"
  printf '  %s\n' ${plans}
  for plan in ${plans}; do
    case "${plan}" in
      *-impl.md) ;;
      *) [ -f "${plan%.md}-impl.md" ] || echo "WARNING: ${plan} has no ${plan%.md}-impl.md (run new-impl.sh)" ;;
    esac
  done
fi

echo "--- docs that apply to the change so far ---"
bash "${root}/.claude/skills/design-review/scripts/docs-for.sh" "${base_branch}"
