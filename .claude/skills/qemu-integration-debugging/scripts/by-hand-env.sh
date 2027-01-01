#!/usr/bin/env bash
set -u

if [ "$#" -gt 3 ]; then
  echo "usage: by-hand-env.sh <x86_64|x86_64-mmu|x86_32> [release|debug] [target-root]" >&2
  exit 2
fi
arch="${1:-}"
profile="${2:-release}"
case "${arch}" in
  x86_64|x86_64-mmu) chain_dir=boot64; stage2=stage2-64.bin ;;
  x86_32) chain_dir=boot32; stage2=stage2-32.bin ;;
  *) echo "usage: by-hand-env.sh <x86_64|x86_64-mmu|x86_32> [release|debug] [target-root]" >&2; exit 2 ;;
esac

root="$(git rev-parse --show-toplevel)"
target_root="${3:-${root}/target}"
case "${target_root}" in
  /*) ;;
  *) echo "by-hand-env: target root must be absolute" >&2; exit 2 ;;
esac
spec="${root}/arch/x86/x86-runner/src/lib.rs"
field() {
  awk -v arch="${arch}" -v key="$1" '
    /^static / { inside = 0 }
    $0 ~ "name: \"" arch "\"" { inside = 1 }
    inside && $1 == key ":" { gsub(/[",]/, "", $2); print $2; exit }
  ' "${spec}"
}
dir_name="$(field kernel_dir_name)"
binary="$(field kernel_binary)"
if [ -z "${dir_name}" ] || [ -z "${binary}" ]; then
  echo "by-hand-env: cannot read kernel_dir_name and kernel_binary for ${arch} from ${spec}" >&2
  exit 1
fi

elf="${target_root}/${dir_name}/${profile}/${binary}"
missing=0
echo "ROSX_ARCH=${arch}"
echo "ROSX_KERNEL_ELF=${elf}"
if [ ! -f "${elf}" ]; then
  echo "missing: ${elf} (run: cargo xtask build ${arch})"
  missing=1
fi
for file in stage1.bin "${stage2}"; do
  if [ ! -f "${target_root}/${chain_dir}/${file}" ]; then
    echo "missing: ${target_root}/${chain_dir}/${file} (run: cargo xtask boot-artifacts ${arch})"
    missing=1
  fi
done
if [ "${missing}" -eq 0 ]; then
  echo "ready: run the suite with ROSX_ARCH=${arch} ROSX_KERNEL_ELF=${elf} cargo test -p tests-integration -- --test-threads=1"
fi
exit "${missing}"
