#!/usr/bin/env bash
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: new-impl.sh <slug> <title>" >&2
  exit 2
fi

slug="$1"
title="$2"
root="$(git rev-parse --show-toplevel)"
target="${root}/plans/${slug}-impl.md"
template="${root}/.claude/skills/new-plan-step/references/impl-template.md"

if [ -e "${target}" ]; then
  echo "new-impl: ${target} exists" >&2
  exit 1
fi

base_branch="${RETRO_BASE:-main}"
base="$(git rev-parse --short "$(git merge-base "origin/${base_branch}" HEAD 2>/dev/null || git merge-base "${base_branch}" HEAD)")"
toolchain="$(rustc -V 2>/dev/null || echo unknown)"
host="$(uname -s) $(uname -m)"

sed \
  -e "s|<Title>|${title}|" \
  -e "s|<slug>|${slug}|" \
  -e "s|main@<sha>|${base_branch}@${base}|" \
  -e "s|<os> <arch>|${host}|" \
  -e "s|<n> cores|$(nproc) cores|" \
  -e "s|<rustc version>|${toolchain}|" \
  "${template}" > "${target}"
echo "wrote ${target}"
