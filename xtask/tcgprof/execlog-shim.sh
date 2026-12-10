#!/bin/bash
# PATH shim around the qemu-system binaries with two independent modes,
# each active only through its environment variable.
#
# Install: mkdir a bin dir, symlink qemu-system-x86_64 (and
# qemu-system-i386) to this script, prepend the dir to PATH. Without either
# variable it is a transparent pass-through to /usr/bin/<same name>.
#
# ROSX_RAW_CAP=<file.gz>            TCG exec-log capture: adds
#                                   `-d nochain,in_asm,exec` and streams it
#                                   through a fifo into gzip -1. `nochain`
#                                   is required: without it chained TB
#                                   entries never reach the log. Under KVM
#                                   the log stays empty - which is also a
#                                   working proof that no TCG ran.
# ROSX_QEMU_ACCEL=<kvm|tcg>         append `-accel <value>`; QEMU aborts
#                                   when the accelerator is unavailable,
#                                   so a run cannot silently fall back.
# ROSX_QEMU_ARGV_LOG=<file>         append one record line per launch:
#                                   timestamp, argv, injected flags,
#                                   /dev/kvm access.
set -u
self=$(basename "$0")
real=/usr/bin/"${self}"

if [ -n "${ROSX_QEMU_ARGV_LOG:-}" ]; then
  {
    printf '%s %s' "$(date -u +%FT%TZ)" "${self}"
    printf ' %q' "$@"
    printf ' accel=%s cap=%s /dev/kvm=' "${ROSX_QEMU_ACCEL:-}" "${ROSX_RAW_CAP:-}"
    stat -c '%A %U:%G' /dev/kvm 2>/dev/null || echo missing
  } >> "${ROSX_QEMU_ARGV_LOG}"
fi

if [ -n "${ROSX_QEMU_ACCEL:-}" ] && [ -n "${ROSX_RAW_CAP:-}" ]; then
  fifo="${ROSX_RAW_CAP}.fifo"
  rm -f "${fifo}"; mkfifo "${fifo}"
  gzip -1 < "${fifo}" > "${ROSX_RAW_CAP}" &
  cap=$!
  "${real}" "$@" -accel "${ROSX_QEMU_ACCEL}" -d nochain,in_asm,exec -D "${fifo}"
  rc=$?; wait "${cap}"; rm -f "${fifo}"
  exit "${rc}"
elif [ -n "${ROSX_RAW_CAP:-}" ]; then
  fifo="${ROSX_RAW_CAP}.fifo"
  rm -f "${fifo}"; mkfifo "${fifo}"
  gzip -1 < "${fifo}" > "${ROSX_RAW_CAP}" &
  cap=$!
  "${real}" "$@" -d nochain,in_asm,exec -D "${fifo}"
  rc=$?; wait "${cap}"; rm -f "${fifo}"
  exit "${rc}"
elif [ -n "${ROSX_QEMU_ACCEL:-}" ]; then
  exec "${real}" "$@" -accel "${ROSX_QEMU_ACCEL}"
else
  exec "${real}" "$@"
fi
