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

**A second victim of shared test state (PR #211 review round 2) — RESOLVED by PR #212.** `kernel::tests::kill_surrenders_the_targets_port_grants` failed with `--shuffle-seed 5` and `--shuffle-seed 7` — panicking `victim acquires the range: PortGrantTableFull` — on the PR head `fd11381` (682 passed, 1 failed each). The test passed alone and in the default order; the review that found it checked no further (`main`'s test list differs), and the separate probe confirmed `origin/main` `bd0a67a` passed both seeds: the PR's added tests reordered the shuffle onto the latent dependency, as with the dispatch test above. The cause was the global `GRANTS` table in `kernel/src/platform/portio.rs` (`GRANT_CAPACITY` 8): portio's tests `reset_grants()` at each test's start and never cleaned up at the end, so the table held whatever the last-run portio test left — including full when the capacity test that fills all 8 slots (`0x300 + index` for `index in 0..GRANT_CAPACITY`) ran last before the `kernel.rs` grant test, which acquired from the same table without resetting. The global is gone: grants live in the boot-owned `PortAuthority` (`kernel/src/port_authority.rs`), grant tests build their own authority, the `kernel.rs` death-path tests acquire through the stub kernel's authority, and both seeds pass (see `plans/port-authority-impl.md`, M2). This file's first victim, the dispatch test above, stays open.
