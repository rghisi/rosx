---
priority: low
date: 2026-12-07
trigger: the next CI failure of register_format_and_carve_directories_on_the_hard_disk_volume
---

# `vfs_hdd_flow` boots a silent VM on the shared CI runner

CI run 47912688459 (attempt 1), head `4171a6e` (PR #212, a docs-only commit), job
`Integration Tests (x86_64)`, at `2026-12-07T20:37:10Z`:
`register_format_and_carve_directories_on_the_hard_disk_volume` panicked at
`tests-integration/src/qemu.rs` with `timed out after 60s waiting for output
containing "rose>" after mark 3898`, and the panic printed an empty
`captured output tail` and an empty `qemu stderr tail` — the guest emitted nothing
at all, not even boot noise, for the whole window. The rerun (attempt 2) passed all
six jobs. Minutes earlier the same content had passed this exact test on both arches
in a stamped local `cargo xtask verify` on `871d041` (12.94s x86_64, 12.88s x86_32).

One occurrence on a shared runner is noise. The silent-VM / never-reached-a-prompt
family is already catalogued in `plans/integration-flakiness-assessment-2026-11-20.md`
(disk-vanish mechanism) and the rules ledger records the slow-first-boot sibling with
the rerun-once remedy; this file exists so the next occurrence builds a pattern.

If it recurs: tally occurrences (runner, position in the suite, guest-output state).
If empty captures become the pattern, split the diagnosis in `QemuSession` —
"QEMU died at startup" versus "QEMU runs but the capture stream never delivers":
check the child's exit status and the capture file's existence once before settling
into the 60 s wait, and surface whichever it is in the panic instead of two empty
tails.
