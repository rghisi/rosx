#!/usr/bin/env bash
set -u

if [ "$#" -lt 3 ]; then
  echo "usage: plan-table.sh <plan-file> <base-rev> <head-rev>" >&2
  exit 2
fi
plan="$1"
base="$2"
head_rev="$3"

if [ ! -f "${plan}" ]; then
  echo "plan-table: no plan file ${plan}" >&2
  exit 1
fi
impl="${plan%.md}-impl.md"
merge_base="$(git merge-base "${base}" "${head_rev}")" || exit 1

steps="$(grep -E '^#{2,4} (M[0-9]+|V|Step [0-9]+)\b' "${plan}" | sed -E 's/^#+ (M[0-9]+|V|Step [0-9]+).*/\1/' | awk '!seen[$0]++')"
if [ -z "${steps}" ]; then
  echo "plan-table: ${plan} has no M<n>, V or Step <n> headings; build the table by hand" >&2
  exit 1
fi

shas="$(git log --reverse --format=%h "${merge_base}..${head_rev}")"
messages=""
for sha in ${shas}; do
  messages="${messages}${sha}"$'\t'"$(git show -s --format=%s "${sha}")"$'\n'
done

echo "| Step | Commits | In the impl log | Status |"
echo "|---|---|---|---|"
matched=" "
while IFS= read -r step; do
  hits=""
  case "${step}" in
    V) pattern="(^|[^A-Za-z0-9-])V([^A-Za-z0-9]|$)"; grep_flags="E" ;;
    *) pattern="(^|[^A-Za-z0-9])${step}([^A-Za-z0-9]|$)"; grep_flags="iE" ;;
  esac
  while IFS=$'\t' read -r sha message; do
    [ -n "${sha}" ] || continue
    if grep -q"${grep_flags}" "${pattern}" <<<"${message}"; then
      hits="${hits}${hits:+ }${sha}"
      matched="${matched}${sha} "
    fi
  done <<<"${messages}"
  [ -n "${hits}" ] || hits="none"
  if [ ! -f "${impl}" ]; then
    logged="no impl file"
  elif grep -Eq "^#{2,4} ${step}([^A-Za-z0-9]|$)" "${impl}"; then
    logged=yes
  else
    logged=no
  fi
  echo "| ${step} | ${hits} | ${logged} | <judge> |"
done <<<"${steps}"

unmatched=""
for sha in ${shas}; do
  case "${matched}" in
    *" ${sha} "*) ;;
    *) unmatched="${unmatched} ${sha}" ;;
  esac
done
echo
echo "commits that name no plan step:${unmatched:- none}"
[ -f "${impl}" ] || echo "WARNING: ${impl} does not exist"
