#!/usr/bin/env bash
set -u

if [ "$#" -lt 3 ] || [ "$2" != "--arch" ]; then
  echo "usage: rerun-failed.sh <name> --arch <x86_64|x86_64-mmu|x86_32> [--suite <test-target>]" >&2
  exit 2
fi
name="$1"
arch="$3"
shift 3
suite=""
if [ "${1:-}" = "--suite" ]; then
  suite="${2:?--suite needs a test target}"
fi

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

env_lines="$(bash "${root}/.claude/skills/qemu-integration-debugging/scripts/by-hand-env.sh" "${arch}")" || {
  echo "${env_lines}" >&2
  exit 1
}
elf="$(printf '%s\n' "${env_lines}" | sed -n 's/^ROSX_KERNEL_ELF=//p')"

echo "rerun ${suite} on ${arch} against ${elf}"
exec bash "${here}/run-suite.sh" "${name}-rerun-${suite}-${arch}" \
  env "ROSX_ARCH=${arch}" "ROSX_KERNEL_ELF=${elf}" \
  cargo test -p tests-integration --test "${suite}" -- --test-threads=1
