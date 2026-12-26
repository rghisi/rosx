---
priority: normal
date: 2026-12-26
trigger: the load check in `.claude/skills/xtask-verify/scripts/quiet-host.sh` is next edited, or a suite run starts on a host where `awk` is absent or broken
---

# quiet-host reads an awk failure as quiet

`.claude/skills/xtask-verify/scripts/quiet-host.sh` gates a suite on
`if awk -v load1="${load1}" -v cores="${cores}" 'BEGIN { exit !(load1 >= cores / 2) }'; then busy+=(...)`. An
`awk` that fails for any reason — missing binary, fatal error — exits
non-zero, the `if` reads false, and the load half of the check silently
never fires: a busy host passes as quiet while only the `pgrep` process
checks still guard the run.

The gawk-specific cause (`load` collides with a gawk builtin, so `awk -v
load=` aborted fatally) was fixed in #255 (`6422a0f0`, variable renamed
to `load1`); this entry keeps the part that fix left open: the failure
handling. Fix: treat a non-`0`/`1` awk exit as busy — or report it — so a
broken load check cannot masquerade as a quiet host.
