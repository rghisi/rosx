#!/usr/bin/env bash
set -eu

if [ "$#" -ne 5 ]; then
  echo "usage: friction.sh <impl-file|slug> <step> <event> <CAUSE-CLASS> <cost>" >&2
  exit 2
fi
target="$1"
step="$2"
event="$3"
cause="$4"
cost="$5"

root="$(git rev-parse --show-toplevel)"
if [ ! -f "${target}" ]; then
  target="${root}/plans/${target%-impl}-impl.md"
fi
if [ ! -f "${target}" ]; then
  echo "friction: no impl file at ${target}" >&2
  exit 1
fi

classes="$(awk -F'|' '/^\| [A-Z][A-Z-]* \|/ { gsub(/ /, "", $2); print $2 }' "$(dirname "$0")/../references/cause-classes.md")"
if ! grep -qx "${cause}" <<<"${classes}"; then
  echo "friction: '${cause}' is not a cause class; use one of: $(echo ${classes})" >&2
  exit 1
fi
for field in "${step}" "${event}" "${cost}"; do
  case "${field}" in
    *$'\n'*) echo "friction: a field holds a newline" >&2; exit 1 ;;
    "") echo "friction: a field is empty" >&2; exit 1 ;;
  esac
done
if ! grep -q '^## Friction log' "${target}"; then
  echo "friction: ${target} has no '## Friction log' section" >&2
  exit 1
fi

line="${step} | ${event} | ${cause} | ${cost}"
tmp="$(mktemp)"
awk -v line="${line}" '
  /^## Friction log/ { in_log = 1; print; next }
  in_log && /^## / {
    if (!done) { emit() }
    in_log = 0
  }
  { if (in_log) { buf[++n] = $0 } else { print } }
  function emit(   last, i) {
    last = n
    while (last > 0 && buf[last] == "") last--
    for (i = 1; i <= last; i++) print buf[i]
    print line
    for (i = last + 1; i <= n; i++) print buf[i]
    done = 1
  }
  END { if (in_log && !done) emit() }
' "${target}" > "${tmp}"
mv "${tmp}" "${target}"
echo "appended to ${target}: ${line}"
