# IRQ mask standardization — implementation evidence log

Parent document: `plans/irq-mask-standardization.md`. Base: `main@5c52bfa`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Host and toolchain

- Host: Linux 7.0.0-38-generic x86_64, 4 CPUs, load average 0.05 at the start of the work; QEMU 10.2.1; mtools 4.0.49.
- Toolchain: `rust-toolchain.toml` nightly — rustc 1.101.0-nightly (0abfedbc7 2026-10-02), cargo 1.101.0-nightly (f3865b2a4 2026-09-29).

## Decisions taken

- **R1 — the branch rebased onto `main@0beaa54` (#213) before work started, and #213 pre-implements part of M3.** The plan was written against `main@5c52bfa`; #213 ("scope the no-preempt window") landed on top. The PR branch (one plan-file commit) rebased with no conflicts, and every plan claim was re-verified against the rebased tree (M0 below). #213 already provides `Kernel::without_preemption`, builds `schedule_with_task_handle` and `kill_task` on it, and pins it with tests (`without_preemption_runs_the_closure_disabled_and_restores_an_enabled_flag`, `without_preemption_restores_a_disabled_flag`, `nested_without_preemption_restores_each_level`, the four `kill_task`/`schedule` restore-and-keep tests, and `schedule_restores_preemption_when_the_registry_refuses`). M3 shrinks to: the private field plus `preemption_allowed`/`allow_preemption`/`forbid_preemption`, `terminate_with_status` over `forbid_preemption`, and rewriting the remaining direct writes — the `state.rs` context edges, the three task wrappers, `Kernel::start`, `maybe_resched`, the `ExecutionState` literal in `Kernel::new`, and the test installer `stub_kernel`. D1–D8 stand unchanged.
- **R2 — the M0 allocator tests pin the window at the safe entry points only; the five unsafe entry points are argued, not called.** Plan M0 step 6 names nine entry points plus `stats`, but the plan also pins the `unsafe` count ("must not rise") and `check-style` counts every `unsafe` token in `kernel/src`, test code included: calling `alloc`, `dealloc`, `realloc`, `free_owned` or `sweep_group` from a test adds one token each (the first draft added 14 and failed the gate: "unsafe: kernel has 388, baseline allows 374"). The tests therefore pin `allocate`, `group_bytes`, `release_held` and `stats`. Coverage argument: `allocate`, `group_bytes` and `release_held` run the one `with_tiers` window the five unsafe entry points also run (the `GlobalAlloc` impls and `free_owned`/`sweep_group` are one-line delegations into it), and `stats` pins the second hand-written window; M1 replaces both windows with the single `mask_interrupts()` call and pins the primitive directly (M1 step 5), so no entry-point-specific masking logic exists anywhere. No baseline raise, no gate loosening.

## Milestones

### M0 — pin the behaviour

Survey re-run against the rebased tree (`0beaa54` + the plan commit); every claim re-verified before editing, as the plan requires.

1. **`Kernel::interrupts_enabled` has no caller.** `rg '\.interrupts_enabled\(' kernel arch system usrlib apps` matches only the definition itself (`pub fn interrupts_enabled` in `kernel/src/kernel.rs`). Deleted in M2.
2. **The mask call-site set is exactly the plan's expected set.** `rg 'enable_interrupts\(\)|disable_interrupts\(\)|are_interrupts_enabled\(\)' kernel arch system` matches: `IrqCell::acquire` and `Drop for IrqGuard` (`kernel/src/irq_guard.rs`), `Kernel::start` (`kernel/src/kernel.rs`), `idle_entry` (`kernel/src/task.rs`), `with_tiers` and `stats` (`kernel/src/memory/memory_manager.rs`), the body of `Kernel::interrupts_enabled` (`kernel/src/kernel.rs`), and the `irq_guard.rs` tests. Nothing else; #213 added no new site.
3. **Why the allocator carries its own window: history, not a recorded decision.** `git log -S'is_setup' -- kernel/src/memory/memory_manager.rs`: the `is_setup`/`cpu` window was introduced by `d78c441` (2026-02-19, "[Kernel+Memory] Improve initialization and bootstrapping"), when the allocator was a `locked_heap` design. `irq_guard.rs`/`IrqCell` appeared later, in `bbdaafc` (#97, "Fix the x86_32 IPC wake-path race"), whose diff touches no memory file. The allocator was never migrated, and no recursion-hazard decision is recorded anywhere. The hazard is real but belongs to `IrqCell`'s tripwire (`kprintln!` can allocate); `mask_interrupts` prints nothing, so the new primitive does not inherit it.
4. **The arch `KernelOutput` implementations do not allocate.** `FramebufferOutput` (`arch/x86_64/src/framebuffer.rs`) is an in-place `Once<Mutex<Writer>>` plus a byte loop; `VgaOutput` (`arch/x86-generic/src/vga_buffer.rs`) the same shape; `QemuDebugConsole` (`arch/x86-generic/src/debug_console.rs`) writes ports. `rg 'Box|vec!|alloc::|Vec<'` over the three plus `kernel/src/platform/output.rs`: no match. The print path reachable from a masked section cannot allocate on either arch.
5. **`MemoryManager::setup` callers are exactly as the plan expects.** `Kernel::setup` (`#[cfg(not(test))]`, `kernel/src/kernel.rs`) and the two unit tests `alloc_with_cpu_setup_returns_non_null` and `alloc_with_task_owner_and_cpu_setup_returns_non_null` (`kernel/src/memory/memory_manager.rs`).
6. **Tests.** The preemption bullet is already pinned by #213 (decision R1 lists the tests). The allocator bullet is new in this commit: `StubCpu`, `leak_stub` and `locked_cpu` moved to a `#[cfg(test)] pub(crate) mod test_support` in `kernel/src/irq_guard.rs`; `allocator_windows_mask_once_and_restore_when_interrupts_were_on` and `allocator_windows_keep_interrupts_off_when_entered_masked` pin the window at `allocate`, `group_bytes`, `release_held` and `stats` (decision R2 for the five unsafe entry points). Both tests wire the stub twice (`manager.setup(stub)` and `init_cpu(stub)`); M1 deletes the first line and nothing else changes. Kernel units: **701 passed, 0 failed** (699 before plus the 2 new).
7. **Benchmark baseline.** Recorded: `apps/bench` ships `alloc` (alloc_pairs), `alloc_cached`, `alloc_churn` and `yield`; `benchmarks/` holds stale x86_64 captures from 2026-11 (pre integration-speed-up, not comparable); the `bench_baseline` gate needs a host-recorded `.bench-history/` baseline (none on this host — the same host fact #213 recorded in `plans/scheduler-resched-ports-impl.md`). The per-arch allocator workload protocol is the ignored test `bench_allocator` (`tests-integration/tests/bench_allocator.rs`: `alloc_cached` + `alloc_churn`, machine-readable `bench.*.best` lines, BAD-FREE assertion). Baseline runs at the M0 commit: see below.

Gate: `cargo xtask check > /tmp/opencode/pr214/m0-check.log 2>&1; echo $?` — exit 0, last line `==> check: all stages green` (first attempt failed on the unsafe ratchet from the test draft, decision R2; fixed at the cause, never the gate). Stamps `/tmp/opencode/pr214/m0-check.{start,end}`.

### M1 — allocator on the one primitive

Not started.

### M2 — delete the caller-less surface

Not started.

### M3 — name the preemption doors

Not started.

### M4 — contract, gate and follow-up record

Not started.

### V — merge evidence

Not started.

## Friction log

Format and cause classes: `.opencode/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | first draft of the masking tests called the five unsafe entry points; `cargo xtask check` failed with "unsafe: kernel has 388, baseline allows 374" because the ratchet counts `unsafe` tokens in test code — the plan's nine-entry-point test list and its "unsafe count must not rise" rule collide and the collision was not visible at plan time | PLAN-DEFECT | 1 round