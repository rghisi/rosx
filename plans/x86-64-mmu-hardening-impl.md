# Harden x86_64-mmu — implementation evidence log

Parent document: `plans/x86-64-mmu-hardening.md`. Base: `main@784b367`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 design review: `faultprb` is a required-argument CLI app, so `help` is handled before any memory access and bare/unknown invocations use `usrlib::help` (`docs/architecture/cli-help.md`). Its new volatile accesses are confined to test scaffolding; the rationale and unsafe-baseline records are required by checklist section 4.
- M0 roster choice: add `faultprb` to the x86 `USER_APPS` and `APP_DIRECTORIES` tables only. The RISC-V and PSX rosters, syscall numbers, wire layouts and other ports' behavior stay unchanged. The new crate uses only the existing `system` and `usrlib` workspace dependencies; no third-party dependency or new dependency arrow beyond the app rule is introduced.
- M0 probe choice: `null` writes zero to address 0. `text` reads and writes the same byte at the linker's kernel-text start (`0xFFFF_8000_0010_0000` on x86_64, truncating to `0x0010_0000` on x86_32), so the write test cannot corrupt kernel code. The address is a `u64` so the app still compiles for 32-bit x86.
- M0 memory claim 1 is settled for the planned twin-only guarded-stack allocation: `FreeListAllocator::deallocate_by_owner` matches only `BlockOwner::Group`, while `group_bytes` sums both owner kinds and their actual carved sizes (`kernel/src/memory/free_list_allocator.rs:304-337`). The direct regression test is `deallocate_by_owner_leaves_stack_blocks_of_the_same_group` at lines 768-790; `TaskStack::drop` releases the stack at `kernel/src/task_stack.rs:87-90`. Production `group_bytes` consumers use opaque accounting, deltas or bounds, so a larger stack block is accepted. The exact-layout subtraction in `kernel/src/task.rs:839-844` uses `TestMemoryModel` and is not evidence for a guarded model; it is a test-scope caveat, not a production blocker.
- M0 memory claim 2 is settled: the `cargo xtask check` workspace test stage runs the `x86_64-generic` unit-test and doc-test targets (both currently report 0 tests), and the explicit `cargo test -p x86_64-generic` command also exits 0 with 0 tests. Thus the host-test path exists, but M2 still needs to add the planned pure table tests.
- M0 contract review: the x86 disk roster addition leaves the bootstrap ROM roster, boot handoff, kstats wire and syscall edge unchanged. The integration cases use the existing `QemuSession` path, and no new memory tier, accounting state or syscall/wire field is introduced.
- `apps/faultprb/src/main.rs:57` — the probe must perform deliberate volatile accesses at addresses that are invalid or protected; the text case writes back the original byte so the probe cannot corrupt kernel code.
- M0 review questions: (1) the help and roster claims match the new code and their gates; no later fault behaviour is claimed yet; (2) the app names only `usrlib` help data types and adds no lower-layer trait or concrete kernel type; (3) the probe creates no owned resource and adds no release route; (4) each case is a one-shot probe in its own VM, with no guest create/release loop or new cost model; (5) the only `system` edit is the plan-approved x86 roster row, not an ABI or wire change, and no `protocol/*` item changed; (6) the roster counts and Tests taxonomy move from 55 to 56; the clean-head twin kernel is 1,444,848 bytes and settled free memory is 127,750 KiB, with the twin `rom_release` pin re-pinned to 127750; (7) x86_32 builds a 43,544-byte `faultprb` ELF and has no kernel or instruction change, confirmed on the clean M0 head.

- M1 design review: install fault handlers after kernel output is available and before bootstrap, while keeping the existing `Cpu::setup` path idempotent. The GDT stays writable, its first five selectors remain `0x08/0x10/0x18/0x20`, and the TSS descriptor is added at selector `0x28`; no user-mode or per-task kernel-stack claim is introduced.
- M1 fault policy: normal faults use IST 0 and double fault uses IST 1. Reports use `kernel::kprintln!`, never the recursive user `println!` path. Ordinary app classification is saved RIP below `0xFFFF_8000_0000_0000` plus saved IF=1; only then is an owned copy of the current task name read. Kernel-classified faults do not dereference task state. Double fault is always kernel-classified because its saved frame is not a reliable app/kernel classifier. M1 halts every fault, including app faults; M4 will implement teardown.
- M1 unsafe records: `arch/x86/x86_64-mmu/src/gdt.rs:17` — the `unsafe extern "C"` declarations name the assembly-owned writable GDT descriptor slots and `reload_gdt`; `arch/x86/x86_64-mmu/src/gdt.rs:27` — the single hardware-initialization block writes the static TSS/IST pointers, builds the descriptor, reloads the GDT and loads the TSS. The existing IDT unsafe block is extended for IST indices without adding another token. The high probe gets its own fresh VM and skips everywhere except the twin.
- M1 design-review answers: (1) the architecture docs match the writable GDT, unchanged STAR selectors, two IST stacks, handler vectors, ordinary saved-RIP/IF classification, kernel-only double fault and M1 halt behavior; (2) no new lower-layer trait boundary or concrete memory model was added, and the task name is an owned fixed-size value; (3) M1 creates no resource and adds no release route, so there is no wrong-route release caller; (4) initialization allocates two fixed 16 KiB stacks once in BSS and fault reporting copies at most a 32-byte name, with no per-task create/release loop; (5) M1 changes no `system` or `protocol/*` item; (6) the current dirty-tree twin kernel is 1,450,752 bytes with settled free memory 127,714 KiB and the matching pin, while the x86_32 `faultprb` is 43,700 bytes; (7) the x86_32 app cost is +156 bytes from M0's 43,544 bytes and its kernel is unchanged. The approved ordinary-fault classifier and two-stack layout remain unchanged. A pre-syscall app entry fault can therefore be kernel-classified because first dispatch has IF=0, and nested ordinary exceptions are not claimed to be recovered; both are M4/design-review follow-ups, not silently expanded M1 scope. Task names are copied verbatim, so control characters in an unusual argv0 also remain a report-formatting follow-up.

## Milestones

### M1 — report faults

Edits:

- Added a writable GDT with a TSS descriptor at selector `0x28`, two 16 KiB IST stacks, and exception handlers for vectors 0, 6, 8, 12, 13 and 14. Existing STAR selectors remain unchanged. Fault reports use kernel output and M1 halts every fault; ordinary app classification uses saved RIP/IF and an owned copy of the current task name, while double fault is always reported as a kernel fault without a task-state lookup.
- Added `faultprb high`, writing to 4 GiB, and a fresh-VM integration case requiring vector 14, error `0x2`, address `0x100000000`, `task=faultprb`, the app-fault halting line, no returned write or later prompt, and a still-running VM. Updated the memory-model and interrupt contracts plus the fault-stack rationale and unsafe-baseline record. The new IST storage reduced settled twin free memory to 127,714 KiB, so the `rom_release` twin pin moved from 127,750 to 127,714 in the same milestone.
- Target build `cargo build -p rosx-x86_64-mmu --target arch/x86/x86_64-mmu/rosx-mmu.json -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec`: PASS, exit 0. `cargo xtask build x86_64-mmu`: PASS, exit 0; release kernel 1,450,752 bytes and `faultprb` 48,536 bytes on this dirty M1 tree. `cargo xtask build x86_32`: PASS, exit 0; `faultprb` 43,700 bytes and no x86_32 kernel change.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check-final-r3 cargo xtask check`: PASS, exit 0, 40 s, head `5883c17f82d4`, `DIRTY-TREE`, after the code, test and documentation edits; the log ends `check: all stages green`. The final evidence/friction-only pre-commit check `m1-check-final-r4` also PASSed, exit 0, 41 s, on the same head and `DIRTY-TREE`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh m1-fault-probe env ROSX_ARCH=x86_64-mmu ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-comet/target/rosx-mmu/release/rosx-x86_64-mmu cargo test -p tests-integration --test fault_probe -- --test-threads=1 --nocapture`: PASS, exit 0, 7 s, head `5883c17f82d4`, `DIRTY-TREE`; all 3 tests passed. The high case passed on the real twin and `null`/`text` still returned cleanly.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check-final-r2 cargo xtask check`: PASS, exit 0, 45 s, head `5883c17f82d4`, `DIRTY-TREE`, after the double-fault and pin edits. `cargo xtask check-style` and the unsafe-record check also pass.
- The first `m1-twin-test` run FAILed, exit 101, 268 s, at the same head with `DIRTY-TREE`: `rom_release` measured free 127,714 KiB against the old 127,750 KiB pin. The focused `m1-twin-test-rerun-rom_release-x86_64-mmu` rerun also FAILed, exit 101, 2 s, with the same measurement, so this was a real footprint change rather than a first-boot timeout. The pin is now 127,714 KiB as the plan requires.
- Final full twin gate `ROSX_ARCH=x86_64-mmu bash .claude/skills/xtask-verify/scripts/suite.sh m1-twin-test-final2 cargo xtask test`: PASS, exit 0, 560 s, head `5883c17f82d4`, `DIRTY-TREE`. The log shows all 3 `fault_probe` tests passing, including `high_reports_and_halts_in_its_own_vm`, `rom_is_released_once_after_the_boot_plan` passing, and the trailing boot test reporting 26 checkpoints, 0 failures and 1 skip (`real-kernel-boot64`, whose real-kernel disk artifact was absent).

### M0 — pin the behaviour

Edits:

- Added `apps/faultprb` with required-argument help, named `null` and `text` topics, and one volatile probe wrapper. `null` writes zero to address 0; `text` writes the original byte back at kernel text start.
- Registered the app in the workspace, the two x86 app rosters, the pinned roster tests, the dependency rules and the design-review map. Added the one-token unsafe baseline and its decision/rationale records.
- Added `tests-integration/tests/fault_probe.rs` with a separate twin VM for each case. Each case requires its completion marker and shell prompt and rejects fault, faulted, abnormal-exit and panic reports; every other architecture skips before spawning QEMU.

Gate on head `69ec580d74c5` with these edits uncommitted (so the verdict carries `DIRTY-TREE`):

- `cargo test -p x86_64-generic`: PASS, exit 0, 0 unit tests and 0 doc tests. The full `cargo xtask check` log also shows both targets running, settling the host-test-path claim without inventing test coverage.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check`: first run FAIL, exit 101, because rustdoc rejected the doc comment on the unsafe expression; after moving the comment onto `write_probe`, PASS, exit 0, 185 s, head `69ec580d74c5`, `DIRTY-TREE`. The final log ends `check: all stages green`.
- Final pre-commit rerun `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-final cargo xtask check`: PASS, exit 0, 41 s, head `69ec580d74c5`, `DIRTY-TREE`.
- Final evidence pre-commit rerun `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-evidence-check cargo xtask check`: PASS, exit 0, 42 s, head `474349453ec4`, `DIRTY-TREE`.
- `ROSX_ARCH=x86_64-mmu bash .claude/skills/xtask-verify/scripts/suite.sh m0-twin-test cargo xtask test`: PASS, exit 0, 630 s, head `69ec580d74c5`, `DIRTY-TREE`. `tests/fault_probe.rs` ran 2 tests and both `null_returns_cleanly_on_the_unprotected_twin` and `text_returns_cleanly_on_the_unprotected_twin` passed; `rom_release` passed. The trailing boot-test reported 26 checkpoints, 0 failures and 2 skips (`real-kernel-boot32` and `real-kernel-boot64`, whose real-kernel disk artifacts were absent).
- Clean-head measurements on `474349453ec494a792a0e620e964a9716df6a71f`:
  - `stat -c '%n %s bytes'` measured the twin kernel at **1,444,848 bytes**, `faultprb` at **43,544 bytes** for x86_32 and **48,304 bytes** for x86_64. `md5sum target/rosx-mmu/release/rosx-x86_64-mmu` measured `b8b88f00d9085cd29ae16c2e1841cc87`.
  - `size -A target/rosx-mmu/release/rosx-x86_64-mmu` measured: `.text` 264,702; `.rodata` 11,294; `.data` 8,832; `.got` 1,624; `.bss` 94,928; total **381,380 bytes**. These are absolute section records, not a base-to-head delta.
  - `bash .claude/skills/xtask-verify/scripts/suite.sh m0-free-memory env ROSX_ARCH=x86_64-mmu ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-comet/target/rosx-mmu/release/rosx-x86_64-mmu cargo test -p tests-integration --test rom_release -- --test-threads=1 --nocapture`: PASS, exit 0, 2 s, clean head `474349453ec4`; `rom_release` printed **free 127750 KiB, released 872 KiB**.
  - The twin arm of `rom_release.rs` is re-pinned from 127753 to **127750 KiB** in this evidence commit. `m0-free-memory-repin` reran the same focused test after the edit: PASS, exit 0, 2 s, `DIRTY-TREE`, with the same free value.
- M0 behavior commit: `474349453ec494a792a0e620e964a9716df6a71f` (pushed to `claude/funny-babbage-0ufezs`).

What it proves: the new app and roster compile through the full check, the roster tests pass, the unsafe record is complete, the host-test path exists, and both probes return and exit cleanly on the real twin. The size and free-memory values above belong to the clean behavior commit; this evidence commit records them and re-pins the twin's test floor.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | cargo xtask check first run failed: unused doc comment on the unsafe expression | TASK | 1 round
M0 | m0-twin-test waited for another worktree's verify during the quiet-host check | ENV-TRAP | 1 queued run
M1 | m1-twin-test failed rom_release after the new IST stacks changed settled free memory from 127750 to 127714 KiB | TASK | 1 round
M1 | focused repin and the first final suite waited for another worktree's quiet-host lock | ENV-TRAP | 1 queued run
M1 | a 600-second background wrapper timeout terminated the waiting suite before it started | ENV-TRAP | 1 restarted run
