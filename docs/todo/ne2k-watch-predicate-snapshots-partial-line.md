---
priority: normal
date: 2026-12-07
trigger: the next `ne2k_watch_receives_pushed_frame` failure, or the next change to `tests-integration/src/qemu.rs::run_command`
---

# `ne2k_watch` snapshots the transcript before the matched line is complete

`tests-integration/tests/ne2k_watch.rs` passes `run_command` the predicate
`|delta| delta.contains("ne2k frame")` but then asserts the returned transcript
contains the full `ne2k frame 60 bytes`. `run_command` (`tests-integration/src/qemu.rs`)
breaks as soon as the predicate holds and returns `content_since(mark)` read at that
moment; serial output arrives in chunks, so the snapshot can end mid-word. On CI run
47902812438 (head `b86c5de`, PR #212's docs-only push — no code delta since the green
`e48b917`) the guest delivered and printed the frame — the panic transcript shows
`ne2k frame 60 byte`, cut just before the trailing `s` — and the assertion failed on
the truncated snapshot, not on a lost frame.

Fix: make the predicate require the full `ne2k frame 60 bytes` line (not the shorter
`ne2k frame`), and judge it against the accumulated transcript rather than the per-poll
delta, since a delta can split the token across reads. The command echo is `ne2k watch 1`,
so it never matches the `ne2k frame` token on its own.
