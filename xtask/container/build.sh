#!/usr/bin/env bash
set -eu

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_QUARANTINE_PATH \
  GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR

repo="$(git rev-parse --show-toplevel)"
runner="${repo}/arch/mips/psx-runner/src/lib.rs"
toolchain="${repo}/rust-toolchain.toml"
pcsx_url="$(grep 'const PINNED_URL' "${runner}" | sed -E 's/.*"(https[^"]+)".*/\1/')"
pcsx_sha="$(grep 'const PINNED_SHA256' "${runner}" | grep -oE '[0-9a-f]{64}')"
appimage_member="$(grep 'const APPIMAGE_MEMBER' "${runner}" | sed -E 's/.*"([^"]+)".*/\1/')"
rust_channel="$(awk -F '"' '/^channel = / {print $2; exit}' "${toolchain}")"
rust_components="$(awk -F '"' '/^components = / {out=""; for (i=2; i<=NF; i+=2) {if (out != "") out=out " "; out=out $i} print out; exit}' "${toolchain}")"
rust_component_args=""
for component in ${rust_components}; do
  rust_component_args="${rust_component_args} --component ${component}"
done

test -n "${pcsx_url}" || { echo "missing PCSX URL" >&2; exit 1; }
test -n "${pcsx_sha}" || { echo "missing PCSX SHA-256" >&2; exit 1; }
test -n "${appimage_member}" || { echo "missing PCSX AppImage member" >&2; exit 1; }
test -n "${rust_channel}" || { echo "missing Rust channel" >&2; exit 1; }
test -n "${rust_components}" || { echo "missing Rust components" >&2; exit 1; }

hash="$({ cat "${repo}/xtask/container/Containerfile"; cat "${toolchain}"; printf '%s\n' "${pcsx_url}" "${pcsx_sha}" "${appimage_member}"; } | sha256sum | awk '{print $1}')"
tag="rosx-test:${hash}"
if [ "${1:-}" = "--tag" ]; then
  test "$#" -eq 1 || { echo "usage: $0 [--tag]" >&2; exit 2; }
  printf '%s\n' "${tag}"
  exit 0
fi
test "$#" -eq 0 || { echo "usage: $0 [--tag]" >&2; exit 2; }

podman build \
  --file "${repo}/xtask/container/Containerfile" \
  --tag "${tag}" \
  --build-arg "RUST_CHANNEL=${rust_channel}" \
  --build-arg "RUST_COMPONENT_ARGS=${rust_component_args}" \
  --build-arg "PCSX_URL=${pcsx_url}" \
  --build-arg "PCSX_SHA256=${pcsx_sha}" \
  --build-arg "APPIMAGE_MEMBER=${appimage_member}" \
  "${repo}/xtask/container"
