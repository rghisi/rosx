#!/usr/bin/env bash
set -u

usage() {
  echo "usage: review-context.sh <PR number> <context-dir> [--review <review-id>]" >&2
  exit 2
}

if [ "$#" -lt 2 ]; then
  usage
fi
pr="$1"
dir="$2"
shift 2
review_id=""
if [ "$#" -gt 0 ]; then
  if [ "$#" -ne 2 ] || [ "$1" != "--review" ]; then
    usage
  fi
  review_id="$2"
  case "${review_id}" in
    '' | *[!0-9]*) usage ;;
  esac
fi
mkdir -p "${dir}" || exit 1

repo="$(gh api 'repos/{owner}/{repo}' --jq .full_name)" || exit 1
gh api "repos/${repo}/pulls/${pr}" > "${dir}/pr.json" || exit 1
current_head="$(jq -r '.head.sha // empty' "${dir}/pr.json")"
branch="$(jq -r '.head.ref // empty' "${dir}/pr.json")"
if [ -z "${current_head}" ] || [ -z "${branch}" ]; then
  echo "review-context: the PR response has no head" >&2
  exit 1
fi
printf '%s\n' "${current_head}" > "${dir}/current-head"
printf '%s\n' "${branch}" > "${dir}/branch"
printf '%s\n' "${repo}" > "${dir}/repo"
marker="<!-- pr-review:${current_head} -->"

gh api --paginate "repos/${repo}/pulls/${pr}/reviews?per_page=100" > "${dir}/reviews.pages.json" || exit 1
jq -s '[.[][]]' "${dir}/reviews.pages.json" > "${dir}/reviews.json" || exit 1

if [ -n "${review_id}" ]; then
  jq --argjson id "${review_id}" '[.[] | select(.id == $id)] | last // empty' "${dir}/reviews.json" > "${dir}/review.next.json" || exit 1
else
  jq --arg marker "${marker}" '[.[] | select((.body // "") | contains($marker))] | sort_by([.submitted_at // "", .id]) | last // empty' "${dir}/reviews.json" > "${dir}/review.next.json" || exit 1
  if [ ! -s "${dir}/review.next.json" ] && [ -f "${dir}/context.json" ]; then
    previous_pr="$(jq -r '.pr // empty' "${dir}/context.json")"
    previous_id="$(jq -r '.review_id // empty' "${dir}/context.json")"
    if [ "${previous_pr}" = "${pr}" ] && [ -n "${previous_id}" ]; then
      if jq -e --argjson id "${previous_id}" 'any(.[]; .id == $id)' "${dir}/reviews.json" >/dev/null; then
        jq --argjson id "${previous_id}" '[.[] | select(.id == $id)] | last' "${dir}/reviews.json" > "${dir}/review.next.json" || exit 1
        echo "review-context: resuming review ${previous_id} from ${dir}"
      fi
    fi
  fi
fi
if [ ! -s "${dir}/review.next.json" ]; then
  echo "review-context: no pr-review review found for PR ${pr} at ${current_head}" >&2
  exit 1
fi
mv "${dir}/review.next.json" "${dir}/review.json"
review_id="$(jq -r '.id // empty' "${dir}/review.json")"
if [ -z "${review_id}" ]; then
  echo "review-context: the selected review has no id" >&2
  exit 1
fi
if ! jq -e '.body // "" | contains("<!-- pr-review:")' "${dir}/review.json" >/dev/null; then
  echo "review-context: review ${review_id} was not posted by pr-review" >&2
  exit 1
fi
review_head="$(jq -r '.body // "" | capture("<!-- pr-review:(?<sha>[0-9a-f]{40}) -->").sha // empty' "${dir}/review.json")"
if [ -z "${review_head}" ]; then
  echo "review-context: review ${review_id} has no head marker" >&2
  exit 1
fi
printf '%s\n' "${review_id}" > "${dir}/review-id"
printf '%s\n' "${review_head}" > "${dir}/review-head"
if [ "${review_head}" != "${current_head}" ]; then
  echo "review-context: review ${review_id} names ${review_head}; the PR head is ${current_head}" >&2
fi

gh api --paginate "repos/${repo}/pulls/${pr}/reviews/${review_id}/comments?per_page=100" > "${dir}/comments.pages.json" || exit 1
jq -s '[.[][]] | map(select(.in_reply_to_id == null))' "${dir}/comments.pages.json" > "${dir}/comments.json" || exit 1
gh api --paginate "repos/${repo}/issues/${pr}/comments?per_page=100" > "${dir}/issue-comments.pages.json" || exit 1
jq -s '[.[][]]' "${dir}/issue-comments.pages.json" > "${dir}/issue-comments.json" || exit 1

owner="${repo%%/*}"
name="${repo#*/}"
query='query($owner: String!, $name: String!, $pr: Int!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $pr) {
      reviewThreads(first: 100, after: $cursor) {
        nodes {
          id
          isResolved
          isOutdated
          comments(first: 100) {
            nodes {
              databaseId
              body
              author { login }
            }
          }
        }
        pageInfo { hasNextPage endCursor }
      }
    }
  }
}'
: > "${dir}/threads.jsonl"
cursor=""
pages=0
while :; do
  pages=$((pages + 1))
  if [ "${pages}" -gt 1000 ]; then
    echo "review-context: review-thread pagination did not finish" >&2
    exit 1
  fi
  if [ -z "${cursor}" ]; then
    gh api graphql -f query="${query}" -f owner="${owner}" -f name="${name}" -F pr="${pr}" -F cursor=null > "${dir}/thread-page.json" || exit 1
  else
    gh api graphql -f query="${query}" -f owner="${owner}" -f name="${name}" -F pr="${pr}" -f cursor="${cursor}" > "${dir}/thread-page.json" || exit 1
  fi
  if ! jq -e '((.errors // []) | length) == 0 and .data.repository.pullRequest.reviewThreads != null' "${dir}/thread-page.json" >/dev/null; then
    cat "${dir}/thread-page.json" >&2
    exit 1
  fi
  jq -c '.data.repository.pullRequest.reviewThreads.nodes[]' "${dir}/thread-page.json" >> "${dir}/threads.jsonl" || exit 1
  has_next="$(jq -r '.data.repository.pullRequest.reviewThreads.pageInfo.hasNextPage' "${dir}/thread-page.json")"
  if [ "${has_next}" != "true" ]; then
    break
  fi
  cursor="$(jq -r '.data.repository.pullRequest.reviewThreads.pageInfo.endCursor' "${dir}/thread-page.json")"
  if [ -z "${cursor}" ] || [ "${cursor}" = "null" ]; then
    echo "review-context: the next review-thread page has no cursor" >&2
    exit 1
  fi
done
jq -s '.' "${dir}/threads.jsonl" > "${dir}/threads.json" || exit 1

jq -n --slurpfile comments "${dir}/comments.json" --slurpfile threads "${dir}/threads.json" '
  ($comments[0]) as $cs |
  ($threads[0]) as $ts |
  [$cs[] as $c |
    ($ts[] | select([(.comments.nodes // [])[].databaseId] | index($c.id))) as $t |
    ("<!-- pr-review-check-reply:" + ($c.id | tostring) + " -->") as $marker |
    {
      id: $c.id,
      body: $c.body,
      path: $c.path,
      line: $c.line,
      original_line: $c.original_line,
      side: $c.side,
      commit_id: $c.commit_id,
      thread_id: $t.id,
      is_resolved: $t.isResolved,
      is_outdated: $t.isOutdated,
      answered: ([$t.comments.nodes[] | select((.body // "") | contains($marker))] | length > 0),
      thread_comments: $t.comments.nodes
    }
  ]' > "${dir}/inline.json" || exit 1
comments_count="$(jq length "${dir}/comments.json")"
inline_count="$(jq length "${dir}/inline.json")"
if [ "${comments_count}" -ne "${inline_count}" ]; then
  echo "review-context: ${comments_count} review comments but ${inline_count} review threads; refusing to guess" >&2
  exit 1
fi

jq -r '.body // ""' "${dir}/review.json" > "${dir}/review-body.md"
awk '
  /^## Comments outside the diff$/ { inside = 1; next }
  /^<!-- pr-review:/ { inside = 0 }
  inside { print }
' "${dir}/review-body.md" > "${dir}/summary-findings.md"
summary_marker="<!-- pr-review-check:summary:${review_id}:${review_head} -->"
summary_answered="$(jq --arg marker "${summary_marker}" '[.[] | select((.body // "") | contains($marker))] | length > 0' "${dir}/issue-comments.json")"
printf '%s\n' "${summary_answered}" > "${dir}/summary-answered"

jq -n \
  --arg pr "${pr}" \
  --arg repo "${repo}" \
  --arg branch "${branch}" \
  --arg current_head "${current_head}" \
  --arg review_id "${review_id}" \
  --arg review_head "${review_head}" \
  --arg summary_marker "${summary_marker}" \
  --argjson summary_answered "${summary_answered}" \
  '{pr: $pr, repo: $repo, branch: $branch, current_head: $current_head, review_id: $review_id, review_head: $review_head, summary_marker: $summary_marker, summary_answered: $summary_answered}' \
  > "${dir}/context.json" || exit 1

unresolved="$(jq '[.[] | select(.is_resolved | not)] | length' "${dir}/inline.json")"
answered="$(jq '[.[] | select(.answered)] | length' "${dir}/inline.json")"
echo "review ${review_id} at ${review_head}; PR head ${current_head}"
echo "inline comments: ${inline_count}; unresolved: ${unresolved}; answered: ${answered}"
if [ -n "$(tr -d '[:space:]' < "${dir}/summary-findings.md")" ]; then
  echo "summary findings: present; answered: ${summary_answered}"
else
  echo "summary findings: none"
fi
echo "context directory: ${dir}"
