#!/usr/bin/env bash
set -u

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo "usage: pr-context.sh <PR number> [review-dir]" >&2
  exit 2
fi

pr="$1"
review_dir="${2:-}"
repo="$(gh api 'repos/{owner}/{repo}' --jq .full_name)" || exit 1
json="$(gh api "repos/${repo}/pulls/${pr}")" || exit 1

head_sha="$(jq -r .head.sha <<<"${json}")"
head_ref="$(jq -r .head.ref <<<"${json}")"
base_ref="$(jq -r .base.ref <<<"${json}")"
fork="$(jq -r '.head.repo.full_name != .base.repo.full_name' <<<"${json}")"
body="$(jq -r '.body // ""' <<<"${json}")"

echo "## pull request"
echo "repo: ${repo}"
echo "number: ${pr}"
echo "title: $(jq -r .title <<<"${json}")"
echo "state: $(jq -r .state <<<"${json}") draft=$(jq -r .draft <<<"${json}") merged=$(jq -r .merged <<<"${json}")"
echo "base: ${base_ref}"
echo "head: ${head_ref} @ ${head_sha}"
if [ "${fork}" = "true" ]; then
  echo "fork: yes; read the diff through the API, a fork branch cannot be fetched by name"
fi

echo
echo "## commits"
gh api --paginate "repos/${repo}/pulls/${pr}/commits?per_page=100" \
  --jq '.[] | "\(.sha[0:12]) \(.commit.message | split("\n")[0])"'

echo
echo "## changed files (status, additions, deletions)"
files="$(gh api --paginate "repos/${repo}/pulls/${pr}/files?per_page=100" --jq '.[] | "\(.status)\t+\(.additions)\t-\(.deletions)\t\(.filename)"')"
echo "${files}"

echo
echo "## plan and impl files"
plans="$( { awk -F'\t' '$1 == "added" && $4 ~ /^plans\// { print $4 }' <<<"${files}"; grep -o 'plans/[A-Za-z0-9_./-]*\.md' <<<"${body}"; } | sort -u )"
if [ -z "${plans}" ]; then
  echo "none: the PR adds no file under plans/ and names none in its body; the PR is not plan-driven"
else
  while IFS= read -r plan; do
    if git cat-file -e "${head_sha}:${plan}" 2>/dev/null; then
      echo "${plan} (read it with: git show ${head_sha}:${plan})"
    else
      echo "${plan} (not in the local clone at the head; fetch ${head_ref} first)"
    fi
  done <<<"${plans}"
fi
touched="$(awk -F'\t' '$1 != "added" && $4 ~ /^plans\// { n++ } END { print n + 0 }' <<<"${files}")"
if [ "${touched}" -gt 0 ]; then
  echo "${touched} existing plan file(s) are modified but not named as the plan; treat them as edited documents, not plan sources"
fi

echo
echo "## PR body against .github/pull_request_template.md"
for heading in "What this is" "Commits" "Semantics" "Where reality differed from the plan" "Verification" "Not verified" "Out of scope"; do
  if grep -q "^## ${heading}" <<<"${body}"; then
    echo "present: ${heading}"
  else
    echo "missing: ${heading}"
  fi
done

echo
echo "## CI check runs at the head"
checks="$(gh api "repos/${repo}/commits/${head_sha}/check-runs?per_page=100" --jq '.check_runs[] | "\(.conclusion // .status)\t\(.name)"' 2>/dev/null)"
if [ -n "${checks}" ]; then echo "${checks}"; else echo "none reported"; fi

echo
echo "## earlier reviews of this head"
marker="<!-- pr-review:${head_sha} -->"
if gh api --paginate "repos/${repo}/pulls/${pr}/reviews?per_page=100" --jq '.[].body' | grep -qF "${marker}"; then
  echo "already reviewed: a review with the marker for this head exists; read it and post only what it lacks"
else
  echo "none for this head"
fi

if [ -n "${review_dir}" ]; then
  if [ -d "${review_dir}" ] && [ -n "$(ls -A "${review_dir}")" ]; then
    previous="$(tr -d '[:space:]' < "${review_dir}/head" 2>/dev/null || true)"
    if [ "${previous}" != "${head_sha}" ]; then
      aside="${review_dir%/}.prev-$(date +%Y%m%d%H%M%S)"
      mv "${review_dir}" "${aside}"
      echo
      echo "the review directory held files for another head; moved to ${aside}"
    fi
  fi
  mkdir -p "${review_dir}"
  echo "${head_sha}" > "${review_dir}/head"
  echo
  echo "review directory ${review_dir} created with its head file"
fi
