# User mode on x86_64-mmu — implementation evidence log

Parent document: `plans/x86-64-mmu-user-mode.md`. Base: `main@494229d`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 probe choice: `faultprb cli` uses one architecture-specific `pushfq`/`cli`/`popfq` sequence on x86_64 or `pushfd`/`cli`/`popfd` sequence on x86_32 inside one unsafe block. It restores the caller's original flags on the current ring-0 ports instead of unconditionally executing `sti`, which would violate the first-dispatch IF=0 window; in ring 3 the `cli` still faults. The probe adds one `unsafe` token, recorded below.
- M0 port coverage: PSX also builds `faultprb`, so non-x86 targets get a fallback that prints `faultprb cli: unsupported on this port`; the x86 assembly is compiled only for x86/x86_64. This avoids an empty `unsafe` block and does not claim a PSX probe.
- M0 `Dealloc` choice: characterize the real syscall with an outside-region kernel-text address, which returns zero and is rejected by the allocator without changing group bytes. The audit also found that a live Tier 0 `BlockOwner::Kernel` block can be freed because the ledger does not check owner; M0 does not change that production behavior and records it in `docs/todo/dealloc-syscall-kernel-address.md` for the R3 checked-release work.
- M0 `LoadElf` choice: the borrowed image is an intentional exception already decided in `docs/decisions/elf-image-is-borrowed-at-load.md`, not a new dereference path to hide. M3 must validate the whole image span before enforcing the twin's page permissions.
- M0 measurements use the guest `ps` rows for per-process/group memory, `mem` for the global snapshot, and `bench yield` for the single-syscall cost. `bench alloc` is an Alloc+Dealloc pair and `fsbench` is not a raw syscall benchmark.
- M0 design review: the new probe answers `help` before any access; no `system/`, `protocol/*`, third-party dependency, wire layout, or 486-floor change is made. The existing typed stack-release route and kernel ownership rules are unchanged.
- `apps/faultprb/src/main.rs:180` — the deliberate privileged `cli` probe is test scaffolding: the architecture-specific `pushf*`/`popf*` sequence restores the original flags on ring 0, while ring 3 faults at `cli` and never reaches the restore. The `apps/faultprb` unsafe count rises 2 → 3; `docs/decisions/gate-baseline-unsafe-raised-2027-01-02.md` and `xtask/style-baseline.txt` record it in the same milestone.

## Milestones

### M0 — pin the behaviour

Edits:

- Added `faultprb cli` to the help spec and dispatcher. Its architecture-specific `pushf*`/`cli`/`popf*` sequence is the only new x86 instruction path, with an explicit unsupported fallback on other targets; the following integration case requires a clean return and a live VM on the unprotected twin.
- Added `dealloc_of_kernel_text_currently_answers_zero` to the real `handle_syscall` tests. It checks the current zero answer, the allocator's `BAD-FREE` rejection, and unchanged group bytes for an outside-region kernel-text address.
- Added `docs/todo/dealloc-syscall-kernel-address.md` and corrected the `Dealloc` and borrowed-`LoadElf` claims in `syscall-edge.md`, `memory.md`, `user-memory-access.md`, and the owner-routing decision.

**Unverified settled by the M0 audit**

- Every syscall domain was read. Typed pointer accesses use `KernelUserMemory`; `LoadElf` has the documented borrowed-image exception at `kernel/src/syscall/user_memory.rs:169-175` and `kernel/src/elf/mod.rs`. `Dealloc` is the additional exception at `kernel/src/syscall/memory.rs:22-43` and `kernel/src/syscall/hosts.rs:127-136`.
- The real syscall test settles the outside-region case: `Dealloc` answers zero rather than `UserPointerInvalid`. The allocator audit settles the remaining live-kernel-block case: `FreeListAllocator::deallocate` checks the ledger but not `BlockOwner`, so the risk is recorded as a TODO rather than hidden or fixed in this characterization step.
- `bench yield` is the existing single-syscall measurement: each iteration calls `Syscall::task_yield`. `ps` reports per-process `group_bytes` (threads coalesced), not exact per-thread memory; the nominal task stack is 64 KiB plus the guarded model's 4 KiB guard page.

**Unchanged-head baseline — `8c89b3472ea4`**

A monitor-driven TCG boot of `target/rosx-mmu-boot-disk.img`, with no data disk or NIC, produced:

- `ps`: single-thread rows included `shell` 209 KiB and `ps` 109 KiB; the boot reported `12 processes, 1689 KiB accounted`.
- `mem`: `used 1828 KiB`, `free 127331 KiB`, `total 129160 KiB`, `largest free block 126092 KiB`.
- `bench.yield.best shape=voluntary iterations=393216 elapsed_ms=1200 ops_per_sec=327680 ns_per_op=3051 reps=3`.
- Release twin kernel `target/rosx-mmu/release/rosx-x86_64-mmu`: 1,535,800 bytes, md5 `177e5b7ec2bcc09d054239a7d79fe994`; `size -A`: `.text 323902`, `.rodata 12174`, `.data 9824`, `.got 1848`, `.bss 107248`, total 454996 bytes.

The baseline gate `m0-baseline-check` passed on this head: exit 0, 231 seconds, through `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-baseline-check bash xtask/container/run.sh cargo xtask check`. It is a baseline, not the final M0 verdict.

**Final M0 gates** — all verdicts below were read from `target/suite-logs/` on the dirty pre-commit head `8c89b3472ea4`:

- `cargo test -p kernel dealloc_of_kernel_text_currently_answers_zero -- --test-threads=1`: PASS, 1 passed and 883 filtered out. This proves the real syscall characterization test on the unchanged production path.
- `cargo xtask build x86_64-mmu`: final PASS after the architecture-specific assembly fix. `cargo xtask build x86_32`: PASS; the 486 ISA audit also passed in the full check.
- `m0-cli-probe`: PASS, exit 0, 7 seconds. The real twin ran `faultprb cli`, saw its completion marker and prompt, and kept the VM running.
- `m0-check2`: PASS, exit 0, 71 seconds, command `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check2 bash xtask/container/run.sh cargo xtask check`. The earlier `m0-check` failure is in the friction log; the fallback fixed its cause.
- `m0-check-final`: PASS, exit 0, 66 seconds, after the final evidence-log edits; same command shape with the `m0-check-final` suite name.
- `m0-twin-test`: PASS, exit 0, 624 seconds, command `bash .claude/skills/xtask-verify/scripts/suite.sh m0-twin-test bash xtask/container/run.sh env ROSX_ARCH=x86_64-mmu cargo xtask test`. All 10 `fault_probe` cases passed, including `cli_returns_cleanly_on_the_unprotected_twin`; the kernel unit stage passed 884 tests.
- `m0-x86_64-test`: PASS, exit 0, 505 seconds, with `ROSX_ARCH=x86_64` through the same container wrapper.
- `m0-x86_32-test`: PASS, exit 0, 506 seconds, with `ROSX_ARCH=x86_32` through the same container wrapper.

**Final-tree measurements** — the final code was rebuilt before these runs; the tree still had only the uncommitted M0 edits:

- `ps` again reported `shell` 209 KiB, `ps` 109 KiB, and `12 processes, 1689 KiB accounted`; `mem` again reported `used 1828 KiB`, `free 127331 KiB`, `total 129160 KiB`, and `largest free block 126092 KiB` (0% change from baseline).
- `bench.yield.best shape=voluntary iterations=393216 elapsed_ms=1180 ops_per_sec=333233 ns_per_op=3000 reps=3`. Against the unchanged-head baseline of 327680 ops/s and 3051 ns/op, this is +1.6946% ops/s and -1.6716% ns/op, below the plan's default 5% threshold; no warning line is required.
- The twin kernel remained 1,535,800 bytes with md5 `177e5b7ec2bcc09d054239a7d79fe994` and the same section sizes as baseline (0% change). The x86_32 artifacts measured 381,840 bytes for the kernel and 47,676 bytes for `faultprb`; no unmeasured baseline delta is claimed.

**M0 review questions**

1. The architecture and rationale documents now match the code, including the `Dealloc` exception, the borrowed `LoadElf` image, and the non-x86 probe fallback. No ring-3 behavior is claimed yet.
2. No new lower-layer concrete type or dependency arrow was added; the probe uses inline assembly only, and the existing memory and CPU traits are unchanged.
3. No new release route was added. The existing typed stack route is unchanged; the wrong-route `Dealloc` case is explicitly documented and tracked rather than presented as protected.
4. The probe is a one-shot measurement, and `bench yield` shows no threshold exceedance. The existing allocator ledger walk and ownership rules were not changed; no new cache or create/release loop was introduced.
5. Nothing was added to `system/` or `protocol/*`, so there is no new wire field or ABI approval to obtain.
6. The current twin kernel is 1,535,800 bytes, settled free memory is 127,331 KiB, and the final `bench yield` values are recorded above; no old pin was silently reused. The x86_32 artifact sizes are recorded as absolutes because no baseline build was taken for them.
7. x86_32 builds the architecture-specific `pushfd`/`cli`/`popfd` path and its kernel source is unchanged; its measured kernel is 381,840 bytes and `faultprb` is 47,676 bytes. PSX and other non-x86 targets use the fallback and are not claimed as probe runs.

Not run at M0: hardware, RISC-V/PSX integration, icount benchmarking, and the later ring-3/pointer-check behavior. The full `verify all` merge evidence remains V.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | The first baseline suite invocation used a nonexistent workdir and did not run | ENV-TRAP | 0 rounds
M0 | The container wrapper left an empty root-owned `target/`, so the host suite could not create its log directory | ENV-TRAP | 1 diagnosis round; removed only the confirmed empty generated directory
M0 | The first twin build rejected `pushfd`/`popfd` in 64-bit mode | TASK | 1 build round; added target-specific `pushfq`/`popfq`
M0 | `m0-check` failed because the non-x86 build left an empty `unsafe` block | TASK | 1 gate round; added the explicit non-x86 fallback
M0 | The full twin suite exceeded the 600-second foreground cap and continued in the background | ENV-TRAP | 0 reruns; final verdict PASS at 624 seconds
M0 | `plan-lint.sh` was invoked as a new-plan-only check and rejected the execution friction log and code diff | ENV-TRAP | 0 rounds; not an execute-plan gate
