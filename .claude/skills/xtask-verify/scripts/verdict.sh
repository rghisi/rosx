#!/usr/bin/env bash
set -u

if [ "$#" -ne 1 ]; then
  echo "usage: verdict.sh <name>" >&2
  exit 2
fi

name="$1"
root="$(git rev-parse --show-toplevel)"
dir="${root}/target/suite-logs"

for part in start head tree cmd log; do
  if [ ! -f "${dir}/${name}.${part}" ]; then
    echo "NEVER-RAN ${name}: ${name}.${part} is missing"
    exit 3
  fi
done
if [ ! -f "${dir}/${name}.end" ]; then
  echo "INCOMPLETE ${name}: no end stamp, the suite never finished or is still running"
  exit 3
fi

last="$(tail -n 1 "${dir}/${name}.log")"
case "${last}" in
  exit=*) code="${last#exit=}" ;;
  *)
    echo "INCOMPLETE ${name}: the log does not end with an exit line"
    exit 3
    ;;
esac

ran_head="$(cat "${dir}/${name}.head")"
now_head="$(git rev-parse HEAD)"
start="$(cat "${dir}/${name}.start")"
end="$(cat "${dir}/${name}.end")"
seconds=$(( $(date -d "${end}" +%s) - $(date -d "${start}" +%s) ))

if [ "${code}" = "0" ]; then verdict=PASS; else verdict=FAIL; fi
notes=""
if [ "${ran_head}" != "${now_head}" ]; then notes="${notes} STALE-HEAD(now ${now_head:0:12})"; fi
if [ "$(cat "${dir}/${name}.tree")" = "dirty" ]; then notes="${notes} DIRTY-TREE"; fi

echo "${verdict} ${name} exit=${code} head=${ran_head:0:12} seconds=${seconds}${notes}"
if [ "${verdict}" = "PASS" ]; then
  grep -m 1 '^==> verify scope: ' "${dir}/${name}.log" || true
fi
echo "cmd: $(cat "${dir}/${name}.cmd")"
echo "log: ${dir}/${name}.log"
[ "${verdict}" = "PASS" ]
