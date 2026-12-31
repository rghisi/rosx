#!/usr/bin/env bash
set -u

usage() {
  echo "usage: finish-review.sh <PR number> <context-dir> <pushed-head> [--dry-run]" >&2
  exit 2
}

if [ "$#" -lt 3 ]; then
  usage
fi
pr="$1"
dir="$2"
expected_head="$3"
shift 3
dry_run=0
if [ "$#" -gt 0 ]; then
  if [ "$#" -ne 1 ] || [ "$1" != "--dry-run" ]; then
    usage
  fi
  dry_run=1
fi
for required in pr.json review.json inline.json context.json summary-findings.md; do
  if [ ! -f "${dir}/${required}" ]; then
    echo "finish-review: ${dir}/${required} is missing; run review-context.sh" >&2
    exit 2
  fi
done
repo="$(jq -r '.base.repo.full_name // empty' "${dir}/pr.json")"
if [ -z "${repo}" ]; then
  echo "finish-review: the PR response has no repository" >&2
  exit 1
fi
gh api "repos/${repo}/pulls/${pr}" > "${dir}/current-pr.json" || exit 1
current_head="$(jq -r '.head.sha // empty' "${dir}/current-pr.json")"
if [ "${current_head}" != "${expected_head}" ]; then
  echo "finish-review: the PR head is ${current_head}, expected ${expected_head}; nothing was posted or resolved" >&2
  exit 3
fi

summary_needed=false
if [ -n "$(tr -d '[:space:]' < "${dir}/summary-findings.md")" ] && [ "$(jq -r '.summary_answered' "${dir}/context.json")" != "true" ]; then
  summary_needed=true
fi
while IFS= read -r id; do
  entry="$(jq -c --argjson id "${id}" '.[] | select(.id == $id)' "${dir}/inline.json")"
  answered="$(jq -r '.answered' <<<"${entry}")"
  if [ "${answered}" != "true" ] && [ ! -f "${dir}/replies/${id}.md" ]; then
    echo "finish-review: missing reply for comment ${id}; nothing was posted or resolved" >&2
    exit 2
  fi
done < <(jq -r '.[] | select(.is_resolved | not) | .id' "${dir}/inline.json")
if [ "${summary_needed}" = "true" ] && [ ! -f "${dir}/summary-reply.md" ]; then
  echo "finish-review: summary findings need summary-reply.md; nothing was posted or resolved" >&2
  exit 2
fi

work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
resolve_query='mutation($threadId: ID!) {
  resolveReviewThread(input: {threadId: $threadId}) {
    thread { id isResolved }
  }
}'
actions=0
while IFS= read -r entry; do
  id="$(jq -r '.id' <<<"${entry}")"
  thread_id="$(jq -r '.thread_id' <<<"${entry}")"
  answered="$(jq -r '.answered' <<<"${entry}")"
  reply_file="${dir}/replies/${id}.md"
  marker="<!-- pr-review-check-reply:${id} -->"
  if [ "${answered}" != "true" ] && [ -f "${reply_file}" ]; then
    actions=$((actions + 1))
    if [ "${dry_run}" -eq 1 ]; then
      echo "would reply to comment ${id} on thread ${thread_id}"
    else
      {
        cat "${reply_file}"
        printf '\n\n%s\n' "${marker}"
      } > "${work}/reply-${id}.md"
      gh api -X POST "repos/${repo}/pulls/${pr}/comments/${id}/replies" -F body=@"${work}/reply-${id}.md" --jq .html_url >/dev/null || {
        echo "finish-review: could not reply to comment ${id}; the thread was not resolved" >&2
        exit 1
      }
      echo "replied to comment ${id}"
    fi
  fi
  actions=$((actions + 1))
  if [ "${dry_run}" -eq 1 ]; then
    echo "would resolve thread ${thread_id} for comment ${id}"
  else
    gh api graphql -f query="${resolve_query}" -f threadId="${thread_id}" > "${work}/resolve-${id}.json" || {
      echo "finish-review: could not resolve thread ${thread_id} for comment ${id}" >&2
      exit 1
    }
    if ! jq -e '.data.resolveReviewThread.thread.isResolved == true' "${work}/resolve-${id}.json" >/dev/null; then
      cat "${work}/resolve-${id}.json" >&2
      exit 1
    fi
    echo "resolved thread ${thread_id} for comment ${id}"
  fi
done < <(jq -c '.[] | select(.is_resolved | not)' "${dir}/inline.json")

if [ "${summary_needed}" = "true" ]; then
  actions=$((actions + 1))
  summary_marker="$(jq -r '.summary_marker' "${dir}/context.json")"
  if [ "${dry_run}" -eq 1 ]; then
    echo "would post the summary findings reply"
  else
    {
      cat "${dir}/summary-reply.md"
      printf '\n\n%s\n' "${summary_marker}"
    } > "${work}/summary-reply.md"
    gh api -X POST "repos/${repo}/issues/${pr}/comments" -F body=@"${work}/summary-reply.md" --jq .html_url >/dev/null || {
      echo "finish-review: could not post the summary findings reply" >&2
      exit 1
    }
    echo "posted the summary findings reply; summary findings have no review thread to resolve"
  fi
fi

if [ "${actions}" -eq 0 ]; then
  echo "finish-review: no unresolved comments need action"
elif [ "${dry_run}" -eq 1 ]; then
  echo "dry run: no comments were posted or resolved"
else
  echo "finish-review: completed ${actions} action(s) at ${expected_head}"
fi
