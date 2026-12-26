---
priority: normal
date: 2026-12-26
trigger: none
---

# The quiet-host load check is a no-op on gawk hosts

`.claude/skills/xtask-verify/scripts/quiet-host.sh` runs `awk -v load="${load1}" 'BEGIN { exit !(load >= cores / 2) }'`. gawk rejects `load` as a variable name (it collides with a gawk builtin), the awk call exits fatally, and its non-zero status reads as "not busy": the load half of the quiet check never fires on gawk hosts. The process checks (`pgrep -x qemu-system-x86`, `pgrep -x xtask`) still work. Observed during the M0 run of `plans/x86-64-mmu-port-impl.md`: the test suite proceeded at load 2.18 against a 2.0 busy threshold. Fix: rename the awk variable, and treat an awk failure as busy, not quiet.
