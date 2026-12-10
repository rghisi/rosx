#!/usr/bin/env bash
set -u

if [ "$#" -lt 2 ]; then
  echo "usage: update-pr.sh <PR number> <body-file> [base] [--title <title>]" >&2
  exit 2
fi

pr="$1"
body_file="$2"
shift 2
base=main
title=""
if [ "$#" -gt 0 ] && [ "$1" != "--title" ]; then
  base="$1"
  shift
fi
if [ "${1:-}" = "--title" ]; then
  title="${2:?--title needs a value}"
fi
here="$(cd "$(dirname "$0")" && pwd)"

bash "${here}/check-body.sh" "${body_file}" "${base}" || {
  echo "update-pr: the body failed its checks; nothing was updated" >&2
  exit 1
}
repo="$(gh api 'repos/{owner}/{repo}' --jq .full_name)" || exit 1
title_args=()
if [ -n "${title}" ]; then
  title_args=(-f "title=${title}")
fi
gh api -X PATCH "repos/${repo}/pulls/${pr}" -F body=@"${body_file}" ${title_args[@]+"${title_args[@]}"} --jq '"updated \(.html_url) at \(.updated_at)"'
