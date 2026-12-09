#!/usr/bin/env bash
set -u

if [ "$#" -lt 2 ]; then
  echo "usage: run-suite.sh <name> <command...>" >&2
  exit 2
fi

name="$1"
shift
root="$(git rev-parse --show-toplevel)"
dir="${root}/target/suite-logs"
mkdir -p "${dir}"
cd "${root}" || exit 2

rm -f "${dir}/${name}.end"
git rev-parse HEAD > "${dir}/${name}.head"
if [ -n "$(git status --porcelain)" ]; then
  echo dirty > "${dir}/${name}.tree"
else
  echo clean > "${dir}/${name}.tree"
fi
echo "$*" > "${dir}/${name}.cmd"
date -Is > "${dir}/${name}.start"

"$@" > "${dir}/${name}.log" 2>&1
code=$?
echo "exit=${code}" >> "${dir}/${name}.log"
date -Is > "${dir}/${name}.end"

exec bash "$(dirname "$0")/verdict.sh" "${name}"
