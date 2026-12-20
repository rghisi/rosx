---
priority: normal
date: 2026-12-20
trigger: ps_listing fails with an empty capture again
---

# `ps_listing` failed once with an empty capture on x86_64

The review round's first x86_64 `cargo xtask test` attempt (head
`880c7d9`, 2026-12-20) failed `ps_listing_cases_share_one_session`
mid-session with an empty capture. The rerun (`review-x86`) passed —
255 s, 122 green result lines — and no later x86_64 run has seen it:
`crlf-x86` at `9b42af2` and the CI run at `a4455a7` are both green.
The first attempt's verdict log is no longer on disk; the record is
the impl log's review-round line.

An empty capture mid-session can share a harness cause with the
riscv64 input stall (`docs/todo/riscv-input-stall-flake.md`): the
console output reader ends on `Err(_) => break`
(`tests-integration/src/output.rs`), so a dead reader leaves the
buffer frozen and every later assertion reads an empty or partial
window. Unattributed — the failure has never reproduced.

Work: when it recurs, capture the reader thread's fate and the QEMU
stderr tail before touching the test; attribute before fixing.
