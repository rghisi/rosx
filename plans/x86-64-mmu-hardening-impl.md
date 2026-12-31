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

## Milestones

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
