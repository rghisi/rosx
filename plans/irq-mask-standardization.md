# IRQ mask standardization — one interrupt-mask primitive, named preemption doors

> **Status:** planned (2026-12-07). Written against `main@5c52bfa` (PR #212 is merged). Nothing in this plan is built yet.
> **Origin:** a survey of every place the kernel masks and restores interrupts, started as groundwork for later SMP work. The survey found the same "was IF on, mask, restore" logic written twice, and a second, software "disable" flag written by hand at many sites. The SMP discussion itself is out of scope here and is recorded in M4 as a decision record.
> **Evidence base:** a read of `kernel/src/irq_guard.rs`, `kernel/src/memory/memory_manager.rs`, `kernel/src/state.rs`, `kernel/src/kernel.rs`, `kernel/src/task.rs`, `kernel/src/platform/output.rs`, `arch/x86_32/src/cpu.rs`, `arch/x86_64/src/context_switching.S`, `docs/architecture/scheduling-and-interrupts.md` and `docs/rationale/kernel-manager-send.md`, plus a grep of `kernel/`, `arch/` and `system/` for `enable_interrupts`, `disable_interrupts`, `are_interrupts_enabled` and `preemption_enabled`. Function names are cited instead of line numbers because these files change often; re-verify every claim before editing. Nothing here was built or run by the author of this plan. Claims the author could not prove are marked **unverified** and routed to the milestone that must prove them.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/scheduling-and-interrupts.md` first.

## Goal

Every kernel-side critical section that masks interrupts goes through one primitive, and every change of the preemption state goes through a few named methods. The arch assembly that masks at entry and unmasks at user return stays per-arch, but it is bound to one written contract and a gate keeps new variants out.

- **A. One mask primitive.** `irq_guard.rs` owns the only code that reads the CPU's IF, clears it and restores it. `IrqCell` is that primitive plus the re-entry tripwire. `MemoryManager` stops carrying its own copy.
- **B. Named preemption doors.** The `preemption_enabled` bool is private to `state.rs`. Its writers are four named methods. The two "save, forbid, restore" sites share one helper.
- **C. A contract and a gate.** `docs/architecture/scheduling-and-interrupts.md` names the three doors through which interrupt state changes. A `cargo xtask check` rule fails a new direct call to the `Cpu` mask methods outside the allow-listed files.

Behaviour on both architectures does not change. This is a refactor: no ABI change, no change in `system/`, `protocol/*` or `usrlib`, no new `unsafe`, no new atomics and no change in what user space observes.

## Corrections to the earlier proposal

The first sketch of this work (in the conversation that led to this plan) said two things this survey does not support:

- **"A nesting `PreemptGuard` counter."** Only two sites save and restore the previous value, `schedule_with_task_handle` and `kill_task`. Every other write is an absolute set: the context-switch edges in `state.rs` and the three task entry wrappers. A counter would clash with those absolute sets unless the count were per task. The plan keeps today's save/restore semantics and defers a counter to the SMP decision record.
- **"Merge the allocator into `IrqGuard`."** `IrqCell::acquire` also does two atomic read-modify-writes on its depth counter and can print from inside its section. The allocator is the hottest masked path. The plan puts the allocator on a mask-only primitive that sits *below* `IrqCell` (D2).

## Today

### Five ways the kernel touches interrupt state

| # | Variant | Where | What it does |
|---|---|---|---|
| 1 | `IrqCell::acquire` and `Drop for IrqGuard` | `kernel/src/irq_guard.rs`; 18 `acquire()` sites: `SCHED_SECTION` ×3 in `scheduler/scheduler.rs`, `FUTURE_SECTION` ×11 in `future/mod.rs`, `MAILBOX_SECTION` ×3 in `ipc/mailbox_manager.rs`, `PROCESS_TABLE_SECTION` ×1 in `kstatsd.rs` | Bumps a depth counter (the `[IRQGUARD]` tripwire), reads IF through `GUARD_CPU`, clears it, restores it on drop. |
| 2 | Hand-written save, disable, restore | `MemoryManager::with_tiers` and `MemoryManager::stats` in `memory/memory_manager.rs` | The same save/disable/restore, twice. It gates on `is_setup`, reads its own `cpu` field (set by `MemoryManager::setup`), has no RAII and no tripwire. |
| 3 | The `preemption_enabled` flag | `state.rs` (`switch_to_task`, `switch_to_scheduler`), `kernel.rs` (`start`, `schedule_with_task_handle`, `terminate_with_status`, `kill_task`, `maybe_resched`), `task.rs` (`idle_entry`, `task_wrapper`, `elf_task_wrapper`) | A public bool in `ExecutionState` written at 14 sites in three idioms: save/forbid/restore (2 sites), absolute set at a context edge or task entry, and forbid-and-never-restore (`terminate_with_status`, which does not return). |
| 4 | Unconditional enable | `Kernel::start`, `idle_entry` | Boundary enables, not critical sections. |
| 5 | Asm masking | `swap_context` `cli` on both arches; syscall entry: `SFMask` on x86_64, `cli` in `int80_handler` on x86_32; the user-return boundary: `or r11,0x200` on x86_64, `or [esp+8],0x200` before `iretd` on x86_32 | Per-arch by necessity. |

Variants 1 and 2 are the duplication this plan removes. Variant 3 is a second mechanism with no helper. Variants 4 and 5 are legitimate boundaries that need a written contract, not a refactor.

`Kernel::interrupts_enabled` (a thin wrapper over `Cpu::are_interrupts_enabled`) appears to have no caller. **Unverified:** confirm with `rg 'interrupts_enabled\(\)' kernel arch` at M0.

### Why the allocator has its own copy

**Unverified.** The plan does not know why `with_tiers` was written by hand. The candidates are: the allocator runs before `irq_guard::init_cpu`, the tripwire's `kprintln!` could allocate and recurse, or the copy predates `IrqCell`. What the read did show:

- `irq_guard::init_cpu` runs in `Kernel::new`, before `MemoryManager::setup` in `Kernel::setup` (the call is `#[cfg(not(test))]`), and `GUARD_CPU` is `None` until then, which `IrqCell::acquire` already tolerates (`saved_if` false).
- No code in `kernel/`, `arch/` or `system/` calls `enable_interrupts()` except `Drop for IrqGuard`, `Kernel::start` and `idle_entry`. IF is therefore 0 from reset until `Kernel::start`, so an allocator that masks a little earlier than today changes nothing.
- `platform::output::print` goes through `KernelWriter` to `KernelOutput::write_str` and does not allocate in `kernel/`. The arch `KernelOutput` implementations are **unverified**.

M0 settles the history and the arch outputs.

### The allocator tests do not pin masking

The existing allocator tests build a `MockCpu` whose `are_interrupts_enabled` returns false, so no test shows the allocator masks and restores. `irq_guard.rs` has a `StubCpu` that does count, but it is private to that file's tests.

## Design

### A. One mask primitive

In `kernel/src/irq_guard.rs`:

```rust
pub(crate) struct IrqMask { saved_if: bool }
pub(crate) fn mask_interrupts() -> IrqMask;
```

- `mask_interrupts` reads `GUARD_CPU`, records whether IF was on, clears IF, and returns the guard. `Drop for IrqMask` re-enables IF only when it was on. With no CPU installed it does nothing, as `acquire` does today.
- `IrqGuard` holds `{ cell, mask: IrqMask }`. `IrqCell::acquire` increments the depth, calls `trip` on re-entry, then calls `mask_interrupts`. `Drop for IrqGuard` decrements the depth in its body and the field drop then restores IF, so the order stays "depth first, IF second" as it is today.
- `MemoryManager::with_tiers` and `stats` call `mask_interrupts()` and hold the guard for their body. The fields `cpu` and `is_setup`, the method `MemoryManager::setup` and the `Cpu`/`AtomicBool` imports go. `Kernel::setup` no longer passes the CPU to the memory manager.
- `StubCpu` moves to a `#[cfg(test)] pub(crate)` module in `irq_guard.rs` so the allocator tests can count masks with the same stub, under the same `locked_cpu()` lock.

The allocator takes no depth counter and prints nothing, so its hot path gains no atomic read-modify-write.

### B. Named preemption doors

In `kernel/src/state.rs`, the field `preemption_enabled` becomes private and gains:

```rust
pub(crate) fn preemption_allowed(&self) -> bool;
pub(crate) fn allow_preemption(&mut self);
pub(crate) fn forbid_preemption(&mut self);
```

In `kernel/src/kernel.rs`:

```rust
pub(crate) fn without_preemption<R>(&mut self, run: impl FnOnce(&mut Kernel) -> R) -> R;
```

- `without_preemption` saves the flag, forbids, runs the closure, restores the saved value. It is the only home of the save/forbid/restore idiom. `schedule_with_task_handle` and `kill_task` call it.
- It takes the whole `Kernel`, not a guard over `ExecutionState`, because `kill_task` reads `current_task` while the flag is down; a guard that borrows `execution_state` would block that read. **Unverified:** that the closures compile without cloning state. M3 proves it.
- `terminate_with_status` keeps an explicit `forbid_preemption()`: it never returns, so no restore exists. The context edges in `state.rs` and the three task wrappers call `allow_preemption`/`forbid_preemption`. `maybe_resched` calls `preemption_allowed`. Test code that writes the field uses the setters.
- The flag stays separate from IF. The kernel runs with IF=0 in every section; the flag decides only whether `maybe_resched` may force a switch at the two tails. They are two mechanisms for two jobs, and this plan does not merge them.

### C. The contract and the gate

`docs/architecture/scheduling-and-interrupts.md` gains one short passage, "Interrupt state changes through three doors":

1. **Critical sections** use `mask_interrupts()` or an `IrqCell`. No other kernel code calls `Cpu::disable_interrupts`, `Cpu::enable_interrupts` or `Cpu::are_interrupts_enabled`.
2. **Boundaries** are `Kernel::start` and `idle_entry`. They call `enable_interrupts` directly, by name, and nothing else does.
3. **Arch entry and exit** are asm: `swap_context` clears IF; syscall entry clears IF (`SFMask` or `cli`); the only IF=1 transition from kernel to task is the user-return instruction (`sysret` with `or r11,0x200`, `iretd` with `or [esp+8],0x200`). Both arches must meet the same contract: IF=0 from entry, IF=1 only at user return.

The gate rule: a new check in `cargo xtask check` (in `check_style.rs` or a new stage, decided at M4) fails when a `.disable_interrupts(`, `.enable_interrupts(` or `.are_interrupts_enabled(` call appears in `kernel/src` outside `irq_guard.rs`, `kernel.rs` and `task.rs`. Trait impls and definitions are not calls and do not count. The allow-list lives in a small file under `xtask/`. **Unverified:** `rust_scan::count_words` strips comments and strings; M4 confirms it can match a method-call form, or uses a plain line scan over comment-stripped code.

## Decisions taken

- **D1 — One implementation of save, mask, restore.** `mask_interrupts` is the only place that reads IF and clears it. The alternative, leaving the allocator's copy, keeps two code paths that an SMP change must find and replace together.
- **D2 — The allocator uses `IrqMask`, not `IrqCell`.** `IrqCell` adds two atomic read-modify-writes and a print path. The allocator is the hottest masked path and must not print. A re-entry tripwire on the allocator is a possible later addition (`docs/todo/`), not part of this plan.
- **D3 — `GUARD_CPU` stays.** The primitive still reads the CPU through the existing static. Replacing it with per-CPU state belongs to the SMP decision record.
- **D4 — A closure helper, not a guard, for preemption.** `without_preemption(|kernel| ...)` fits `kill_task`'s borrow pattern. RAII is only worth its borrow cost when a panic path must restore; a panic in the kernel does not return.
- **D5 — No preemption counter.** Two save/restore sites do not justify a counter, and a counter does not compose with the absolute sets at context edges. Revisit with SMP.
- **D6 — The flag stays separate from IF.** They answer different questions. Merging them would change `maybe_resched`.
- **D7 — The gate is an allow-list of files, not a count.** The set of files that may touch IF is small and stable. A count would hide a new site inside an allowed file; the allow-list is already tight at three files.
- **D8 — `AGENTS.md` is not edited here.** Its invariants index and "Rules enforced by `cargo xtask check`" list would each gain a line. Per the retro rules, the wording goes in the PR description as a diff for approval.

## Verification principles

- Each commit passes `cargo xtask check`, run per commit with the output captured to a file and the exit code recorded (`cargo xtask check > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail.
- The final head also passes `cargo xtask verify` on a quiet host, run alone, per the `AGENTS.md` Toolchain notes. Confirm no `qemu-system-x86` process and a low load average first, capture the log to a file, and read the verdict from the stage list.
- **The allocator is on every path.** The integration suites on both architectures are the behavioural proof, and `[IRQGUARD]` must stay silent. `tests-integration/tests/rom_release.rs` asserts that line absent; the final evidence also greps every boot log it can reach.
- **A behaviour claim names the check that pins it, and that check runs against the real entity.** Masking claims about the allocator are pinned by a test over the real `MemoryManager` with the counting `StubCpu`, not by a fake that always reports IF off.
- **Comment baseline.** `xtask/style-baseline.txt` freezes existing comments per file. A comment moved to a new file counts as new and fails the gate. Delete comments instead of moving them, and keep the short `unsafe` doc comments that the rules require. Run `cargo xtask check-style --update-baseline` when it reports a decrease, with no `--allow-increase`. The `unsafe` count for `kernel` must not rise.
- **x86_32.** The plan adds no atomics, no floating point and no `cpuid`. State the release kernel size before and after on both arches in the PR.

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.opencode/skills/retro/SKILL.md`) and append friction events to `plans/irq-mask-standardization-impl.md`.

### M0 — Pin the behaviour and settle the unverified claims

1. Run `rg 'interrupts_enabled\(\)' kernel arch` and record whether `Kernel::interrupts_enabled` has a caller.
2. Run `rg 'enable_interrupts\(\)|disable_interrupts\(\)|are_interrupts_enabled\(\)' kernel arch system` and record every call site. The expected set is `Drop for IrqGuard`, `IrqCell::acquire`, `Kernel::start`, `idle_entry`, `with_tiers`, `stats` and `Kernel::interrupts_enabled`. Anything else changes the plan.
3. Run `git log -S'is_setup' -- kernel/src/memory/memory_manager.rs` and read the commit that introduced it. Record why the allocator did not use `IrqCell`. If the reason is the recursion hazard, record whether `mask_interrupts` avoids it (it does not print).
4. Read the arch `KernelOutput` implementations and record whether any allocates.
5. Record the call sites of `MemoryManager::setup` (expected: `Kernel::setup` and two allocator unit tests).
6. Add tests against the current code, using the moved `StubCpu` (extract it to the `#[cfg(test)]` module in this commit):
   - the allocator entry points (`alloc`, `dealloc`, `realloc`, `allocate`, `free_owned`, `sweep_group`, `group_bytes`, `release_held`) and `stats` each disable IF once and re-enable it once when IF was on;
   - the same entry points leave IF off and do not call `enable_interrupts` when entered masked;
   - `kill_task` and `schedule_with_task_handle` leave `preemption_enabled` as they found it, for both starting values.

   The allocator tests install the stub twice for now (`manager.setup(stub)` and `init_cpu(stub)`) because the old code reads its own CPU. M1 deletes the first line; that wiring line is the only expected textual change to these tests.
7. Record the allocator benchmark that exists (`apps/bench`, `benchmarks/`) and take a baseline on both arches for M1.

Gate: `cargo xtask check`.

### M1 — Put the allocator on the one primitive (change A)

1. Add `IrqMask` and `mask_interrupts()`; rebuild `IrqCell::acquire` and `Drop for IrqGuard` on it, keeping the depth-then-IF order.
2. Replace both hand-written windows in `MemoryManager` with `mask_interrupts()`. Delete `cpu`, `is_setup`, `MemoryManager::setup`, the unused imports and the call in `Kernel::setup`.
3. Update the M0 allocator tests: the `manager.setup(...)` line goes and nothing else changes.
4. Update the doc comment on `unsafe impl Send for MemoryManager` and `docs/rationale/kernel-manager-send.md`, which today name `with_tiers` and "its own inline interrupt-disabled window". A claim in a document is a contract; it changes in the commit that changes the code.
5. Add tests for the primitive: `mask_interrupts` with no CPU installed is a no-op; with IF on it clears and restores; nested masks restore only the outermost.
6. Record the release kernel size on both arches and the allocator benchmark against the M0 baseline.

Gate: `cargo xtask check`; the M0 tests pass with the one wiring change.

### M2 — Delete the caller-less surface

1. Delete `Kernel::interrupts_enabled` if M0 found no caller. If it has a caller, record it and skip the deletion.
2. Delete any import or trait method that this leaves without a production caller. `Cpu::are_interrupts_enabled` stays: `mask_interrupts` calls it.

Gate: `cargo xtask check`.

### M3 — Name the preemption doors (change B)

1. Make `preemption_enabled` private to `state.rs`; add `preemption_allowed`, `allow_preemption` and `forbid_preemption`.
2. Add `Kernel::without_preemption`. Rewrite `schedule_with_task_handle` and `kill_task` over it. `terminate_with_status` calls `forbid_preemption` and keeps no restore.
3. Rewrite the context edges in `state.rs`, the three task wrappers, `Kernel::start`, `maybe_resched` and the test installer (`install_stub_kernel`) over the setters.
4. The M0 preemption tests pass unchanged. Add one test that `without_preemption` restores both `true` and `false`, and that a nested call restores the outer value.
5. State the stack-depth effect: the helper is `#[inline]` and adds no frame in the release kernel. Confirm with the existing stack watermark tests and the release kernel size on both arches.

Gate: `cargo xtask check`.

### M4 — Contract, gate and follow-up record (change C)

1. Add the "three doors" passage to `docs/architecture/scheduling-and-interrupts.md`. Update invariant 1 there: `IrqGuard` sections cover the scheduler, the future registry, the mailbox manager and the kstatsd process table, and the allocator uses `mask_interrupts`. Grep `docs/` for `with_tiers`, `IrqGuard` and `preemption_enabled`, and update each hit. Files under `plans/` are history; leave them.
2. Add the gate rule and its allow-list file. Prove it by a deliberate violation: add a `.disable_interrupts()` call to a file outside the allow-list, run `cargo xtask check`, record the failure, remove the call. Record the failing output in the impl log.
3. Write `docs/decisions/smp-lock-primitive-deferred.md` (`status: open`, `revisit-when: work on a second CPU starts`). `Question`: what replaces IF=0 as the cross-CPU exclusion. `Chosen`: nothing now; every critical section goes through one primitive, so the swap is local. `Alternatives`: IRQ-saving spinlocks that own their data, a big kernel lock released at the user-return boundary, per-CPU runqueues and state, lock-free mailbox and future completion, a master-core kernel, a multikernel. `Consequences`: the preemption counter (D5) and `GUARD_CPU` (D3) are revisited there.
4. Put the proposed `AGENTS.md` wording for D8 in the PR description as a diff. Do not edit `AGENTS.md`.
5. Answer the seven review questions of the design checklist in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host.
2. `cargo xtask verify > <scratch>/verify.log 2>&1; echo $?`. Read the stage list in the log; a truncated log means the suite never ran. Record the head SHA with the result.
3. Quote the per-arch results of the suites that allocate and switch under load (the shell, IPC, ATA, `ne2k` and `rom_release` suites), with exact commands.
4. If `[IRQGUARD]` appears in any boot log, stop: the refactor changed an interrupt property.
5. Record the release kernel size and the allocator benchmark for both arches against the M0 baseline.

## Risks

- **Drop order.** `Drop for IrqGuard` must decrement the depth before IF is restored. Rebuilding it on `IrqMask` changes who owns the restore; M1's primitive tests pin the order.
- **Test coupling through `GUARD_CPU`.** After M1 the allocator reads a global that `irq_guard` tests overwrite. The kernel unit suite already requires `--test-threads=1`; tests that count masks take `locked_cpu()`. A shuffled run (`-Z unstable-options --shuffle-seed N`) in M1 checks that no allocator test depends on another test's stub.
- **Earlier masking.** After M1 the allocator masks from `init_cpu` on, not from `MemoryManager::setup`. IF is 0 in that window, so no behaviour changes; the grep in M0 step 2 is the evidence, and an M1 test covers the "entered masked" path.
- **Allocation inside the primitive.** `mask_interrupts` must not allocate. It makes two `Cpu` calls and builds a value on the stack.
- **Borrow shape of `without_preemption`.** If a call site needs state held across the closure, do not widen the helper; keep that site explicit and record it.
- **Gate false positives.** Test doubles define `enable_interrupts` and call it on themselves. The rule matches dot-calls in non-test code of non-allow-listed files only; M4 proves it against the current tree before adding the deliberate violation.
- **x86_32.** No atomics, no floating point, no `cpuid`. The 486 baseline pays nothing new; the kernel size record is the evidence.

## Out of scope

- Choosing and building the cross-CPU primitive (spinlock, big kernel lock, per-CPU state). M4 records the decision; the work is a later plan.
- Merging the two arch syscall entry paths. `SFMask` plus `or r11,0x200` and `cli` plus `or [esp+8],0x200` are different instructions for the same contract; the contract is written down, the asm is not touched.
- A preemption counter (D5) and replacing `GUARD_CPU` (D3).
- Replacing `KernelCell` and the `kernel()` / `services()` accessors.
- Auditing which `FutureRegistry`, `Scheduler` and `MailboxManager` methods take their section and which do not (for example `Scheduler::step`, `set_idle_task` and `handle_termination`, and the registry's `get` and `borrow_mut`). That is correct today because IF is 0, and it is wrong under SMP. Write a `docs/todo/` file if M0 or M1 finds a hole; do not fix it here.
- A re-entry tripwire on the allocator (D2).

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- `irq_guard.rs` holds the only code that reads IF, clears it and restores it; `MemoryManager` has no `cpu` field, no `is_setup` and no `setup` method.
- `preemption_enabled` is private to `state.rs`, and its writers are four named methods plus `Kernel::without_preemption`.
- `Kernel::interrupts_enabled` is gone if it had no caller.
- A gate rule fails a direct `Cpu` mask call outside the allow-listed files, proven by a recorded deliberate violation.
- `docs/architecture/scheduling-and-interrupts.md` states the three doors and both arch entry paths against one contract; `docs/rationale/kernel-manager-send.md` matches the code.
- `docs/decisions/smp-lock-primitive-deferred.md` exists and is open.
- Every M0 test passes on the last commit with only the wiring change recorded in M1.
- `cargo xtask check` is green on every commit; `cargo xtask verify` is green on the final head, with the evidence in the PR.
- The `unsafe` and comment counts in `xtask/style-baseline.txt` do not rise; the release kernel size and the allocator benchmark on both arches are recorded.
- `plans/irq-mask-standardization-impl.md` holds the evidence and friction logs, and the PR description follows `.github/pull_request_template.md`.
