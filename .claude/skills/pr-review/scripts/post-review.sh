#!/usr/bin/env bash
set -u

usage() {
  echo "usage: post-review.sh <PR number> <review-dir> [--dry-run] [--footer-file <file>]" >&2
  exit 2
}

[ "$#" -ge 2 ] || usage
pr="$1"
dir="$2"
shift 2
dry_run=0
footer_file=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --dry-run) dry_run=1 ;;
    --footer-file) shift; footer_file="${1:-}" ;;
    *) usage ;;
  esac
  shift
done

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

for required in head summary.md; do
  if [ ! -f "${dir}/${required}" ]; then
    echo "post-review: ${dir}/${required} is missing; run pr-context.sh with the review directory" >&2
    exit 2
  fi
done

comments=()
while IFS= read -r file; do
  comments+=("${file}")
done < <(find "${dir}" -maxdepth 1 -name '[0-9]*.md' | sort)

lint_files=("${dir}/summary.md")
for file in "${comments[@]}"; do
  location="$(head -n 1 "${file}")"
  case "${location}" in
    *:[0-9]*) ;;
    *) echo "post-review: first line of ${file} must be <path>:<line>, found: ${location}" >&2; exit 2 ;;
  esac
  body="${work}/$(basename "${file}")"
  tail -n +2 "${file}" > "${body}"
  lint_files+=("${body}")
done

if ! lint_output="$(bash "${here}/ste-lint.sh" "${lint_files[@]}")"; then
  echo "${lint_output}"
  echo "post-review: STE errors; rewrite the comments and run again. Nothing was posted." >&2
  exit 1
fi
[ -n "${lint_output}" ] && echo "${lint_output}"

repo="$(gh api 'repos/{owner}/{repo}' --jq .full_name)" || exit 1
reviewed_head="$(tr -d '[:space:]' < "${dir}/head")"
current_head="$(gh api "repos/${repo}/pulls/${pr}" --jq .head.sha)" || exit 1
if [ "${reviewed_head}" != "${current_head}" ]; then
  echo "post-review: the PR head moved from ${reviewed_head} to ${current_head}; review the new head. Nothing was posted." >&2
  exit 3
fi

marker="<!-- pr-review:${current_head} -->"
if gh api --paginate "repos/${repo}/pulls/${pr}/reviews?per_page=100" --jq '.[].body' | grep -qF "${marker}"; then
  echo "post-review: this head already has a review with the marker. Nothing was posted." >&2
  exit 4
fi

gh api --paginate "repos/${repo}/pulls/${pr}/files?per_page=100" \
  --jq '.[] | select(.patch != null) | "FILE\t\(.filename)", .patch' \
  | awk '
      /^FILE\t/ { file = substr($0, 6); next }
      /^@@/ { match($0, /\+[0-9]+/); line = substr($0, RSTART + 1, RLENGTH - 1) + 0; next }
      /^\\/ { next }
      /^-/ { next }
      { printf "%s\t%d\n", file, line; line++ }
    ' > "${work}/valid-lines"

: > "${work}/inline.jsonl"
outside=""
for file in "${comments[@]}"; do
  location="$(head -n 1 "${file}")"
  path="${location%:*}"
  line="${location##*:}"
  if grep -qxF "$(printf '%s\t%s' "${path}" "${line}")" "${work}/valid-lines"; then
    jq -cn --arg path "${path}" --argjson line "${line}" --rawfile body "${work}/$(basename "${file}")" \
      '{path: $path, line: $line, side: "RIGHT", body: $body}' >> "${work}/inline.jsonl"
  else
    outside="${outside}"$'\n'"**${location}**"$'\n\n'"$(tail -n +2 "${file}")"$'\n'
  fi
done

summary="$(cat "${dir}/summary.md")"
if [ -n "${outside}" ]; then
  summary="${summary}

## Comments outside the diff
${outside}"
fi
summary="${summary}

${marker}"
if [ -n "${footer_file}" ]; then
  summary="${summary}

$(cat "${footer_file}")"
fi

jq -s --arg commit "${current_head}" --arg body "${summary}" \
  '{commit_id: $commit, event: "COMMENT", body: $body, comments: .}' "${work}/inline.jsonl" > "${dir}/payload.json"

inline_count="$(wc -l < "${work}/inline.jsonl" | tr -d ' ')"
echo "review for ${repo}#${pr} at ${current_head}: ${inline_count} inline comment(s), event COMMENT"
if [ "${dry_run}" -eq 1 ]; then
  echo "dry run: payload written to ${dir}/payload.json; nothing was posted"
  exit 0
fi

url="$(gh api -X POST "repos/${repo}/pulls/${pr}/reviews" --input "${dir}/payload.json" --jq .html_url)" || {
  echo "post-review: the API call failed; the payload is in ${dir}/payload.json" >&2
  exit 1
}
echo "posted: ${url}"
