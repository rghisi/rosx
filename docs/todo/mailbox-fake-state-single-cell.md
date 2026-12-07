---
priority: low
date: 2026-12-05
trigger: the next test added to mailbox_manager.rs that needs the recorder reset between cases
---

# Mailbox `FakeFutures`: bundle the five statics into one `FakeState` behind a `KernelCell`

The mailbox test fake, since PR #211 in `kernel/src/ipc/fake_futures.rs` (shared by
the `mailbox_manager` and `ipc_manager` tests), records through five separate
`KernelCell` statics (`FAKE_NEXT_INDEX`, `FAKE_LIVE`, `FAKE_REGISTERED`,
`FAKE_DELIVERED`, `FAKE_ABANDONED`). `FAKE_LIVE` and `FAKE_NEXT_INDEX` grow for the
whole test run; each test drains the fields it reads via the `take_*` helpers, so
they are correct today, but a new test that forgets a drain inherits another test's
records. PR #211 review fix `da1b0f7` added `reset_fakes()`, called whenever a test
builds its manager, so no test inherits today; the bundling below still applies.

Bundle the five into one `struct FakeState` behind a single `KernelCell<FakeState>`
with a `reset()`, called at the head of each test. Same cause class as the
per-registry wake recorder (PR #209 review item 2, `future/mod.rs`): a shared
global recording sink forces every test to drain it. The mailbox ports are `&'static`
(`MailboxPorts::new` takes `&'static dyn`), so a truly per-manager fake would need
`Box::leak` like `recorded_registry()`; the single-`FakeState`-with-reset keeps the
`&'static` ports and makes the reset one call.
