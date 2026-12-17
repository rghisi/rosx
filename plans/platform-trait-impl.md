# Platform trait replaces KConfig — implementation evidence log

Parent document: `plans/platform-trait.md`. Base: `main@d4d6b8c`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **Unsafe baseline is 381, not 382** (plan said 382). The plan was written against `main@d4d6b8c`; main merged #223 and #225 afterwards, which moved the baseline. The plan text is corrected in the M0 commit; the M1 ratchet is 381 → 380. Maintainer approved (M0 question, 2026-12-14).
- **M1 invariants and rules** (design-review, checklist sections 1, 4, 7): the full list with the code that keeps each true is under the M1 entry — platform-agnostic `kernel/`, boot-seam-only change, untouched IF=0 discipline, 486 floor, no new comment/`allow`/`unsafe`. No stop-and-ask trigger fired by the real change: no ABI or wire change, no new dependency, no floor widening, no invariant broken.
- **The bench judge is the bench-ab default (TCG with icount), not `--accel kvm`** (plan said KVM). `docs/decisions/bench-ab-icount-is-the-default-judge.md` (merged in #225 after the plan was written) makes TCG+icount the default judge; KVM is the real-timing column. The plan text is corrected in the M0 commit. The budget limit (`max(A/A floor, 3 %)`) is unchanged; the A/A floor is re-measured on the default judge in M0, so the comparison stays self-consistent. Maintainer approved (M0 question, 2026-12-14).

## Milestones

### M0 — pin the behaviour

Claim settlement (each with the plan's command, run on head `0ffaa4c`):

- `kernel/src/kconfig.rs` holds `KConfig { cpu, elf_arch, port_io, port_pool, scheduler_factory }` with `&'static dyn` fields and `unsafe impl Sync`: **confirmed** (`cat kernel/src/kconfig.rs`).
- Each arch `main.rs` builds one `static KCONFIG` and calls `Kernel::new(&KCONFIG)`: **confirmed** (`grep -n "KCONFIG\|Kernel::new" arch/*/src/main.rs` — `arch/x86_32/src/main.rs:15,52`, `arch/x86_64/src/main.rs:43,67`).
- `Kernel::new` reads the fields and builds the scheduler with `(kconfig.scheduler_factory)(ports)`: **confirmed** (`sed -n 50,100p kernel/src/kernel.rs`).
- The kernel `unsafe` baseline: **differs — 381, not 382** (`grep "unsafe kernel" xtask/style-baseline.txt`). Plan corrected, see Decisions taken.
- Docs naming `KConfig`: `AGENTS.md`, `docs/architecture/disk-and-blockd.md`, `docs/architecture/scheduling-and-interrupts.md` plus historical `plans/*.md` logs (out of scope): **confirmed** (`grep -rln KConfig . --include=*.md --include=*.rs`).

Baselines (host: Linux x86_64, 4 cores, rustc 1.101.0-nightly, QEMU 10.2.1):

- `cargo xtask build x86_64` and `cargo xtask build x86_32`, release, on head `0ffaa4c` + the M0 plan edits (code identical to `0ffaa4c`). Baseline ELFs preserved at absolute paths `/tmp/opencode/rosx-m0-baseline/kernel-x86_64` and `/tmp/opencode/rosx-m0-baseline/kernel-x86_32`.
- `size -A` baselines: x86_64 `.text` **225 657 B** (`.rodata` 9 989, `.data` 8 216, `.got` 1 296, `.bss` 70 344, Total 315 502); x86_32 `.text` **177 819 B** (`.rodata` 8 153, `.data` 4 552, `.bss` 67 964, Total 258 788). Files: `/tmp/opencode/rosx-m0-baseline/size-x86_64.txt`, `size-x86_32.txt`.
- Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → **PASS exit=0 head=0ffaa4c 34 s** (DIRTY-TREE: the M0 plan edits were uncommitted at run time; the tree's code is identical to `0ffaa4c`).

A/A floor (M0 step 3), judge = bench-ab default **TCG with icount**, `cargo xtask bench-ab --rounds 3 <elf> <elf>` on the baseline x86_64 ELF, run twice (`/tmp/opencode/rosx-m0-baseline/aa-bench.log`, both `RUN1-EXIT=0`/`RUN2-EXIT=0`, window valid, controls drift 0.9 % of the 3 % limit both runs). Floor % per kernel-entry row, the wider of the two runs; M2's limit is `max(floor, 3 %)`:

| row | floor % |
|---|---|
| `yield shape=voluntary` | 2.2 |
| `alloc size=4097` | 2.5 |
| `alloc size=8192` | 1.7 |
| `alloc size=16384` | 1.7 |
| `alloc size=32768` | 1.7 |
| `alloc size=65536` | 1.7 |
| `alloc size=131072` | 1.9 |
| `alloc size=262144` | 1.7 |
| `alloc size=524288` | 2.2 |
| `alloc size=1048576` | 2.2 |
| `alloc size=2097152` | 1.9 |
| `alloc size=4194304` | 1.9 |
| `alloc_cached size=4097` | 1.9 |
| `alloc_cached size=8192` | 2.6 |
| `alloc_cached size=16384` | 1.6 |
| `alloc_cached size=32768` | 2.6 |
| `alloc_cached size=65536` | 2.1 |
| `alloc_cached size=131072` | 2.1 |
| `alloc_cached size=262144` | 1.8 |
| `alloc_cached size=524288` | 2.2 |
| `alloc_cached size=1048576` | 1.8 |
| `alloc_cached size=2097152` | 1.8 |
| `alloc_cached size=4194304` | 1.8 |
| `alloc_churn shape=mixed band=256-1024` | 1.9 |

Every floor is at most 2.6 %, so every M2 limit is exactly 3.0 % (`max(floor, 3 %)`). All 46 rows read `within floor` in both A/A runs; the largest deltas were 0.9 %. x86_32 performance is not measured (bench-ab is x86_64-only; the plan lists it as out of scope).

What it proves: the baseline kernel is self-consistent under the default judge, the floors are tight enough that a 3 % miss in M2 is a real signal, and the M0 gate is green.

### M1 — `Platform` replaces `KConfig`

Commit `0023227`. Edits:

- New `kernel/src/platform/platform.rs`: `trait Platform { type Cpu: Cpu + Default + 'static; type ElfArch: ElfArch + Default + 'static; type PortIo: PortIo + Default + 'static; type Algorithm: SchedulingAlgorithm + Default + Send + 'static; const PORT_POOL: &'static [PortRange]; }`, registered in `platform/mod.rs`.
- `Kernel::new::<P: Platform>()` leaks `P::Cpu::default()`, `P::ElfArch::default()`, `P::PortIo::default()` into the existing `&'static dyn` fields, builds `PortAuthority` from `P::PORT_POOL`, and replaces the scheduler cell with `Scheduler::new(P::Algorithm::default(), ports)`. The `Kernel` struct stays non-generic; every field keeps its type.
- `kernel/src/kconfig.rs` deleted; `pub mod kconfig;` gone from `lib.rs`. `SchedulerFactory`, `mfq_scheduler`, `fifo_scheduler` stay (test callers).
- `arch/x86_64/src/main.rs` and `arch/x86_32/src/main.rs`: `X86_64Platform` / `X86_32Platform` replace the `CPU`/`ELF_ARCH`/`PORT_IO`/`KCONFIG` statics; `Kernel::new::<...>()` at the one call site each.
- `Default`: `X86_64` and `X86_32` delegate to their `const fn new()`; `X86_64ElfArch`, `X86_32ElfArch`, `X86PortIo` derive it (unit structs). `MlfqStrategy` already had `Default`.
- Docs in the same commit: `AGENTS.md` (`SchedulingAlgorithm` via `Platform::Algorithm`), `disk-and-blockd.md` (`Platform::PORT_POOL`, two places), `scheduling-and-interrupts.md` (`Kernel::new::<P>()` builds the scheduler from `P::Algorithm::default()`). No `KConfig` remains outside historical `plans/*.md`.
- `unsafe` ratchet: `new-unsafe.sh --block` printed `added 0, removed 1`; `check-style --update-baseline` dropped `unsafe kernel` 381 → 380 in `xtask/style-baseline.txt`, in the same commit as the deletion.

Invariants this change must keep true (design-review, per applicable checklist section 1, 4, 7):

- `kernel/` stays platform-agnostic and depends only on `system`: `platform.rs` names only kernel HAL traits (`Cpu`, `ElfArch`, `PortIo`, `SchedulingAlgorithm`) and the `PortRange` data type; no new `use` points up or sideways (`kernel/src/platform/platform.rs`, `kernel/src/kernel.rs`).
- Boot seam only: the `Kernel` struct is not generic and every field keeps its `&'static dyn` type; behaviour is unchanged (`kernel/src/kernel.rs`).
- The IF=0 discipline is untouched: `Kernel::new` changes no interrupt state, and the mask-call allow-list is unchanged (`kernel/src/kernel.rs`).
- The 486 floor: no FP, no `cpuid`, no atomics added; `check-isa` passes inside the gate (`arch/x86_32/*`).
- No new comment, no `#[allow]`, no new `unsafe`: the gate's style rules pass (`xtask/style-baseline.txt`).

Gate results:

- `cargo xtask check-style` then `--update-baseline`: `unsafe: kernel dropped from 381 to 380` ratcheted; no other violation.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → PASS exit=0 (head `75135e0` + the M1 tree; DIRTY-TREE at run time, the committed head re-ran it clean below).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check-clean cargo xtask check` → **PASS exit=0 head=0023227 15 s** (clean tree).
- `cargo test -p kernel -- --test-threads=1` → **708 passed, 0 failed**.
- `cargo xtask build x86_64` and `cargo xtask build x86_32` → both boot disks built; `size -A`: x86_64 `.text` 227 353 B (+1 696 B, +0.75 %), x86_32 `.text` 179 067 B (+1 248 B, +0.70 %) — both inside the 1.5 % budget (M2 records the formal comparison).
- `cargo xtask test` through xtask-verify (x86_64, the default `ROSX_ARCH`) → **PASS exit=0 head=0023227 184 s** (suite `m1-test`; QEMU integration cases booted and passed — arp, ata, and the rest; benchmark cases `ignored` by design).
- `ROSX_ARCH=x86_32 cargo xtask test` through xtask-verify (suite `m1-test32`) → **PASS exit=0 head=0023227 180 s** (DIRTY-TREE: only this impl log was uncommitted; the code is the committed head; the log shows the x86_32 apps, ROM and kernel built and the integration cases booted and passed).

Review questions (design-review checklist):

1. **Does each claim in a document match the code, line by line?** Yes: the three `KConfig` doc claims moved to `Platform` in the same commit; `grep -rn KConfig` outside `plans/` is empty.
2. **Which types does this module name from a lower layer? Is each one a trait?** `platform.rs` names `Cpu`, `ElfArch`, `PortIo`, `SchedulingAlgorithm` (traits) and `PortRange` (the HAL's data type, not a lower-layer implementation). `kernel.rs` names `Platform` (trait) plus the existing HAL traits.
3. **Who can call the release path with the wrong route?** No release path changed. `Kernel::new` leaks one instance of each platform type per call, exactly as the `KConfig` statics lived one per binary; the call site is one per arch.
4. **What does the create-one, release-one loop cost?** Unchanged: the boot seam allocates nothing new per loop; the leak count per boot equals the old static count.
5. **What did I add to `system` or `protocol/*`?** Nothing.
6. **Which numbers in the plan and in the PR description are now old?** The plan's unsafe baseline was corrected at M0 (381, ratchet to 380 — done here). M2's measurement rows are pending; the PR body is refreshed at V.
7. **What is the x86_32 cost?** `.text` +1 248 B (+0.70 %), no `.rodata`/`.data` growth beyond that, no FP/cpuid/atomics; `check-isa` passes. x86_32 performance stays unmeasured (plan: out of scope).

Not run at this entry: the QEMU integration suites (running), x86_32 performance (out of scope), real hardware (out of scope).

### M2 — measurement row

Trees: A = baseline `0ffaa4c` (ELF `/tmp/opencode/rosx-m0-baseline/kernel-x86_64`), B = M1 `0023227` (ELF `/tmp/opencode/rosx-m0-baseline/kernel-x86_64-m1`). Judge: bench-ab default, TCG with icount, 3 rounds (`/tmp/opencode/rosx-m0-baseline/m2-bench.log`).

`size -A`, release, both arches:

| arch | `.text` A | `.text` B | growth | limit |
|---|---|---|---|---|
| x86_64 | 225 657 B | 227 353 B | +1 696 B (**+0.75 %**) | 1.5 % |
| x86_32 | 177 819 B | 179 067 B | +1 248 B (**+0.70 %**) | 1.5 % |

Full files: `/tmp/opencode/rosx-m0-baseline/size-x86_64.txt`, `size-x86_64-m1.txt`, `size-x86_32.txt`, `size-x86_32-m1.txt`.

Bench comparison (`/tmp/opencode/rosx-m0-baseline/m2-bench.log`, `M2-EXIT=0`, window valid, controls drift 0.6 % of the 3 % limit). Kernel-entry rows, delta % (negative = B faster) and the M2 limit `max(M0 floor, 3 %)`:

| row | delta % | floor % | limit % | verdict |
|---|---|---|---|---|
| `yield shape=voluntary` | -0.1 | 2.2 | 3.0 | within floor |
| `alloc size=4097` | -1.5 | 2.5 | 3.0 | within floor |
| `alloc size=8192` | -0.8 | 1.7 | 3.0 | within floor |
| `alloc size=16384` | -0.8 | 1.7 | 3.0 | within floor |
| `alloc size=32768` | -0.8 | 1.7 | 3.0 | within floor |
| `alloc size=65536` | -0.8 | 1.7 | 3.0 | within floor |
| `alloc size=131072` | -0.8 | 1.7 | 3.0 | within floor |
| `alloc size=262144` | -0.8 | 1.7 | 3.0 | within floor |
| `alloc size=524288` | 0.0 | 2.2 | 3.0 | within floor |
| `alloc size=1048576` | 0.2 | 1.7 | 3.0 | within floor |
| `alloc size=2097152` | -0.5 | 1.7 | 3.0 | within floor |
| `alloc size=4194304` | 0.0 | 1.9 | 3.0 | within floor |
| `alloc_cached size=4097` | -0.9 | 1.9 | 3.0 | within floor |
| `alloc_cached size=8192` | -1.1 | 1.8 | 3.0 | within floor |
| `alloc_cached size=16384` | -0.7 | 2.0 | 3.0 | within floor |
| `alloc_cached size=32768` | -1.2 | 2.3 | 3.0 | within floor |
| `alloc_cached size=65536` | -0.8 | 2.1 | 3.0 | within floor |
| `alloc_cached size=131072` | -0.7 | 2.3 | 3.0 | within floor |
| `alloc_cached size=262144` | -0.9 | 1.8 | 3.0 | within floor |
| `alloc_cached size=524288` | 0.0 | 2.2 | 3.0 | within floor |
| `alloc_cached size=1048576` | 0.0 | 1.8 | 3.0 | within floor |
| `alloc_cached size=2097152` | 0.0 | 1.8 | 3.0 | within floor |
| `alloc_cached size=4194304` | 0.0 | 2.0 | 3.0 | within floor |
| `alloc_churn shape=mixed band=256-1024` | 0.0 | 1.9 | 3.0 | within floor |

Every kernel-entry row is `within floor` (the judge's own verdict) and inside `max(floor, 3 %)`; the largest absolute delta on any of the 46 rows is 1.5 %, in B's favour. No `WARNING: threshold exceeded` line. The small shifts on the sub-syscall rows are tick-grid steps of the icount judge, all inside their floors.

**M2 gate: PASS.** `.text` growth +0.75 % (x86_64) and +0.70 % (x86_32), both at most 1.5 %; every kernel-entry row within floor. x86_32 performance is not measured (bench-ab is x86_64-only; the plan lists it as not verified).

## V — merge evidence

- Suite `verify`, head `071416d`, **PASS exit=0, 335 s** (`bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify`; log `target/suite-logs/verify.log`). The verdict carries no `STALE-HEAD` and no `DIRTY-TREE`. Stages: gate, build, integration x86_64, integration x86_32, boot-test (26 checkpoints, 0 failures, 0 skipped) — "all green".
- `plans/static-dispatch-roadmap.md` moves in the same commit as this verdict: phase A `done`, its Reassessment entry written, phase B `ready`. The commit after the verdict is docs-only (the roadmap and this log entry); the verdict belongs to `071416d`, whose code is identical to the PR head's code.

## Review rounds

### Round 1 — PR #224 review `6341962863` + `6356840900` (2026-12-15)

Three findings from the maintainer's review:

1. **Required:** `mfq_scheduler`, `fifo_scheduler` and `SchedulerFactory` have no production caller — only `#[cfg(test)]` code calls them. AGENTS.md deletes a production item with no caller. The instruction: delete the three items in this PR and move their tests to `Scheduler::new` with a strategy (or record the deferral in `docs/decisions/`). The plan's line "they stay; phase B deletes them" is overruled by this instruction.
2. **Note:** `kernel/src/platform/platform.rs` ends without a final newline.
3. **Note:** re-export `Platform` in `kernel/src/lib.rs` and write `use kernel::Platform;` in both arch `main.rs` and `kernel/src/kernel.rs`.

Round 2 names commit `6ad51f4` on branch `claude/epic-keller-8ks5li` (based on this PR's head `68f3b66`) as the deletion plus the re-export, with `cargo xtask check` passing on it, and says the plan, this log and the PR body must say the factories are gone if the PR takes that commit.

This round: cherry-pick `6ad51f4` (no-commit), restore the two deleted factory tests as moved tests on `Scheduler::new` — the instruction says *move*, and the commit deletes the wake-path coverage (Blocked → Ready through the real task manager) without a replacement; keep one test per strategy as the originals had one per factory. Add the missing final newline in `platform.rs` (not in `6ad51f4`). Correct the plan line that says the factories stay.

**The budget measurement that changed the round.** Before committing, `size -A` on clean deterministic rebuilds (each state built twice, `cargo clean -p kernel -p rosx -p x86-generic` between) showed the deletion — dead code, no boot-path change — grows release `.text`:

| arch | before (`68f3b66`) | after (deletion) | growth | budget |
|---|---|---|---|---|
| x86_64 | 227 353 B | 273 209 B | +45 856 B (**+20.2 %**) | 1.5 % |
| x86_32 | 179 067 B | 210 491 B | +31 424 B (**+17.6 %**) | 1.5 % |

The mechanism is the roadmap's R2 (PR #219): the release profile has no LTO and cargo's default 16 codegen units, so removing three functions re-partitions the crate and the inliner re-prices hundreds of unrelated functions. Evidence: the symbol *set* is identical in both binaries (694 symbols, same names), but many functions grew inside — `KernelSlabAllocator::reallocate` +307 B, `MlfqStrategy::on_task_terminate` +166 B, `__rust_alloc` +159 B, `Kernel::setup` +143 B, hundreds more at +10…+100 B. The reviewer's commit passed `check` but its `.text` was never measured (the review round says so). The plan's budget rule sends a miss to the maintainer; the maintainer was shown the measurement on 2026-12-15 and chose: **take the deletion, accept the miss**. The record is `docs/decisions/scheduler-factory-deletion-text-cost.md`.

So the round is: the cherry-pick plus the two restored tests plus the newline plus the plan correction, the decision record, and the texts this round makes false. Commit `46da5e5`.

Evidence on `46da5e5`:

- Final clean `cargo xtask verify` (suite `verify3`, head `465d7a0`): **PASS exit=0, 337 s** — gate, build x86_64, integration x86_64, build x86_32, integration x86_32, boot-test (26 checkpoints, 0 failures). No STALE-HEAD, no DIRTY-TREE. This is the merge evidence for the post-review head; the commits after `46da5e5` are docs-only.
- `cargo xtask check`: PASS exit=0 (suite `review-final-check`, 25 s; DIRTY-TREE at run time — the docs of this round were uncommitted, the code is `46da5e5`'s).
- `cargo test -p kernel -- --test-threads=1`: **708 passed, 0 failed** (the two deleted factory tests are replaced by the two moved wake tests).
- `cargo xtask verify` (suite `verify2`): **FAIL exit=101, 128 s** — one case, `fat_partition_mounts_by_autodetection_and_survives_reboot`, timed out waiting for the prompt 60 s after the rebuild, the known slow-first-boot shape. The skill's rerun of the single failed target against the same prebuilt kernel: **PASS exit=0, 9 s** (suite `verify2-rerun-fat_partition_flow-x86_64`). Per the xtask-verify skill a first slow boot is not rerun as a whole verify; the case is proven by the rerun. The stages before the failure — gate, build x86_64, and every integration case up `fat_partition_flow` — passed in `verify2`; the x86_32 integration and boot-test stages never ran, because the suite stops at the first failing stage. A final clean `verify` on this head follows the bench run, so the merge evidence is one PASS verdict that covers every stage.
- Fresh bench comparison (baseline `0ffaa4c` ELF vs `46da5e5` ELF, TCG+icount, 3 rounds; `/tmp/opencode/rosx-m0-baseline/review-bench.log`, exit 0, window valid, controls drift 0.9 % of the 3 % limit): 45 of 46 rows `within floor`. The one exception is `alloc size=4097` at **-1.5 %** — B faster, with this run's floor narrowed to 1.5 %, so the judge prints `above floor`; the plan's gate forbids rows *worse* than `max(floor, 3 %)`, and a 1.5 % improvement is not worse. Kernel-entry deltas run from -1.5 % to +0.2 %, all inside the limits; no `WARNING: threshold exceeded` line. The `.text` growth of this head over the M0 baseline is the accepted miss: +21.1 % x86_64 (225 657 → 273 209 B) and +18.4 % x86_32 (177 819 → 210 491 B), recorded in `docs/decisions/scheduler-factory-deletion-text-cost.md`.

### Round 2 — PR #224 review `6361435022` (2026-12-15, head `d368cc6`)

Zero required findings; round 1 closed. Four inline items:

1. **Question** (decision record): which check pins the *cause* claim — that the release profile (no LTO, 16 codegen units) causes the +20.2 % growth? The symbol evidence shows the effect, not the cause.
2. **Note** (roadmap): the phase A `Commits:` list omits `46da5e5`.
3. **Note** (plan): the plan names `6ad51f4`, an external branch commit; name the PR commit `46da5e5` because a branch can disappear.
4. **Note** (decision record): no final newline.

This round: run the cause experiment the question asks for — rebuild both heads (baseline `68f3b66` code and deleted `46da5e5` code) with `codegen-units=1` and with LTO, and record whether the growth disappears. Then fix the three text notes and put the measurement into the decision record so the cause claim has a pinning check.

Results (x86_64 `.text`, both arches in `/tmp/opencode/rosx-m0-baseline/cause-experiment.txt`; each `cargo xtask build` under a profile override panics in xtask's stage2 budget guard *after* the kernel link — stage2 outgrows its 66 048 B budget — so the kernel ELFs are valid and complete):

| profile | baseline `.text` | deleted `.text` | growth |
|---|---|---|---|
| default (16 cu, no LTO) | 227 353 | 273 209 | +20.2 % |
| `codegen-units=1` | 246 773 | 246 773 | **0 % — binaries byte-identical (`cmp` clean)** |
| `lto=fat` (16 cu) | 224 990 | 246 830 | +9.7 % |
| `lto=fat` + `codegen-units=1` | 243 109 | 243 109 | **0 % — byte-identical** |

x86_32 tells the same story: 179 067 → 210 491 (+17.6 %) at the default, 187 987 = 187 987 at cu=1, 174 403 → 192 163 at fat LTO, 187 196 = 187 196 at fat LTO + cu=1. The cause claim is pinned: the growth is entirely the 16-CGU partitioner and inliner re-pricing; the deleted code is free once the optimizer sees the whole crate. The decision record carries the experiment and the two cautions (cu=1 grows the baseline +8.5 %; stage2 must be re-budgeted before any profile change). The three text notes are fixed in the same commit: the roadmap's Commits list names `46da5e5`, the plan names `46da5e5` instead of the external `6ad51f4`, and the decision record ends with a newline.

### Round 3 — PR #224 review `6362169378` (2026-12-15, head `e113cf6`)

One required finding and one note; the round-2 cause question is closed.

1. **Required:** the decision record and the PR body named `static-dispatch-lto` as the open record for a profile change, but no such file exists at the head — PR #219 is closed and the record lives only on its branch. Fix per the instruction: re-create `docs/decisions/static-dispatch-lto.md` with `status: open` and a `revisit-when`, citing the PR #219 source (the roadmap's own rule: "A phase that needs one re-creates it and cites the source"), updated with this round's measured facts. The PR body's `Out of scope` names the file.
2. **Note:** the stage2 budget overflow under a profile override had no owner. Fix: `docs/todo/release-profile-change-stage2-budget.md` names the stage2 re-budget as the first step of any profile change, with the measured numbers (71 532 B against the 66 048 B budget) and the guard's location.

The decision record's Alternatives line and the roadmap's reference line now point at the re-created file.

### Round 4 — PR #224 review `6377756150` (2026-12-16, head `d0f8560`)

Zero required findings; the round-3 findings are closed. One note: `docs/decisions/static-dispatch-lto.md` and `docs/todo/release-profile-change-stage2-budget.md` end without a final newline — the third occurrence of this defect in the PR (after `platform.rs` in round 1 and the deletion record in round 2). Both files were created with the write tool, which dropped the trailing newline; every file edited with the edit tool kept its. Fixed in this commit; a scan of every file this PR touches confirms no other file carries the defect. The lesson proposed in the reply — a `check-style` gate rule failing any tracked text file without a final newline — was approved by the maintainer the same day ("Go ahead with the lesson") and lands in its own commit: the rule in `xtask/src/check_style.rs`, the 27 repo-wide violations fixed at the cause (binary fixtures exempt via git's NUL sniff), the rule documented in `AGENTS.md` and `docs/rules-ledger.md` (status: automated).

### Round 5 — PR #224 review `6380547379` (2026-12-16, head `cf05e82`)

Two required findings; the round-4 findings are closed.

1. **Required:** the `Unit Tests` CI run failed at `cf05e82` — the new final-newline rule rejects seven files `main` brought in after the merge base `26fb02e`: `arch/runner-core/Cargo.toml`, `arch/runner-core/src/lib.rs`, `arch/runner-registry/Cargo.toml`, `arch/runner-registry/src/lib.rs`, `arch/x86-runner/src/main.rs`, `tests-integration/src/arch.rs`, `docs/todo/quiet-host-load-guard-is-dead-on-gawk.md`. Local `check-style` never saw them: it scans the branch's tree, and those files exist only on `main` (`aa245c2`). Fixed per the instruction: merge `origin/main` (`faca8a7`), append the seven newlines (`6d08fa5`), `cargo xtask check` green on the merged tree before the push.
2. **Required:** the PR body and this log went stale — the Verification section still claimed the commits after `46da5e5` were docs-only and named `verify3` on `465d7a0` as the merge evidence, but `cf05e82` adds a gate rule and edits 27 files including `.rs` sources, so the `verify3` verdict does not cover the head. Fixed per the instruction: a full `cargo xtask verify` on the merged head, its verdict recorded here with the head SHA and in the PR body; the gate rule and the repo-wide newline edit added to the PR body's Semantics; the Commits table names `4c603de`, `cf05e82`, `faca8a7` and `6d08fa5`.

Verify verdict: `bash .claude/skills/xtask-verify/scripts/suite.sh round6-verify cargo xtask verify` on the merged head `6d08fa5` — **PASS exit=0, 381 s**: gate (all five stages including the new final-newline rule), build + integration on x86_64, build + integration on x86_32, boot-test 26 checkpoints 0 failures 0 skipped; 210 test-target lines all ok; no `STALE-HEAD`, no `DIRTY-TREE`. The commits after `6d08fa5` are docs-only (this log line and the PR body).

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | plan's unsafe baseline (382) and bench judge (--accel kvm) were stale against merged main; M0 question round needed | STALE-DOC | one user question round, ~5 min
M0 | two A/A bench-ab runs take ~1h50m of wall clock (12 icount boots at ~9 min) | TASK | blocking evidence; no safe parallel option on a shared target/
M1 | quiet-host.sh printed a gawk error (cannot use gawk builtin load as variable name) before its verdict; harmless but noisy | ENV-TRAP | a few seconds of doubt about the verdict
M1 | cargo xtask test without ROSX_ARCH covers x86_64 only; the plan's gate line does not name the x86_32 run, so the agent must know to run it separately | MISSING-FACT | one extra 3-minute suite, caught by reading xtask source
review-1 | the review-required factory deletion had no .text measurement; it broke the phase budget (+20.2 % / +17.6 %) and needed a measurement-and-escalation round with the maintainer | MISSING-FACT | one escalation question round; the size gate caught it before commit
review-1 | verify2 failed on the known slow-first-boot flake (fat_partition_flow, 60 s prompt timeout after a rebuild); single-target rerun passed in 9 s | ENV-TRAP | one rerun, 9 s
review-3 | cited static-dispatch-lto as an open record that exists only on closed PR #219's branch; the roadmap's re-create-and-cite rule was not applied, costing a review round | MISSING-FACT | one review round; the fix re-created the record per the rule
review-4 | write-tool-created files lost their trailing newline three times (platform.rs, deletion record, lto record + todo); each caught by a review round instead of by a gate | ENV-TRAP | three review rounds carrying the same note
review-5 | the new repo-wide gate rule was validated against the branch tree only; CI runs the merge view with main and caught seven violations main brought in | ENV-TRAP | one failed CI run and one review round
review-5 | the PR body kept claiming the commits after 46da5e5 were docs-only and cited verify3 after cf05e82 had touched xtask and 27 files | STALE-DOC | one review round
