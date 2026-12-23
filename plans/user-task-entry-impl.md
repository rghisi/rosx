# User task entry and exit — implementation evidence log

Parent document: `plans/user-task-entry.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **ABI approval.** The plan's `Spawn` gains an argument register, a user ABI change needing maintainer approval. Approved: the user invoked `execute-plan` on #245 after its body states that merging the plan PR approves the `Spawn` change. Recorded here per the plan's own note.
- **Base.** Executed on `claude/funny-babbage-0ufezs` at `d2cfff4`, a merge of `origin/main@df3eca8` (#244). The plan's precondition ("Execute after PR #243 and PR #244 have merged") is satisfied — #243 (`1d95752`) and #244 (`df3eca8`) are both in `main`.
- **#242 merged first (settles Unverified #3).** `origin/main` history shows #242 (kernel pipes) merged before this plan's base. Its change to `usrlib/src/runtime.rs` means the `start` lang item already does end-of-program work (stdio init/detach) before the app returns. Therefore `_start` in M1 must keep that end-of-program work before it calls `Syscall::exit`. This is the "if it did" branch of Unverified #3.

## Milestones

### M0 — pin the behaviour

**Edits.** No production code changed. Two additions to the integration suite:

- `tests-integration/tests/boot_and_exit_status.rs`: added `returning_threads_terminate_and_wake_their_parent`, which runs the `threads` app from the shell, expects `S1 FINAL=2000` and the `rose>` prompt, and asserts the run produced no `exited`/`panicked` report. This pins a returning thread waking its parent cleanly — the pin the plan says was missing (no suite ran `threads` before this change; verified by `grep -rn "threads" tests-integration/` returning only the README).

**Settlement of the three `Unverified:` items.**

1. **C signature of the compiler-generated `main` on the three user targets.** Disassembled the `main` symbol (at address 0) of `exiter` built for each target with `cargo build --release -p exiter --target <spec> -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec`. Rustc emits a symbol named `main` whose body is the `start` lang item with the app's `main` call injected; the app's real `main` is present under a mangled name (e.g. `_RNvCs...exiter4main`). The generated `main` always returns 0, so the returning-`main` status is always `Clean(0)`. Argument convention per target: x86_64 reads `rdi`/`rsi`; x86_32 reads `[esp+4]`/`[esp+8]`; riscv64 reads `a0`/`a1`. All three store argc/argv, call the startup marker and `stdio::init`, call the app `main`, call `stdio::detach`, and return 0.
2. **`ENTRY(_start)` pulls `_start` out of the `usrlib` rlib.** Probed by temporarily changing `usrlib/linker.ld` to `ENTRY(_start)` and adding `_start` to `usrlib/src/runtime.rs`, then rebuilding `exiter`. `readelf -h` showed `e_entry` moved off the generated `main` (0x0) onto `_start` (`0x2f00` on x86_64, `0x2920` on x86_32, `0x28ca` on riscv64), and `nm` showed both symbols present with `_start` distinct from `main`. Disassembly confirmed the call chain `_start → generated main → app main`, with the return value forwarded to `Syscall::exit`. On x86_32 the probe needed the current nightly's `unsafe extern` block and `#[unsafe(no_mangle)]`. The probe was reverted (`git checkout -- usrlib/src/runtime.rs usrlib/linker.ld`); the tree was clean afterward. This confirms the M1 design is valid: a `_start` in the usrlib rlib is reachable as the ELF entry.
3. **#242 merged first.** See *Decisions taken* above — settled: `_start` keeps end-of-program work before `Exit`.

**Gate.** All on unchanged production code (the only diff is the new integration case above):

- `cargo xtask check` (suite `check`): **PASS**, exit 0, head `d2cfff4`, 96 s. DIRTY-TREE only because of the new integration case, which is part of M0's edit and does not touch production code.
- `cargo test -p kernel -- --test-threads=1`: **838 passed; 0 failed**.
- `cargo xtask test` (suite `test`): first run **FAIL** (exit 101, head `d2cfff4`, 222 s) on `fat_partition_flow::fat_partition_mounts_by_autodetection_and_survives_reboot` — a slow first boot after the kernel rebuild, not related to this plan's change (no production code touched). Per the `xtask-verify` skill the single failed target was rerun: `rerun-failed.sh test --arch x86_64` → **PASS** (exit 0, 10 s), confirming the first-run failure was the known flake. `boot_and_exit_status` (the suite carrying the new case, one session with all cases) **passed** in the first run before the fat_partition failure stopped later targets (25.26 s). Full-suite rerun: **PASS**, exit 0, head `d2cfff4`, 302 s; `boot_and_exit_status` passed again with the new case in-session (24.83 s); no `test result: FAILED` line anywhere in the log. M0 is green on unchanged production code.

**Recorded head.** M0 landed as `d5f11ae`; the verdicts above ran on its content (the pre-commit hook re-ran the full `cargo xtask check` gate green on the committed tree). Next step: M1 — programs enter at `_start`.

### M1 — programs enter at `_start`

**Edits.**

- `usrlib/src/runtime.rs`: an `unsafe extern "C"` declaration of the generated `main` symbol and `pub extern "C" fn _start(argc, argv) -> !` that calls it and ends with `Syscall::exit(code)`. The `start` lang item stays untouched: it is the body behind the `main` symbol (argc/argv storage, stdio init from the startup marker, the app `main` call, stdio detach), so `_start` adds only the exit. The double `stdio::detach` (inside the generated `main`, then inside `Syscall::exit`) is safe: `detach` swaps the pipe id to `NO_PIPE` and returns on the second call.
- `usrlib/linker.ld`: `ENTRY(main)` → `ENTRY(_start)`.
- `docs/rationale/user-program-entry.md`: new, links both unsafe items, records the ABI contract and the idempotent-detach reliance.
- `docs/architecture/exit-status-and-ownership.md`: new invariant line and the design paragraph now says user programs enter at `_start` and leave through `Exit`, with the shim return path a fallback until R3.
- `xtask/style-baseline.txt` + `docs/decisions/gate-baseline-unsafe-raised-2026-12-23.md`: unsafe usrlib 67 → 70, reason recorded (the plan anticipated the new unsafe; approval is the plan PR).

**New unsafe tokens** (from `new-unsafe.sh --block`, base `main`):

- `usrlib/src/runtime.rs:19` — the `unsafe extern "C"` block declaring the compiler-generated `main` symbol: the symbol exists in every user binary (rustc emits the `start` lang item body under that name) but its ABI is not checkable in Rust.
- `usrlib/src/runtime.rs:26` — `#[unsafe(no_mangle)]`, the attribute form the current nightly requires to export `_start` under the fixed name the linker script names.
- `usrlib/src/runtime.rs:28` — the call through the extern declaration: the argument-forwarding contract (argc/argv passed untouched, per the M0 disassembly evidence) is proven only by the ABI, not by the type system.

**Gate.**

- `cargo xtask check` (suite `check`): first run **FAIL** — `unused_doc_comments` on the extern block (rustdoc does not document extern blocks); the rationale link moved onto `_start`, which contains both unsafe items. Second run **PASS**, exit 0, head `ae9f0b4`, 39 s.
- Every built app has `_start` as its entry: after `cargo xtask build riscv64`, every ELF under `target/rosx-user/release/`, `target/rosx-i486-user/release/` and `target/rosx-riscv64-user/release/` was compared (`readelf -h` e_entry vs `nm` `_start`): **50 + 50 + 50 ELFs, 0 mismatches**.
- `cargo xtask test` (x86_64, suite `test`): **PASS**, exit 0, head `ae9f0b4`, 302 s.
- x86_32 integration suite (`test-x86_32`, CI pattern: `ROSX_ARCH=x86_32` + the built `rosx-x86_32` kernel ELF): first run **FAIL** in 7 s — the boot chain was not staged (`target/boot32/stage1.bin` missing); the harness says to run `cargo xtask build x86_32` first, which CI does. Staged, then rerun: **PASS**, exit 0, head `ae9f0b4`, 279 s; 44 test binaries green, `boot_and_exit_status` (with the new threads case) passed, zero `FAILED` lines.
- riscv64 integration suite (`test-riscv64`, CI pattern: `ROSX_ARCH=riscv64` + the built `riscv64` kernel ELF, after `cargo xtask build riscv64`): **PASS**, exit 0, head `ae9f0b4`, 31 s; 44 test binaries green, zero `FAILED` lines; the disk/NIC cases skip on this port by the arch guards, the boot-and-exit session ran and passed (3.79 s).

M1 is green: the gate, all 150 app ELFs entering at `_start`, and the integration suites of all three arches.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | cargo xtask test first run failed on fat_partition_flow slow first boot after kernel rebuild; single-target rerun passed, full rerun passed | ENV-TRAP | one rerun of the failed target plus one full-suite rerun (~6 min)
