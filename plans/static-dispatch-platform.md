# Static Dispatch Platform — replace boot-time `dyn` injection with a compile-time `Platform`

> **Status:** planned (2026-12-10). Written against `main@1b76b1d`. Nothing in this plan is built yet.
> **Origin:** the kernel survey of runtime `dyn` injection requested in the `plan-feature` discussion of 2026-12-10. The maintainer's goal: avoid unnecessary dynamic indirection to cut overhead on the kernel's critical sections and hot paths. Runtime algorithm selection may be lost for simplicity; a static layer that routes to dynamic dispatch can bring it back later.
> **Evidence base:** `kernel/src/kconfig.rs`, `kernel/src/scheduler/{scheduler,mod,algorithm}.rs`, `kernel/src/kernel.rs`, `kernel/src/kernel_services.rs`, `kernel/src/kernel_ports.rs`, `kernel/src/state.rs`, `kernel/src/irq_guard.rs`, `kernel/src/task.rs`, `kernel/src/elf/mod.rs`, `kernel/src/ports/driven.rs`, `kernel/src/lifecycle/`, `kernel/src/ipc/{mailbox_manager,ipc_manager}.rs`, `arch/x86_64/src/main.rs`, `arch/x86_32/src/main.rs`, `docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md`, `docs/architecture/syscall-edge.md`, `plans/irq-mask-standardization.md` (benchmark recording precedent), `Cargo.toml` profiles, `apps/bench/`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first (`scheduling-and-interrupts.md`, `486-baseline.md`, `syscall-edge.md`). Load the `design-review` skill before P2 and P3 and the `record-unsafe-or-baseline-raise` skill before any `unsafe` token changes.

## Goal

A. Replace the hot-path `dyn` injections with generics, so each call is statically dispatched and inlinable: the scheduling algorithm and the scheduler's five ports (P1), then `Cpu`, `ElfArch` and `PortIo` behind one `Platform` trait that replaces `KConfig` (P2).
B. Remove the `KERNEL_PTR` singleton lookup from arch handlers by giving them one registered, type-erased context (P3), and put the `IrqCell`/`GUARD_CPU` interrupt mask on a statically dispatched route (P4).
C. Record before and after numbers for the scheduler path, the allocator (which takes interrupt-mask sections) and the release kernel size on both arches, so each phase's benefit is evidence and not belief.

Unchanged: the ABI, `system/`, `protocol/*`, the 486 feature floor, the rule that `kernel/` depends only on `system`. No phase adds a third-party dependency. P3 and possibly P4 touch `unsafe` and follow `record-unsafe-or-baseline-raise`.

## Today

Verified by reading the files named; counts by `grep`.

- `KConfig` (`kernel/src/kconfig.rs`) is a runtime struct: `cpu: &'static dyn Cpu`, `elf_arch: &'static dyn ElfArch`, `port_io: &'static dyn PortIo`, `port_pool`, `scheduler_factory: fn(SchedulerPorts) -> Box<Scheduler>`. Both arch `main.rs` files build it as a static.
- `Scheduler` (`scheduler/scheduler.rs:101`) holds `algorithm: Box<dyn SchedulingAlgorithm + Send>`. `push_ready`, `pick_next`, `requeue_after_run` and `should_preempt` are vtable calls on every step and tick.
- `SchedulerPorts` (`scheduler.rs:62`) holds five `&'static dyn` ports (`ForSwitchingTaskContext`, `ForCompletingExpiredTimers`, `ForReadingSystemTime`, `ForExpiringTimers`, `ForManagingTasks`). The production implementors are zero-sized statics in `kernel/src/kernel_ports.rs`. `SchedulerPorts::noop()` builds a placeholder that `Kernel::new` later replaces (`kernel.rs:76-84`).
- `Cpu` is held as `&'static dyn Cpu` in `Kernel` (`kernel.rs:46`), `ExecutionState` (`state.rs:44`) and the `GUARD_CPU` global (`irq_guard.rs:94`), and is passed as `&dyn Cpu` to `Task::prepare_entry`. `idle_entry` receives it as a `usize` that it casts back to `&'static dyn Cpu` (`task.rs:335`).
- `ElfArch` is `&dyn` in five functions of `kernel/src/elf/mod.rs` and `&'static dyn` in `TaskFactory` (`task.rs:232`).
- `PortIo` is `Kernel.ports.bus: &'static dyn PortIo` (`kernel.rs:38`), reached from `syscall/hosts.rs`.
- The kernel reaches itself through non-generic globals: `KERNEL_PTR` (`kernel.rs:30`), `KERNEL_SERVICES` (`kernel_services.rs:89`), `GUARD_CPU`. Four arch call sites use `kernel().maybe_resched()` (`arch/{x86_64,x86_32}/src/{cpu,interrupts}.rs`).
- The release profile is `opt-level = 2` with no LTO (`Cargo.toml`).
- Hexagonal ports with `&'static dyn` in `lifecycle/mod.rs` (six), `ipc/mailbox_manager.rs`, `ipc/ipc_manager.rs`, `KernelServices.timer_handler` and `ForGroupMemory` are test seams on cold paths. `Box<dyn Future + Send + Sync>` is heterogeneous (downcast through `as_any`). `KernelOutput` slices are a runtime multiplexer.
- `docs/architecture/syscall-edge.md` already states the precedent: "Dispatch is generic, not `dyn`: the syscall path runs with IF=0 and static dispatch costs nothing on a 486."
- **Unverified:** that the vtable calls are measurable on the hot paths. M0 settles it with `bench yield` and the allocator suites, and decides whether P4 runs.
- **Unverified:** that monomorphization does not grow the release kernel on x86_32. M0 records section sizes; each phase records the difference.
- **Unverified:** whether `Kernel<P>` can keep the existing `stub_kernel`-style unit tests (`kernel.rs:375`) with small edits. P2 settles it.

## Design

**Constraint.** The `kernel` crate cannot name arch types (arch depends on kernel) and Rust has no generic statics. Code reached without a type parameter (`kernel()`, `services()`, `IrqCell::acquire`, interrupt and syscall entry) cannot find a generic `P`. Route chosen: generics down to the entry point, and a type-erased locator at the arch edge (decision `static-dispatch-irqcell-mechanism` covers the `IrqCell` exception).

**P1 — scheduler.** `Scheduler<A: SchedulingAlgorithm, W: SchedulerWiring>`. `SchedulerWiring` is one trait with the five port types as associated types, not five type parameters. The production wiring is the ZST bundle over `kernel_ports.rs`; tests supply their own. `KConfig.scheduler_factory` and `SchedulerFactory` are deleted. `KernelServices.scheduler` holds a concrete alias in the kernel crate (`Scheduler<ActiveAlgorithm, ProductionWiring>`), where `ActiveAlgorithm` is `MlfqStrategy` outside `cfg(test)` and `FifoStrategy` inside it. The alias is the interim home of the choice; P2 moves it onto `Platform`. The two-phase `noop()` then replace init (`kernel.rs:76-84`) is replaced by constructing the scheduler once with its final wiring; if that needs a reorder, record it in the impl log.

**P2 — `Platform`.** `trait Platform { type Cpu: Cpu; type ElfArch: ElfArch; type PortIo: PortIo; type Algorithm: SchedulingAlgorithm; const PORT_POOL: &'static [PortRange]; ... }`. `KConfig` becomes this trait, implemented once per arch on a unit struct. `Kernel<P>`, `ExecutionState<C>`, `TaskFactory<E>` become generic; the five `elf/mod.rs` functions take `impl ElfArch`; `Task::prepare_entry` takes `&impl Cpu`. Principles: the kernel stays the single authority on invariants; the trait carries the contract, not mechanism; hardware stays behind HAL traits. `Kernel::start` and `idle_entry` stay the named interrupt-state boundaries.

**P3 — locator.** `Kernel<P>` is created by an arch entry function monomorphized in the arch crate, which registers one erased context (a pointer plus per-arch monomorphized function pointers for `maybe_resched`, `request_resched`, syscall handling). `kernel()` and `KERNEL_PTR` go away; arch handlers call through the context. This is the direction named by `docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md`, which the last milestone of P3 deletes. The exact type and name are decision `static-dispatch-locator-shape` (default: one `struct KernelEntry` of function pointers plus one `*mut ()`, set once after `Kernel::new`). The erased cast is the only new `unsafe`; its count and rationale go through `record-unsafe-or-baseline-raise`.

**P4 — interrupt mask.** `IrqCell::acquire`, `Drop for IrqGuard` and `mask_interrupts()` call `Cpu` through `GUARD_CPU`. The default route is the Platform route: code inside `Kernel<P>` takes `P::Cpu` statically and `GUARD_CPU` shrinks to the few free-standing statics. The fallback is a link-time seam (`extern "Rust"` supplied by the arch crate), which needs an `unsafe` baseline record and, to inline, an LTO decision (`static-dispatch-lto`). P4 runs only if M0 shows the vtable cost on the allocator or yield benchmarks; otherwise it is recorded as a `docs/todo/` item and the plan finishes at P3.

**Stays `dyn`.** `lifecycle/` ports, `mailbox_manager`/`ipc_manager` ports, `timer_handler`, `ForGroupMemory`, `Box<dyn Future>`, `KernelOutput` (decision `keep-hexagonal-ports-dyn`).

**Docs.** `AGENTS.md` ("Subsystems are pluggable by trait at boot time"), `docs/architecture/scheduling-and-interrupts.md` and `docs/architecture/syscall-edge.md` are updated in the commit that changes the code they describe, except any lesson that changes a rule, which is a proposal landing only after approval in its own commit.

## Milestones

### M0 — pin the behaviour and take the baselines

1. Record the call sites: `rg 'dyn (Cpu|ElfArch|PortIo|SchedulingAlgorithm)|&.static dyn For' kernel/src arch` and `rg 'kernel\(\)|services\(\)' arch`. Compare with the Today section; a difference changes the plan.
2. Add unit tests against the unchanged code: the scheduler `step` order with `FifoStrategy` and `MlfqStrategy` through `SchedulerPorts::test_ports` (pick, requeue after yield, wake, expiry of timers before the pick); `Task::prepare_entry` sets the stack pointer and ready state through a stub `Cpu`; the `elf/mod.rs` relocation path calls `apply_relocation` through a stub `ElfArch`. Tests pass unchanged except for the wiring lines each later phase names.
3. Record baselines on both arches, as `plans/irq-mask-standardization.md` does: the allocator suites and `bench yield` through `cargo test -p tests-integration -- --ignored bench` (see `qemu-integration-debugging` for the absolute-path rule), the release kernel section sizes (`size -A` of the release kernel ELF), and the host, QEMU version and commit in the impl log. Write each value with its commit SHA.
4. Decide from the numbers whether P4 runs (record in the impl log).

Gate: `cargo xtask check`; the new tests pass on the unchanged kernel; the baselines are in the impl log.

### P1 — static scheduler

M1. Add `SchedulerWiring` and the production wiring ZST; make `Scheduler` generic over algorithm and wiring; keep `KConfig.scheduler_factory` temporarily if the build needs it.
M2. Put the concrete alias in `KernelServices`, delete `SchedulerFactory`, `mfq_scheduler`, `fifo_scheduler` and `KConfig.scheduler_factory`; update both arch `main.rs`; replace the `noop()` two-phase init.
M3. Migrate the scheduler unit tests to the generic form (only the wiring lines change). Re-run the M0 benchmarks and the size recording against the M0 baseline.

Gate: `cargo xtask check`; the M0 scheduler tests pass with only wiring edits; `cargo xtask test` on both arches through `xtask-verify`; benchmark and size difference written in the impl log and the PR description.

### P2 — `Platform`

M4. Introduce `trait Platform` with the associated types above and implement it for both arches; `KConfig` is kept as a shim over it only if the commit must be split.
M5. Make `Kernel`, `ExecutionState`, `TaskFactory` and the five elf functions generic; delete the `&dyn Cpu`/`&dyn ElfArch`/`&dyn PortIo` fields; move `ActiveAlgorithm` onto `Platform::Algorithm`; delete `KConfig`.
M6. Migrate the `stub_kernel`-style test constructors. Record benchmarks and sizes against M0.

Gate: `cargo xtask check` (including `check-arch` and the 486 ISA audit); `cargo xtask test` on both arches; difference against M0 recorded.

### P3 — locator

M7. Design review (`design-review` skill) of the erased context; write `docs/rationale/` for the one erased cast and raise the `unsafe` baseline with its decision record in the same commit.
M8. Add the context, register it after `Kernel::new` in both arch entries, move the four `kernel().maybe_resched()` sites and the timer handlers onto it.
M9. Delete `KERNEL_PTR`, `kernel()` and `request_resched` as global entry points where they have no remaining caller; delete `docs/todo/arch-timer-handlers-reach-the-kernel-through-two-globals.md`.

Gate: `cargo xtask check`; `rg 'services\(\)|kernel\(\)' arch` finds no hit in the timer handlers; `maybe_resched` is still the only forced context-switch site; `[IRQGUARD]` stays silent in the integration run; benchmarks against M0.

### P4 — interrupt mask (conditional on M0)

M10. Route `IrqCell`, `IrqGuard` and `mask_interrupts()` through the statically dispatched `Cpu` per the chosen mechanism; update `xtask/irq-mask-allowlist.txt` only if a mask call moves, and record any `unsafe` change.
M11. Re-run the allocator and yield benchmarks and the size recording against M0.

Gate: `cargo xtask check`; the mask-call rule passes; the M0 allocator tests pass; benchmarks against M0. If M0 decided against P4, this milestone is replaced by a `docs/todo/` file and the plan ends at P3.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head. Write the verdict lines, the benchmark tables with commit SHAs and percent differences (with `WARNING: threshold exceeded` lines where a difference passes 5%) and the release size table for both arches in the impl file and the PR description.

## Out of scope

- The `lifecycle/`, `mailbox_manager`, `ipc_manager`, `timer_handler` and `ForGroupMemory` ports, `Box<dyn Future>` and `KernelOutput`: decision `keep-hexagonal-ports-dyn`.
- A static layer that routes to dynamic scheduler selection at runtime: recoverable later; tracked by `docs/todo/runtime-scheduler-selection-layer.md`.
- Turning LTO on: decision `static-dispatch-lto`.
- Replacing the manual kernel-size comparison with an automated check: `docs/todo/replace-kernel-size-audit.md`.
