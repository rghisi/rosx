---
priority: low
date: 2026-12-14
trigger: none
---

# quiet-host.sh: the load guard never fires on a gawk host

`.claude/skills/xtask-verify/scripts/quiet-host.sh` builds its load check as
`awk -v load="${load1}" ...`. On GNU Awk 5.3.2, `load` is a builtin name, so
`-v load=` is a fatal startup error and the guard silently stops working: the
`if` branch is never taken, no "load average" busy line is ever reported, and
every loop iteration prints an awk error to stderr. The process guard
(`pgrep -x qemu-system-x86 xtask`) still works, so suites do wait for live QEMU
and xtask, but a busy host with no matching process name starts a suite anyway.

Fix: rename the awk variable to something that is not a gawk builtin (e.g.
`ld`), verified: `awk -v ld=... 'BEGIN { exit !(ld >= cores / 2) }'` behaves
correctly on this host. Found while running the M0 evidence for
`plans/runner-core-and-registry.md` (a 30-minute quiet-host wait produced only
awk error lines).
