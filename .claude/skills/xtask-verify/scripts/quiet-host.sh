#!/usr/bin/env bash
set -u

wait_seconds=0
if [ "${1:-}" = "--wait" ]; then
  wait_seconds="${2:-1800}"
fi

cores="$(nproc)"
deadline=$(( $(date +%s) + wait_seconds ))

while :; do
  busy=()
  for name in qemu-system-x86 xtask; do
    if pgrep -x "${name}" >/dev/null; then
      busy+=("process ${name} is live")
    fi
  done
  load1="$(cut -d' ' -f1 /proc/loadavg)"
  if awk -v load1="${load1}" -v cores="${cores}" 'BEGIN { exit !(load1 >= cores / 2) }'; then
    busy+=("load average ${load1} is at or above half of ${cores} cores")
  fi

  if [ "${#busy[@]}" -eq 0 ]; then
    echo "quiet: load ${load1}, cores ${cores}, no qemu-system-x86 or xtask process"
    exit 0
  fi
  if [ "$(date +%s)" -ge "${deadline}" ]; then
    printf 'busy: %s\n' "${busy[@]}"
    exit 1
  fi
  sleep 30
done
