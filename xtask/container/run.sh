#!/usr/bin/env bash
set -eu

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_QUARANTINE_PATH \
  GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR

root="$(git rev-parse --show-toplevel)"
common="$(git rev-parse --path-format=absolute --git-common-dir)"
kvm=0
limit="${ROSX_TEST_CONTAINERS:-}"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --kvm)
      kvm=1
      shift
      ;;
    --limit)
      [ "$#" -ge 2 ] || { echo "usage: $0 [--kvm] [--limit <count>] <command...>" >&2; exit 2; }
      limit="$2"
      shift 2
      ;;
    --limit=*)
      limit="${1#--limit=}"
      shift
      ;;
    --)
      shift
      break
      ;;
    *)
      break
      ;;
  esac
done
if [ "$#" -eq 0 ]; then
  echo "usage: $0 [--kvm] [--limit <count>] <command...>" >&2
  exit 2
fi
if [ -z "${limit}" ]; then
  cores="$(nproc)"
  limit=$((cores > 1 ? cores - 1 : 1))
fi
case "${limit}" in
  *[!0-9]*)
    echo "container limit must be a positive integer, got '${limit}'" >&2
    exit 2
    ;;
esac
if [ "${limit}" -lt 1 ]; then
  echo "container limit must be a positive integer, got '${limit}'" >&2
  exit 2
fi

arch="${ROSX_ARCH:-x86_64}"
tag="$(bash "${root}/xtask/container/build.sh" --tag)"
image_lock="${common}/rosx-test-image-build.lock"
exec 8>"${image_lock}"
flock -x 8
if ! podman image exists "${tag}"; then
  bash "${root}/xtask/container/build.sh"
fi
flock -u 8
exec 8>&-

target="${root}/target-container"
mkdir -p "${target}"
run_dir="$(mktemp -d)"
cidfile="${run_dir}/cid"
run_id="$(date +%s%N)-$$-${RANDOM}"
label='org.rosx.test=true'
run_label="org.rosx.test.run=${run_id}"
network="rosx-test-${run_id}"
registry="rosx-test-${run_id}-cargo-registry"
git_cache="rosx-test-${run_id}-cargo-git"
network_created=0
run_pid=""

cleanup() {
  status=$?
  trap - EXIT
  if [ -s "${cidfile}" ]; then
    cid="$(cat "${cidfile}" 2>/dev/null || true)"
    if [ -n "${cid}" ]; then
      podman rm -f "${cid}" >/dev/null 2>&1 || true
    fi
  fi
  if [ -n "${run_pid}" ]; then
    kill "${run_pid}" >/dev/null 2>&1 || true
    wait "${run_pid}" >/dev/null 2>&1 || true
  fi
  for volume in "${registry}" "${git_cache}"; do
    podman volume rm -f "${volume}" >/dev/null 2>&1 || true
  done
  if [ "${network_created}" -eq 1 ]; then
    podman network rm "${network}" >/dev/null 2>&1 || true
  fi
  rm -rf "${run_dir}"
  exit "${status}"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

args=(
  --cidfile "${cidfile}"
  --label "${label}"
  --label "${run_label}"
  --userns=keep-id
  --network "${network}"
  --volume "${root}:${root}"
  --volume "${target}:${root}/target"
  --volume "${common}:${common}:ro"
  --volume "${registry}:/opt/cargo/registry"
  --volume "${git_cache}:/opt/cargo/git"
)
if [ "${kvm}" -eq 1 ]; then
  args+=(--device /dev/kvm --group-add keep-groups)
fi
for name in $(compgen -e ROSX_ || true); do
  case "${name}" in
    ROSX_QEMU_ACCEL|ROSX_QEMU_ICOUNT)
      if [ "${arch}" = psx ]; then
        continue
      fi
      if [ "${kvm}" -eq 0 ] && [ "${name}" = ROSX_QEMU_ACCEL ]; then
        continue
      fi
      ;;
  esac
  args+=(--env "${name}")
done
if [ "${arch}" != psx ] && [ "${kvm}" -eq 0 ]; then
  args+=(--env ROSX_QEMU_ACCEL=tcg)
fi

admission_lock="${common}/rosx-test-container-admission.lock"
exec 9>"${admission_lock}"
waiting=0
while :; do
  flock -x 9
  ids="$(podman ps --filter "label=${label}" --format '{{.ID}}')"
  count=0
  if [ -n "${ids}" ]; then
    count="$(printf '%s\n' "${ids}" | wc -l)"
  fi
  if [ "${count}" -ge "${limit}" ]; then
    if [ "${waiting}" -eq 0 ]; then
      printf 'container limit reached: running=%s limit=%s; waiting\n' "${count}" "${limit}"
      waiting=1
    fi
    flock -u 9
    sleep 2
    continue
  fi

  podman network create "${network}" >/dev/null
  network_created=1
  podman run "${args[@]}" "${tag}" \
    bash -c 'root=$1; shift; cd "$root" && exec "$@"' _ "${root}" "$@" 9>&- &
  run_pid=$!

  while :; do
    if [ -s "${cidfile}" ]; then
      registered="$(podman ps -a --filter "label=${run_label}" --format '{{.ID}}' 2>/dev/null || true)"
      if [ -n "${registered}" ]; then
        break
      fi
    fi
    if ! kill -0 "${run_pid}" 2>/dev/null; then
      break
    fi
    sleep 1
  done
  flock -u 9

  if wait "${run_pid}"; then
    status=0
  else
    status=$?
  fi
  run_pid=""
  exit "${status}"
done
