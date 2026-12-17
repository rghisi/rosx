# Platform trait replaces KConfig — phase A of the static dispatch roadmap

> **Status:** planned (2026-12-14). Written against `main@d4d6b8c`. Nothing in this plan is built yet.
> **Origin:** phase A of `plans/static-dispatch-roadmap.md`. It is step S1 of the closed PR #219, rebuilt as a PR of its own. The maintainer liked the `Platform` trait and asked for small phases.
> **Evidence base:** commit `5712a12` on branch `claude/plan-static-dispatch-v2-1210` (the S1 diff, a reference and not a cherry-pick source), the S1 section of that branch's impl log, `kernel/src/kconfig.rs`, `kernel/src/kernel.rs`, `arch/*/src/main.rs`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/scheduling-and-interrupts.md` and `docs/architecture/disk-and-blockd.md` first. Load `design-review` before M1.

## Goal

A. `trait Platform` carries the four platform types and the port pool. Each arch implements it once.
B. `KConfig` and its statics are deleted. `Kernel::new::<P>()` replaces `Kernel::new(&KCONFIG)`.
C. The change is a boot seam only. The `Kernel` struct stays non-generic, and every field keeps its `&'static dyn` type.

Unchanged: behaviour, the ABI, `system/`, `protocol/*`, the 486 feature floor, the scheduler types, and the dependency arrows. The `unsafe` count drops by one.

## Today

- **Unverified:** `kernel/src/kconfig.rs` holds `KConfig { cpu, elf_arch, port_io, port_pool, scheduler_factory }` with `&'static dyn` fields and an `unsafe impl Sync`. Command: `cat kernel/src/kconfig.rs`.
- **Unverified:** each arch `main.rs` builds one `static KCONFIG` from `static CPU`, `ELF_ARCH` and `PORT_IO`, and calls `Kernel::new(&KCONFIG)`. Command: `grep -n "KCONFIG\|Kernel::new" arch/*/src/main.rs`.
- **Unverified:** `Kernel::new` reads the four fields, then builds the scheduler with `(kconfig.scheduler_factory)(ports)`. Command: `sed -n 50,100p kernel/src/kernel.rs`.
- **Unverified:** the kernel `unsafe` baseline is 381. Command: `grep "unsafe kernel" xtask/style-baseline.txt`.
- **Unverified:** the docs that name `KConfig` are `AGENTS.md`, `docs/architecture/disk-and-blockd.md` and `docs/architecture/scheduling-and-interrupts.md`. Command: `grep -rln KConfig . --include=*.md --include=*.rs`.
- Reference numbers from PR #219 S1 (historical, not baselines): `.text` +1 216 B (+0.54 %) on x86_64 and +1 296 B (+0.73 %) on x86_32; no kernel-entry bench row worse than `max(floor, 3 %)`.

## Design

```rust
pub trait Platform {
    type Cpu: Cpu + Default + 'static;
    type ElfArch: ElfArch + Default + 'static;
    type PortIo: PortIo + Default + 'static;
    type Algorithm: SchedulingAlgorithm + Default + Send + 'static;
    const PORT_POOL: &'static [PortRange];
}
```

- The file is `kernel/src/platform/platform.rs`, registered in `platform/mod.rs`. Hardware stays behind the existing HAL traits, so the dependency arrows do not change (`kernel` depends only on `system`).
- `Kernel::new::<P: Platform>()` leaks `P::Cpu::default()`, `P::ElfArch::default()` and `P::PortIo::default()` into the existing `&'static dyn` fields. It builds `PortAuthority` from `P::PORT_POOL`. It builds the scheduler with `P::Algorithm::default()` in place of the factory call.
- Each arch defines `X86_64Platform` and `X86_32Platform` in its `main.rs`. The arch types gain `Default` (a `const fn new()` delegate or a unit struct derive).
- `P::Algorithm` has a production reader in this phase, because the two-phase scheduler init still exists. Phase B removes that reader and reassesses the associated type.
- `SchedulerFactory`, `mfq_scheduler` and `fifo_scheduler` were planned to stay for phase B, but the PR #224 review round 1 (2026-12-15) overruled that: a production item with only test callers is deleted, so this PR deletes the three items in `46da5e5` (cherry-picked from the review's branch, which may not survive) and moves their tests to `Scheduler::new` with a strategy.
- Docs move in the same commit: the `KConfig` mentions in `AGENTS.md`, `disk-and-blockd.md` and `scheduling-and-interrupts.md`.

**Budget for this phase** (from the PR #219 budget, restated here): release `.text` growth at most 1.5 % on either arch; no kernel-entry bench row (`yield`, `alloc`, `alloc_cached` of 4097 bytes and more) worse than `max(A/A floor, 3 %)`. A miss ends the phase and goes to the maintainer. The judge is the bench-ab default — TCG with icount (`docs/decisions/bench-ab-icount-is-the-default-judge.md`, merged after this plan was written); PR #219 measured on the KVM judge, so the A/A floor is re-measured on the default judge in M0.

**Decision to record at M0:** none. The `Default + 'static` bound is the default (a type parameter alone cannot produce an instance). If the maintainer prefers another instance mechanism, it is a choice in the impl log.

## Milestones

### M0 — baselines and facts

1. Settle every **Unverified:** claim with its command. A difference changes the plan.
2. Record release `size -A` for both arches (`cargo xtask build x86_64`, `cargo xtask build x86_32`). Keep the baseline kernel ELFs aside in an absolute path, because the S1 gate of PR #219 lost them to a rebuild.
3. Run `cargo xtask bench-ab --rounds 3 <elf> <elf>` on the baseline ELF twice over (the default judge: TCG with icount). Record the A/A floor per kernel-entry row.

Gate: `cargo xtask check`; the baselines, the floor and the claim results are in the impl log with commit SHAs.

### M1 — `Platform` replaces `KConfig`

Files: `kernel/src/platform/platform.rs` (new), `platform/mod.rs`, `kernel/src/kernel.rs`, `kernel/src/kconfig.rs` (deleted), `kernel/src/lib.rs`, `arch/x86_64/src/{main.rs,cpu.rs,elf_arch.rs}`, `arch/x86_32/src/{main.rs,cpu.rs,elf_arch.rs}`, `arch/x86-generic/src/port.rs`, the three docs, `xtask/style-baseline.txt`.

- The `unsafe` ratchet drops 381 to 380 with `KConfig`'s `unsafe impl Sync`. Load `record-unsafe-or-baseline-raise` and baseline the drop in the same commit.
- No new comment, no `#[allow]`, no new `unsafe`.
- Load `design-review` before the commit and answer the seven review questions in the impl log.

Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; `cargo xtask test` through `xtask-verify`.

### M2 — measurement row

Run `bench-ab` main against M1 on the default judge (TCG with icount), 3 rounds, and record `size -A` for both arches. Write the values, the SHA of each tree and the percent difference in the impl log. Add `WARNING: threshold exceeded: <row>, <arch>, <percent> (limit <n>%)` for any row over its limit.

Gate: every kernel-entry row is `within floor` or inside `max(floor, 3 %)`; `.text` growth at most 1.5 % on both arches.

### V — merge evidence

1. `cargo xtask verify` through `xtask-verify` on the final head.
2. Update `plans/static-dispatch-roadmap.md`: mark phase A `done`, write its Reassessment entry (the measured `.text` and bench rows, the commit SHAs, the answers to the A-to-B questions) and set phase B to `ready` or to the status the facts support.
3. The PR body carries the Commits table, the verification commands and results, and a `Not verified` list that names real hardware and x86_32 performance.

## Out of scope

- The scheduler changes of phase B, the generic kernel of phases D and E, and every `Dyn*` type. They are tracked in `plans/static-dispatch-roadmap.md`.
- x86_32 performance runs: `bench-ab` has no usable x86_32 baseline. The PR lists it as not verified.
