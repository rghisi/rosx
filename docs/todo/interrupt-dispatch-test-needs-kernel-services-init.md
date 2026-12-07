---
priority: normal
date: 2026-12-07
trigger: the next run of the kernel unit tests with a shuffle order or a filter that selects platform::interrupt tests first
---

# `platform::interrupt` dispatch tests only pass after another test has initialized KernelServices

`kernel/src/platform/interrupt.rs::tests::dispatch_of_subscribed_irq_stays_masked_for_the_driver`
dispatches a subscribed line, so `deliver_irq_event` runs and reaches
`crate::ipc::deliver_to_service`, which calls `services()`. The test never calls
`kernel_services::init()` itself, and the default alphabetical run only passes because an
earlier test (e.g. `kernel_services::tests::init_and_access_services`) fills the
`OnceLock` first. Run alone (`cargo test -p kernel dispatch_of_subscribed_irq`) it panics
with "KernelServices not initialized" — on `origin/main` `bd0a67a` as well as on PR #211's
head; PR #211's nine new tests only changed the shuffle order of seed 1, which exposed it
(`--shuffle --shuffle-seed 1` fails on the head, passes on `bd0a67a`).

Fix: call `crate::kernel_services::init()` at the head of the test (it is idempotent
through the `OnceLock`), or make the mock subscribe path stop reaching `services()`.
The same file's other `dispatch_irq` tests already avoid the reachable handler, so this
test is the one row.

Related observation from the same probe (PR #211 review round 1): the review also noted
`memory::free_list_allocator::tests::is_live_payload_finds_plain_and_backed_blocks_only_while_live`
failing under `--shuffle --shuffle-seed 1`. That test passes alone and passes a full
single-threaded shuffled run on `15732c4` and on the review-fix heads; it failed only in
a run without `--test-threads=1`, where the kernel unit suite is unsound in parallel at
all — the same multi-threaded probe instead SIGSEGVed mid-run on yet another test. The
whole suite mutates shared statics; `--test-threads=1` is a precondition, not an
optimization, which is why every `AGENTS.md` test command pins it. If shuffled runs are
wanted as a habit, the suite needs parallel isolation first.
