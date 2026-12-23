---
priority: low
date: 2026-12-21
trigger: the next time the quiet-host check must keep a suite from starting behind a busy load on a gawk host
---

# quiet-host.sh's load check is dead on gawk hosts

`.claude/skills/xtask-verify/scripts/quiet-host.sh` passes the load to awk as `awk -v load=...`, and `load` is a gawk builtin: gawk aborts with `cannot use gawk builtin 'load' as variable name`, the `if` reads the failure as "not busy", and the load check never fires on gawk hosts (seen on every `suite.sh` run of `plans/riscv-help-coverage.md`). The `pgrep -x` process check is unaffected. Fix: rename the awk variable or compare the load in the shell.
