#!/usr/bin/env bash
set -u

if [ "$#" -lt 2 ]; then
  echo "usage: update-pr.sh <PR number> <body-file> [base]" >&2
  exit 2
fi

pr="$1"
body_file="$2"
base="${3:-main}"
here="$(cd "$(dirname "$0")" && pwd)"

bash "${here}/check-body.sh" "${body_file}" "${base}" || {
  echo "update-pr: the body failed its checks; nothing was updated" >&2
  exit 1
}
repo="$(gh api 'repos/{owner}/{repo}' --jq .full_name)" || exit 1
gh api -X PATCH "repos/${repo}/pulls/${pr}" -F body=@"${body_file}" --jq '"updated \(.html_url) at \(.updated_at)"'
