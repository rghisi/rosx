# Kstatsd host seam — the kernel-hosted daemon and the IRQ delivery entry without the globals

> **Status:** proposed. Written 2026-12-06 against `main@bd0a67a` (PRs #207 to #210 are merged).
> **Origin:** item 5 of the kernel coupling survey that followed PR #205 (`docs/architecture/design-review-checklist.md`). Items 1 to 4 are `plans/task-lifecycle-extraction.md`, `plans/syscall-host-seam.md`, `plans/future-registry-split.md` and `plans/group-memory-port.md`.
> **Evidence base:** a read of `kernel/src/kstatsd.rs`, `kernel/src/ipc/{mod,ipc_manager,mailbox_manager}.rs`, `kernel/src/platform/interrupt.rs`, `kernel/src/syscall/hosts.rs` and the two `arch/*/src/interrupts.rs` call sites. Function names are cited instead of line numbers; re-verify every claim before editing. Nothing here was built or run by the author of this plan. Claims the author could not prove are marked **unverified** and routed to the milestone that must prove them.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/syscall-edge.md` (this plan copies its pattern) and `docs/architecture/kstatsd-and-rom.md` first.

## Goal

The kernel-hosted `kstatsd` daemon is testable one request at a time through a fake host, in the way the syscall domains are after PR #208. The IPC tests that still need the real future registry move to recording fakes. The IRQ-side delivery entry point stops being a free function that reaches into the global `ipc_manager`.

Behaviour does not change on either architecture: the same wire replies, the same service name, the same ordering. This is a refactor. There is no ABI or wire change, no change in `system/` or `protocol/*`.

## Correction to the survey

The survey said the IPC managers "still call `services()`/`kernel()` for the caller". After PRs #207 to #209 they do not: `IpcManager` and `MailboxManager` take the caller and their future ports as arguments, and `MailboxManager` already has a recording fake (`FAKE_FUTURES`). What is left is smaller:

- `kstatsd.rs`: about 26 `services()`/`kernel()` calls in the daemon body.
- `ipc::deliver_to_service`: a free function in `ipc/mod.rs` that borrows `services().ipc_manager`.
- `ipc_manager.rs` tests: 24 tests that build the real registry through `init_services()` and read results by downcasting a future out of `services().future_registry`.

The plan targets those three.

## Today

### The daemon is one function with hidden dependencies

`kstatsd::main` (`kernel/src/kstatsd.rs`) is a kernel task. Its loop:

1. binds `KSTATSD_SERVICE_NAME` through `services().ipc_manager`;
2. reads the caller with `kernel().execution_state.current_task()` on every turn;
3. calls `accept_message_async(binding, FutureOwner::Kernel, self_task)`; if that returns `None` it calls `kernel().task_yield()` and retries;
4. waits for the request with `kernel().wait::<IpcMessageFuture>(accepted)`;
5. decodes the request. `ProcessTable` goes to `reply_process_table`; anything else reads `services().memory_manager.stats()` and `kernel().get_system_time()`, calls the pure `reply_payload`, and sends the reply with `send_message`.

`reply_process_table` reads `services().task_manager.borrow().snapshot_processes()` and, for each row, `services().memory_manager.group_bytes(...)`, inside `PROCESS_TABLE_SECTION`, then writes the encoded table with `write_data` and sends a data-token message.

Only `reply_payload`, `snapshot` and `wire_state` are pure. The four tests in `kstatsd.rs` (`snapshot_request_is_answered_with_the_encoded_snapshot`, `unknown_op_gets_no_reply` and two that use the real kernel) show it: the daemon's control flow, its failure branches (accept failing, a dead connection, a failed `write_data`) and the process-table reply path have no fake-driven test.

### The IRQ delivery entry is a free function

`ipc::deliver_to_service(service, message) -> bool` (`kernel/src/ipc/mod.rs`) calls `services().ipc_manager.borrow_mut().deliver_to_service(...)`. It is `pub` and called from `platform/interrupt.rs` (`deliver_irq_event`, the generic IRQ path) and from `arch/x86_32/src/interrupts.rs` and `arch/x86_64/src/interrupts.rs` (the PS/2 keyboard frame). It runs from interrupt context.

### The IPC manager tests use the real registry

`ipc_manager.rs` tests call `manager_with_ports()`, which builds `FutureRegistryRegistrar` and `FutureRegistryReceiver` over `services().future_registry`, and `delivered_message(fh)`, which borrows the real registry and downcasts to `IpcMessageFuture`. The mailbox tests already moved to a recording fake in PR #209 for most cases; the IPC manager tests did not.

## Design

### A. `KstatsHost`

Add a small host trait in `kernel/src/kstatsd.rs` (or a `kstatsd/` directory if the file would pass about 350 lines), following the per-domain pattern of `syscall/hosts.rs`:

```rust
pub(crate) trait KstatsHost {
    fn current_task(&self) -> TaskHandle;
    fn bind(&self) -> Result<IpcBindingHandle, IpcBindingError>;
    fn accept(&self, binding: IpcBindingHandle, task: TaskHandle) -> Option<FutureHandle>;
    fn await_request(&self, accepted: FutureHandle) -> Option<Message>;
    fn pause(&self);
    fn memory_stats(&self) -> MemoryStats;
    fn uptime_ms(&self) -> u64;
    fn process_rows(&self) -> Vec<ProcessSnapshot>;
    fn group_bytes(&self, group: GroupId) -> usize;
    fn write_table(&self, writer: TaskHandle, connection: IpcConnectionHandle, blob: &[u8]) -> Result<IpcDataHandle, DataError>;
    fn send(&self, writer: TaskHandle, message: &Message) -> Result<(), IpcSendError>;
}
```

- The names are indicative; the responsibilities are not. `await_request` hides the `wait::<IpcMessageFuture>` plus `result()` pair (a failed receive and a downcast failure both become `None`, as `continue` does today). `pause` is `kernel().task_yield()`.
- **Generics, not `dyn`** (as in PR #208): `fn serve_one<H: KstatsHost>(host: &H, binding: IpcBindingHandle) -> Served`. The production host is a zero-sized `KernelKstatsHost` that forwards to `kernel()` and `services()`. The globals stay behind the seam; retiring them is the survey's locator item.
- `main` becomes: build `KernelKstatsHost`, call `bind`, return if it fails (as today), then loop `serve_one`. `serve_one` returns after one iteration with a small enum (`Replied`, `NoMessage`, `Ignored`) so a test can drive a single turn and assert on the outcome. The enum is used by `main` (it matches `NoMessage` to call `pause`), so it has a non-test caller.
- `reply_process_table` takes the host and does exactly what it does now, in the same order, including the `PROCESS_TABLE_SECTION` acquire around the row snapshot and the per-row `group_bytes` reads. The pure helpers (`reply_payload`, `snapshot`, `wire_state`) stay as they are.

### B. The IRQ delivery entry

`deliver_to_service` is called in interrupt context, so changing what it borrows is risky. Do the minimal, safe thing:

- Keep `ipc::deliver_to_service` as the single public entry; the arch crates and `interrupt.rs` do not change.
- Move its body into a `KernelIpcDelivery` zero-sized struct implementing a one-method trait `ForDeliveringEvents { fn deliver(&self, service: &str, message: Message) -> bool }`. The free function calls the production struct. This makes `deliver_irq_event` in `interrupt.rs` testable by passing a recording `ForDeliveringEvents`.
- `deliver_irq_event` takes the port as a parameter (`deliver_irq_event(delivery: &impl ForDeliveringEvents, irq)`); its one production caller passes the production struct. **Unverified:** how many callers and tests touch `deliver_irq_event` today; M0 lists them with `rg deliver_irq_event kernel arch`. If it has a second production caller, leave the signature and only add the trait.
- Do not move any interrupt-masking or `IrqCell` logic. The IF=0 discipline stays exactly where it is.

This is the smallest part of the plan. If M0 shows that the trait would have exactly one production implementation and no test value beyond what `ipc_manager` tests already give, drop B, record the finding in the impl log and keep the free function. Do not add a trait without a test that needs it.

### C. IPC manager tests on fakes

Add a recording fake that implements both `ForRegisteringFutures` and `ForSettlingReceives` in `ipc/ipc_manager.rs`'s test module, as `mailbox_manager.rs` already has (`FAKE_FUTURES`). Reuse its shape; share one fake between the two files only if a shared test module is cheaper than two copies (follow the `memory/test_blocks.rs` precedent from PR #210). Replace `manager_with_ports()` and `delivered_message()` in the tests that do not need the real registry. Keep at least one adapter-level test with the real registry (`FutureRegistryReceiver` delivering through the real registry), so the production wiring stays covered.

## Decisions taken

- **D1 — One `KstatsHost` trait.** The daemon has one consumer and about a dozen operations; the fake implements all of them. No domain split.
- **D2 — `serve_one` returns after one turn.** It makes the loop body testable without threads and makes the loop in `main` trivial.
- **D3 — Generic dispatch.** Same reason as PR #208: zero-sized production host, no vtable.
- **D4 — Globals stay behind the production host.** Same as D4 of the syscall plan.
- **D5 — B is conditional.** It lands only if M0 shows a test that needs it.
- **D6 — No change to `PROCESS_TABLE_SECTION` or any `IrqCell`.**

## Verification principles

- Each commit passes `cargo xtask check`, run per commit with the output captured to a file and the exit code recorded (`cmd > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail.
- The final head also passes `cargo xtask verify` on a quiet host, with the head SHA recorded next to the verdict (`AGENTS.md`, Toolchain notes). Hand-launched suites write their own start and end stamps.
- The suites that exercise this code: `kstats_mem` and `ps_listing` (the two replies), `rom_release` (parses `mem` output), `ipc_wake_latency` and the shell suites (IRQ delivery through the PS/2 path). Name them in the PR with exact commands and per-arch results.
- The `[IRQGUARD]` line must stay silent.
- Comments are frozen per file and only ratchet down; do not move a comment into a new file. The `unsafe` count must not rise.

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.opencode/skills/retro/SKILL.md`) and append friction events to `plans/kstatsd-host-seam-impl.md`.

### M0 — Pin the behaviour and settle the unverified claims

1. `rg deliver_irq_event kernel arch` and `rg 'deliver_to_service' kernel arch`: list callers and tests; decide whether part B lands.
2. List the existing tests that pin the daemon's behaviour (the four in `kstatsd.rs`) and the IPC manager behaviours the plan will move to fakes.
3. Add a test that drives the real daemon logic for the process-table reply once (the present tests cover the snapshot and the dead-connection drop, not the row encoding end to end), so M1's fake-driven tests have an adapter-level twin.

Gate: `cargo xtask check`. These tests pass unchanged on the last commit.

### M1 — `KstatsHost` and `serve_one` (change A)

1. Add the trait, `KernelKstatsHost`, `serve_one`, the `Served` enum and the host-taking `reply_process_table`; rewrite `main`.
2. Add fake-host tests: a snapshot request produces one `send` with the encoded snapshot and the request's connection id; an unknown op produces none; `accept` returning `None` yields `NoMessage` without a send; `await_request` returning `None` is ignored; a process-table request calls `process_rows` once, reads `group_bytes` once per row, then `write_table` then `send` in that order, with the token encoded in the payload; `write_table` failing means no `send`; a connection handle that does not unpack means no `write_table`; an empty process table is encoded and sent.
3. Update the unsafe/comment baselines only if `check-style` reports a decrease.

Gate: `cargo xtask check`; M0 tests unchanged.

### M2 — IPC manager tests on fakes (change C)

1. Add the shared recording fake (or a second copy, with the reason in the impl log).
2. Move the tests that only need futures recorded to it; keep one real-registry adapter test.
3. Record how many `services()` calls remain in `ipc/*.rs` tests, and why each remains. The survey baseline: 28 in the non-`kstatsd` IPC files.

Gate: `cargo xtask check`.

### M3 — IRQ delivery port (change B, conditional)

Only if M0 allows. Add `ForDeliveringEvents`, the production struct, the parameterised `deliver_irq_event`, and a recording-fake test of the IRQ event frame (`system::irq::encode_irq_event`, `KERNEL_EVENT_CONN`, service name from `SOURCE_NAMES`).

Gate: `cargo xtask check`.

### M4 — Documentation

1. `docs/architecture/kstatsd-and-rom.md`: describe `KstatsHost`, `serve_one` and the production host in one short paragraph; keep every invariant word for word.
2. If part B landed, note the delivery port in `docs/architecture/ipc-and-futures.md` or `scheduling-and-interrupts.md` (whichever names `deliver_to_service`; grep first).
3. Answer the seven review questions of the design checklist in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host. Record the head SHA.
2. `date -Is > verify.start; cargo xtask verify > verify.log 2>&1; echo "exit=$?" >> verify.log; date -Is > verify.end`. Read the stage list; a truncated log means the suite never ran.
3. Quote per-arch results for `kstats_mem`, `ps_listing`, `rom_release`, `ipc_wake_latency`.
4. `[IRQGUARD]` must stay silent.

## Risks

- **A blocked wait holds nothing.** `await_request` switches context. The host must not keep a `KernelCell` borrow across it; the current code takes a fresh `services()` borrow for each call.
- **Interrupt context.** `deliver_to_service` runs from IRQ handlers. Whatever B changes must keep it allocation-light and must not add a lock. If in doubt, drop B (D5).
- **Order of the process-table reply.** The section acquire, the row snapshot, the per-row memory reads and only then the encode, write and send. A test pins it.
- **Test-only surface.** Fakes and the shared fixture are `#[cfg(test)]`. No production item may exist only for them.
- **x86_32.** No atomics wider than 32 bits, no floating point, no `cpuid`. The daemon is cold; trait dispatch is static.

## Out of scope

- Retiring the `services()` locator (the production host still uses it).
- Changing the kstats wire (`system::kstats`), the service name or the reply shapes.
- The port-grant table (`plans/port-authority.md`) and the scheduler and resched ports (`plans/scheduler-resched-ports.md`), which are separate PRs and touch other files.
- Moving `kstatsd` out of the kernel (it is kernel-hosted by invariant).

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- `kstatsd::main` contains no `services()` or `kernel()` call; they live in `KernelKstatsHost`.
- Every branch of `serve_one` and of the process-table reply has a fake-host test.
- The IPC manager tests use a recording fake, with one real-registry adapter test kept.
- Every M0 test passes unchanged on the last commit.
- `cargo xtask check` is green on every commit; `cargo xtask verify` is green on the final head, with the head SHA and evidence in the PR.
- The `unsafe` and comment counts in `xtask/style-baseline.txt` do not rise.
- `docs/architecture/kstatsd-and-rom.md` names the host seam.
- `plans/kstatsd-host-seam-impl.md` holds the evidence and friction logs, and the PR description follows `.github/pull_request_template.md`.
