#!/usr/bin/env bash
set -u

usage() {
  echo "usage: rerun-failed.sh <name> --arch <x86_64|x86_64-mmu|x86_32> [--suite <test-target>] [--container]" >&2
  exit 2
}

if [ "$#" -lt 1 ]; then
  usage
fi
name="$1"
shift
arch=""
suite=""
container=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --arch)
      [ "$#" -ge 2 ] || usage
      arch="$2"
      shift 2
      ;;
    --suite)
      [ "$#" -ge 2 ] || usage
      suite="$2"
      shift 2
      ;;
    --container)
      container=1
      shift
      ;;
    *)
      usage
      ;;
  esac
done
case "${arch}" in
  x86_64|x86_64-mmu|x86_32) ;;
  *) usage ;;
esac

here="$(dirname "$0")"
root="$(git rev-parse --show-toplevel)"
log="${root}/target/suite-logs/${name}.log"

verdict="$(bash "${here}/verdict.sh" "${name}")"
case "${verdict}" in
  FAIL*) ;;
  *) echo "${verdict}"; echo "rerun-failed: ${name} is not a FAIL, nothing to rerun" >&2; exit 2 ;;
esac

if [ -z "${suite}" ]; then
  targets="$(sed -n 's/.*to rerun pass `.*--test \([A-Za-z0-9_]*\)`.*/\1/p' "${log}" | sort -u)"
  count="$(printf '%s\n' "${targets}" | grep -c .)"
  if [ "${count}" -ne 1 ]; then
    echo "rerun-failed: the log names ${count} failed test targets; pass --suite <target>" >&2
    printf '%s\n' "${targets}" >&2
    exit 2
  fi
  suite="${targets}"
fi

target_root="${root}/target"
if [ "${container}" -eq 1 ]; then
  target_root="${root}/target-container"
fi
env_lines="$(bash "${root}/.claude/skills/qemu-integration-debugging/scripts/by-hand-env.sh" "${arch}" release "${target_root}")" || {
  echo "${env_lines}" >&2
  exit 1
}
elf="$(printf '%s\n' "${env_lines}" | sed -n 's/^ROSX_KERNEL_ELF=//p')"

command=(env "ROSX_ARCH=${arch}" "ROSX_KERNEL_ELF=${elf}" cargo test -p tests-integration --test "${suite}" -- --test-threads=1)
if [ "${container}" -eq 1 ]; then
  command=(bash "${root}/xtask/container/run.sh" "${command[@]}")
fi

echo "rerun ${suite} on ${arch} against ${elf}"
exec bash "${here}/run-suite.sh" "${name}-rerun-${suite}-${arch}" "${command[@]}"
