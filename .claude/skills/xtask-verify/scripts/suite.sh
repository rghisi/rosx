#!/usr/bin/env bash
set -u

wait_seconds=1800
quiet=1
while [ "$#" -gt 0 ]; do
  case "$1" in
    --wait) wait_seconds="${2:?--wait needs seconds}"; shift 2 ;;
    --no-quiet) quiet=0; shift ;;
    *) break ;;
  esac
done
if [ "$#" -lt 2 ]; then
  echo "usage: suite.sh [--wait SECONDS] [--no-quiet] <name> <command...>" >&2
  exit 2
fi

here="$(dirname "$0")"

is_container_wrapper() {
  case "${1:-}" in
    xtask/container/run.sh|*/xtask/container/run.sh)
      return 0
      ;;
    bash|sh)
      case "${2:-}" in
        xtask/container/run.sh|*/xtask/container/run.sh)
          return 0
          ;;
      esac
      ;;
    env)
      previous=''
      for arg in "$@"; do
        case "${previous}" in
          env|bash|sh)
            case "${arg}" in
              xtask/container/run.sh|*/xtask/container/run.sh)
                return 0
                ;;
            esac
            ;;
        esac
        previous="${arg}"
      done
      ;;
  esac
  return 1
}

if [ "${quiet}" -eq 1 ] && ! is_container_wrapper "${@:2}"; then
  bash "${here}/quiet-host.sh" --wait "${wait_seconds}" || exit 4
fi
exec bash "${here}/run-suite.sh" "$@"
