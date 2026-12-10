#!/usr/bin/env bash
set -eu

if [ "$#" -ne 1 ]; then
  echo "usage: plan-branch.sh <slug>" >&2
  exit 2
fi
slug="$1"
case "${slug}" in
  *[!a-z0-9-]* | -* | *- | "") echo "plan-branch: the slug must be lower-case kebab-case" >&2; exit 2 ;;
esac

current="$(git rev-parse --abbrev-ref HEAD)"
case "${current}" in
  main | HEAD)
    git fetch -q origin main
    git checkout -q -b "plan-${slug}" origin/main
    echo "created plan-${slug} from origin/main@$(git rev-parse --short HEAD)"
    ;;
  *)
    echo "keeping ${current}: the session already works on a branch"
    ;;
esac
