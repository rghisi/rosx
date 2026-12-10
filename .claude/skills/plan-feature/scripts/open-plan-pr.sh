#!/usr/bin/env bash
set -u

draft=false
if [ "${1:-}" = "--draft" ]; then
  draft=true
  shift
fi
if [ "$#" -lt 2 ]; then
  echo "usage: open-plan-pr.sh [--draft] <title> <body-file> [base]" >&2
  exit 2
fi
title="$1"
body_file="$2"
base="${3:-main}"
here="$(cd "$(dirname "$0")" && pwd)"

case "${title}" in
  "Plan "*) ;;
  *) echo "open-plan-pr: a plan PR title starts with 'Plan '" >&2; exit 1 ;;
esac
branch="$(git rev-parse --abbrev-ref HEAD)"
case "${branch}" in
  main | HEAD) echo "open-plan-pr: do not open a PR from ${branch}" >&2; exit 1 ;;
esac
git fetch -q origin "${branch}" 2>/dev/null
if [ "$(git rev-parse HEAD)" != "$(git rev-parse "origin/${branch}" 2>/dev/null)" ]; then
  echo "open-plan-pr: push ${branch} first; origin does not hold HEAD" >&2
  exit 1
fi
bash "${here}/../../pr-description/scripts/check-body.sh" "${body_file}" "${base}" || {
  echo "open-plan-pr: the body failed its checks; no PR was created" >&2
  exit 1
}
repo="$(gh api 'repos/{owner}/{repo}' --jq .full_name)" || exit 1
owner="${repo%%/*}"
existing="$(gh api "repos/${repo}/pulls?head=${owner}:${branch}&state=open" --jq '.[0].html_url // empty')"
if [ -n "${existing}" ]; then
  echo "open-plan-pr: ${branch} already has a PR: ${existing}" >&2
  exit 1
fi
gh api -X POST "repos/${repo}/pulls" -f title="${title}" -f head="${branch}" -f base="${base}" \
  -F draft="${draft}" -F body=@"${body_file}" --jq '"created \(.html_url)"'
