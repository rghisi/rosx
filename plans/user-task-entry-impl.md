# User task entry and exit — implementation evidence log

Parent document: `plans/user-task-entry.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **ABI approval.** The plan's `Spawn` gains an argument register, a user ABI change needing maintainer approval. Approved: the user invoked `execute-plan` on #245 after its body states that merging the plan PR approves the `Spawn` change. Recorded here per the plan's own note.
- **Base.** Executed on `claude/funny-babbage-0ufezs` at `d2cfff4`, a merge of `origin/main@df3eca8` (#244). The plan's precondition ("Execute after PR #243 and PR #244 have merged") is satisfied — #243 (`1d95752`) and #244 (`df3eca8`) are both in `main`.
- **#242 merged first (settles Unverified #3).** `origin/main` history shows #242 (kernel pipes) merged before this plan's base. Its change to `usrlib/src/runtime.rs` means the `start` lang item already does end-of-program work (stdio init/detach) before the app returns. Therefore `_start` in M1 must keep that end-of-program work before it calls `Syscall::exit`. This is the "if it did" branch of Unverified #3.
- **M2: `thread_start` lives in `usrlib/src/syscall.rs`, not `runtime.rs`.** The plan names the module nowhere; `runtime` is compiled only under the `runtime` feature, while `Syscall::spawn` (which names the trampoline) compiles in every build, including usrlib's host tests. Next to its only caller keeps every build whole.
- **M2: `thread_start` exits with the raw `Exit` syscall, not `Syscall::exit`.** `Syscall::exit` detaches stdio; the stdio statics are process-wide, so the first thread out would close the process's pipes for every later print (the `threads` workers print and main prints after joining). The plan's goal — the thread ends through the `Exit` syscall, never by returning — holds; the detach is program-exit work and stays with `_start`/`Syscall::exit`. Recorded in the M2 entry as the deviation; its original witness claim (the M0 pin) was corrected in review round 1 — a bare `threads` carries no stdio marker, so `detach` there is a no-op — and the corrected witness is the piped case with its mutation evidence.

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

### M2 — threads enter at `thread_start`

**ABI approval.** The plan PR's merge approves the `Spawn` argument change (see *Decisions taken* under M0); this is the one commit carrying both sides of the ABI, as the plan requires.

**Edits.**

- `kernel/src/task.rs`: `Task` gains `entry_argument`; `prepare_entry` passes it as the second parameter to `initialize_stack` (it was the hardcoded 0). New `user_thread_wrapper(entry, argument)` calls `entry(argument)` after `allow_preemption` and keeps `terminate_and_yield` as the fallback; `TaskFactory::entrypoint` takes the argument and builds on the new wrapper. `task_wrapper` stays for kernel function tasks; `new_entrypoint_task` (test helper) keeps its signature and passes argument 0.
- `kernel/src/syscall/process.rs`: `Request::Spawn { entry, argument }`; `decode` reads `arg2`; `ProcessHost::spawn` takes both; the FakeHost records both and the unit tests pin the decode of both registers and the host receiving both (`spawn 4096 8192`).
- `kernel/src/syscall/hosts.rs`: `spawn` passes the argument to `task_factory.entrypoint`.
- `usrlib/src/syscall.rs`: `thread_start(function) -> !` calls `fn()` and leaves through the **raw** `Exit` syscall at 0; `Syscall::spawn` sends `(thread_start, entrypoint)`. The trampoline lives here, not in `runtime.rs`, because `runtime` is behind the `runtime` feature while `Syscall::spawn` compiles in every build.
- `docs/rationale/user-thread-entry.md`: new; covers the wrapper, the trampoline and the no-detach decision.
- `docs/architecture/exit-status-and-ownership.md`: the entry invariant and the design paragraph now cover the thread side.
- `xtask/style-baseline.txt` + `docs/decisions/gate-baseline-unsafe-raised-2026-12-23-2.md`: kernel 375 → 376, usrlib 70 → 71.

**Deviation from the plan, recorded.** The plan says `thread_start` ends with `Syscall::exit(0)`. Implemented instead as the raw `Exit` syscall **without** `stdio::detach`: the stdio statics belong to the whole process, and `Syscall::exit` detaches — the first thread out would close the process's stdout/stdin pipes for every later print (the `threads` app's workers print, and main prints `S1 FINAL` after joining; a detach would truncate or misroute that output and could end the shell's capture early). The plan's goal (B) — a spawned thread ends through the `Exit` syscall, never by returning — holds exactly; only the program-exit-only detach is left out. The M0 pin was first recorded here as the witness; review round 1 showed it cannot fail (a bare `threads` has no stdio marker, so `detach` is a no-op there) and added the real witness: `piped_threads_do_not_close_the_pipe_for_the_rest_of_the_program`, with the mutation evidence in the review round 1 section below.

**New unsafe tokens** (from `new-unsafe.sh --block`; the `usrlib/src/runtime.rs` lines it lists are M1's, shifted by the edit above them):

- `kernel/src/task.rs:460` — the transmute of the `Spawn` entry address into `fn(usize)`: the address came from user space through the syscall edge and the type system cannot check it; the wrapper is the kernel's entry shim until R3.
- `usrlib/src/syscall.rs:28` — the transmute of the function address into `fn()`: the address arrived as the trampoline's argument from the kernel and is only known to be a function address by the ABI.

**Gate.**

- `cargo xtask check` (suite `check`): first run **FAIL** in 0 s — the new rationale file lacked a final newline; appended. Second run **PASS**, exit 0, head `bcf3386`, 45 s.
- Kernel unit tests: `cargo test -p kernel -- --test-threads=1` — **839 passed** (838 + the new argument test). usrlib host tests: **93 + 3 passed**.
- Every built app has `_start` as its entry: after `cargo xtask build riscv64` and `cargo xtask build x86_32`, all **150 ELFs (50 per arch) verified, 0 mismatches**. The trampolines disassemble as designed on all three ABIs: x86_64 `call *%rdi` + `syscall 4`, x86_32 `call *0xc(%esp)` + `int 0x80`, riscv64 `jalr a0` + `ebreak` — each with exit code 0.
- x86_64 (`cargo xtask test`, suite `test`): **PASS**, exit 0, head `bcf3386`, 311 s; `boot_and_exit_status` (the threads case, now over the `thread_start` → `Exit` path) passed in-session.
- x86_32 (suite `test-x86_32`): first run **FAIL** (exit 101, 388 s) on `partitioned_hdd_flow` and `vfs_hdd_flow` — 60 s prompt timeouts with empty transcripts on a quiet host, right after a full kernel rebuild. Both failed targets rerun **PASS** (11 s and 15 s), then the full suite rerun **PASS**, exit 0, head `bcf3386`, 289 s. The slow-first-boot-after-rebuild pattern, not the M2 change: `boot_and_exit_status` passed in the first run, and neither disk-flow test spawns a thread.
- riscv64 (suite `test-riscv64`): **PASS**, exit 0, head `bcf3386`, 32 s.

M2 is green: the gate, the entry verification on all 150 ELFs, and the integration suites of all three arches.

**Recorded head.** M2 landed as `bae59e7`; the verdicts above ran on its content (the pre-commit hook re-ran the full `cargo xtask check` gate green on the committed tree). Next step: V — merge evidence.

## V — merge evidence

- `cargo xtask verify` (suite `verify`): **PASS**, exit 0, head `c70e15d`, 655 s — no STALE-HEAD, no DIRTY-TREE. The gate, the full integration on both x86 arches and the boot test, on the final head.
- riscv64 integration suite (suite `test-riscv64`, the CI pattern: `ROSX_ARCH=riscv64` + the built `riscv64` kernel ELF): **PASS**, exit 0, head `c70e15d`, 32 s.

The plan's merge evidence is complete on `c70e15d`.

PASS verify exit=0 head=c70e15ddaaf4 seconds=655
PASS test-riscv64 exit=0 head=c70e15ddaaf4 seconds=32

## Review round 1 (rghisi, on `df82387`)

Two required findings, two notes, one question — all about what the checks prove, no code defect found.

1. **Required** (`plans/user-task-entry-impl.md` M2 deviation): the claim that the M0-pinned `threads` output is the witness for the no-detach choice is false — a bare `threads` gets no stdio marker (`marker_for` in the shell launcher), so `STDOUT_PIPE` stays `NO_PIPE` and `detach` is a no-op; no check pins the no-detach choice. Fix: add a case that pipes the program, show it fails when `thread_start` calls `Syscall::exit`, correct the claim in the impl log, the PR body and the rationale.
2. **Required** (`docs/rationale/user-thread-entry.md` Evidence): no check reads a returning thread's exit status; the sentence overclaims. Fix: add a check that calls `wait_for_exit_status` on a spawned thread (chosen over rewording).
3. **Note** (`docs/architecture/exit-status-and-ownership.md` invariant): "the program with its return code" misleads — the generated `main` discards the app `main`'s value and returns 0, so a returning main always reports `Clean(0)`. State the fact in the invariant.
4. **Question** (`plans/mmu-roadmap.md`): do other branches add `plans/memory-model-seam.md` and `plans/memory-request-purpose.md`? Answer: yes — `origin/claude/funny-babbage-0ufezs-memory-model` carries `plans/memory-model-seam.md` (+impl), `origin/claude/funny-babbage-0ufezs-memory-purpose` carries `plans/memory-request-purpose.md` (+impl).
5. **Note** (`plans/user-task-entry.md` status line): still says `planned` / "Nothing in this plan is built yet". Update it.

Findings and fixes, with the mutation evidence:

1. **Fixed — the no-detach witness.** New case `piped_threads_do_not_close_the_pipe_for_the_rest_of_the_program` in `boot_and_exit_status`: it runs `threads | wc` and requires wc's `lines words bytes` answer to count at least 5 lines. On the correct code all six of main's prints cross the pipe (`S1 SPAWN`, `S1 FINAL`, `S2 SPAWN`, `S2 SPIN_TICKS`, `S3 SKIP`, `S5 WORKER_EXIT`); the workers' own prints never cross it (the pre-existing misrouting below), so they cannot be the signal — main's prints are. **Mutation evidence:** with `thread_start` changed to end in `Syscall::exit(0)` (the exact mutation the finding names), the case **fails**: wc counts `1 8 45` — only `S1 SPAWN two workers over one atomic counter` (45 bytes) crossed the pipe before the first worker's exit detached stdio, and every later main print bypassed wc to the raw console (still in the transcript, not counted). Reverted; the case passes again (26.4 s). The witness claim is corrected in the Decisions-taken bullet, in the M2 deviation record above, in the rationale and in the PR body.
2. **Fixed — the returning-thread status pin.** The `threads` app gains scenario S5: spawn `status_worker` (a function that returns) and reap it with `Syscall::wait_for_exit_status`, printing `S5 WORKER_EXIT=Clean(0)`; `returning_threads_terminate_and_wake_their_parent` now expects that line. The reviewer offered rewording as the alternative; the check was chosen to pin the status. The rationale's Evidence sentence now names exactly this check.
3. **Fixed — the invariant wording.** `docs/architecture/exit-status-and-ownership.md`: the entry invariant now states that a program whose `main` returns always reports `Clean(0)`, because the generated `main` (the `start` lang item body) discards the app `main`'s value and returns 0.
4. **Answered — the roadmap's missing files.** `plans/memory-model-seam.md` (+ `-impl.md`) exists on `origin/claude/funny-babbage-0ufezs-memory-model`; `plans/memory-request-purpose.md` (+ `-impl.md`) exists on `origin/claude/funny-babbage-0ufezs-memory-purpose`. Neither is on this branch. Answered in the PR review thread.
5. **Fixed — the plan status line.** `plans/user-task-entry.md` now records the plan as built (M0/M1/M2/V executed in PR #245).

**Found out of scope while building the pin (todo filed).** The piped diagnostic showed the `threads` workers' own prints vanish entirely under a pipe: `IpcManager::send_message` routes to the server mailbox only when the caller is the connection's `client_task`, so a worker printing on main's cached kpiped connection sends its write request into the client's own mailbox, and the worker's receive future consumes it as a bogus reply — a `Protocol` error that `stdio::print` swallows (`let _ =`). The bytes never reach kpiped; the same misrouting is the threads app's S3 scenario (`worker_message_misrouted_not_rejected`). Pre-existing: this PR does not touch `kernel/src/ipc/ipc_manager.rs` or `usrlib/src/stdio.rs`. Filed as `docs/todo/spawned-task-stdio-pipe-writes-misroute.md`. It does not weaken anything in this PR: the no-detach decision is pinned by main's prints (the mutation evidence above), and the S5 status check never touches stdio.

**Superseded by PR #248 the same day.** #248's B3 is this bug: its plan already names the mechanism (`send_message` routes by `caller == client_task`, a send from another task lands in the client's own mailbox; `apps/threads` S3 prints this routing), and `a8ae33c` ("Fix the piped-stdio connection for a spawned task") drops the static stdio connection cache for per-call connections — repro `ipcprobe b3 | cat`, test `b3_a_spawned_task_prints_into_the_pipe`; measured +17% (x86_64) / +25% (x86_32), with the per-task cache deferred to #249's task-id syscall. The todo file is deleted as the work it describes is complete on that branch. This PR stands either way: after #248 the workers' lines cross the pipe too, so the piped case's wc counts more lines, never fewer, and the no-detach mutation evidence is unaffected (detach still closes the pipe ends).

**Verdicts for the review round.** The fixes landed as `1ab8ffe`; its content ran through the pre-commit gate.

- `cargo xtask verify` (suite `verify-r1`): **PASS**, exit 0, head `1ab8ffe`, 660 s — no STALE-HEAD, no DIRTY-TREE; the gate, the full integration on both x86 arches and the boot test.
- riscv64 integration suite (suite `test-riscv64`): **PASS**, exit 0, head `1ab8ffe`, 33 s.
- `boot_and_exit_status` on x86_32 (the new piped case on the 486 profile): **PASS**, 27.1 s on the same content as `1ab8ffe` (run pre-commit; verify-r1's x86_32 rows are green too).
- x86_64: the piped case **PASS**es after the mutation revert (26.4 s) and inside verify-r1.
- `cargo xtask check`: **PASS**, exit 0, 35 s (run at head `df82387` with the round's content uncommitted); the pre-commit hook re-ran the full gate green on the committed tree.

PASS verify-r1 exit=0 head=1ab8ffe829cc seconds=660
PASS test-riscv64 exit=0 head=1ab8ffe829cc seconds=33

## Merging main (#246, #248) and re-pinning after the B3 fix

`origin/main` merged at `2f125ef3` (#248 "Fix five IPC lifetime and routing bugs", carrying the B3 fix for exactly the vanishing piped stdio writes this log's review round discovered, and #246 "Separate memory requests") as `55f869e4`. No conflicts — the two overlapping files (`AGENTS.md`, `kernel/src/syscall/hosts.rs`) changed in different regions. Gate `check-merged`: **PASS**, exit 0, 60 s.

**#248's B3 fix changes this pin's numbers, and the review-round floor silently broke.** Post-merge diagnostic of `threads | wc`: wc counts **30 lines / 821 bytes**, where the same command counted 6 / 184 before the merge — the `threads` workers' `S1 WORKER` and `S2 spin ticks` lines now cross the pipe, because #248's per-call stdio connections end the misrouting. The review-round mutation was then re-run: with `thread_start` ending in `Syscall::exit(0)`, wc counts **9 lines / 300 bytes** (S1 SPAWN plus the workers' 8 `S1 WORKER` lines, all crossing before the first worker's exit detaches stdio) — **above the old floor of 5, so the case passed and the pin was broken by the merge**. `PIPED_THREADS_MIN_PIPE_LINES` raised 5 → 12, bounded by the deterministic lines only: the mutation caps at 9 (1 + 8 worker lines; every later line — the spinner's, S2–S5's — bypasses the pipe after the detach), correct code floors at 14 (6 main lines + 8 worker lines, before any `S2 spin ticks` add). Re-verified both directions: the mutation **fails** ("wc counted 9 lines (64 words, 300 bytes), want at least 12"), the correct code **passes** (26.5 s, ~30 lines).

**The no-detach decision is unchanged by #248.** Per-call connections do not alter `detach`'s closing of the pipe ends; a thread exiting through `Syscall::exit` still strands every later print outside the pipe — the mutation now counts 9 lines instead of 1, and the raised floor catches it again.

Full merge-evidence verify on the post-floor-fix head (`8e65d8a8`): gate, x86_64, x86_32 and riscv64 integration and boot-test all green in one run (765 s; the log's verify stage lines confirm every arch ran, riscv64 integration included). The standalone riscv64 suite re-run on the same head: PASS, 38 s.

PASS verify-merged2 exit=0 head=8e65d8a81c9e seconds=765
PASS test-riscv64-merged2 exit=0 head=8e65d8a81c9e seconds=38

## Review round 2

Two comments on the post-merge head. One required, one note, both about text this branch wrote:

1. **Fixed — stale counts in the rationale** (`docs/rationale/user-thread-entry.md`, Invariants and Evidence): the file still carried the pre-merge mutation counts ("one line instead of six"), which `8e65d8a8` had superseded but not updated here. Both places now name the floor `PIPED_THREADS_MIN_PIPE_LINES` without counts, per the reviewer's offered alternative; the measured counts stay in this log, where the merge section records them.
2. **Fixed — overclaim removed** (this file, review-round fix 2): calling the S5 check "the direct evidence for the plan's goal (B)" was false. A thread that *returns* into `user_thread_wrapper` also reports `Clean(0)` — `terminate_and_yield` sends that status — so S5 passes with and without the raw `Exit` syscall in `thread_start`. The evidence for goal (B) is `thread_start`'s `-> !` signature and the M2 disassembly; S5 pins only the returning-thread status, which is all the rationale claims.
3. **Fixed — the two CI failures of this branch, recorded.** Both are stall-family flakes; each sighting went to its existing todo file (no new file), and both are in the PR body:
   - Run 51422071330 (head `b7e5ffe3`) attempt 1, job 158892938793, `Integration Tests (riscv64)`: `rom_is_released_once_after_the_boot_plan` sends `mem` as the first command after boot and times out after 60 s waiting for `uptime:` after mark 3803; attempt 2 passed. This is the **first CI sighting** of the family in `docs/todo/riscv-input-stall-flake.md` — recorded there as the seventh sighting, with the case name, the `qemu registers:` values (`pc` = `sepc` = `0x8020049e`, `scause` = `0x8000000000000005` — the last trap is the supervisor timer interrupt, not an external one, no `[UARTD]` line) and their attribution, and its "never seen in CI" claim corrected. Read against this build's symbol map, `0x8020049e` is `Riscv64Cpu::halt + 4` (the instruction after `wfi`) — the same `pc` as the local snapshots, so by the todo's own rule a live idle guest with the input path suspect. (Round 2 first recorded this sighting claiming the attempt-1 log was unretrievable; the review showed job 158892938793's log is available and the claim was false — corrected here and in the todo.)
   - Run 51426296009 (head `92b07ede`) attempt 1, job 158907387457, `Integration Tests (x86_32)`: `slices_are_first_class_devices_on_a_partitioned_disk` timed out after 60 s waiting for `rose>` after mark 3441 — the same case and signature as the 2026-12-23 local addendum in `docs/todo/chase-the-remaining-boot-stalls-under-kvm.md`; added there as a CI sighting.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | cargo xtask test first run failed on fat_partition_flow slow first boot after kernel rebuild; single-target rerun passed, full rerun passed | ENV-TRAP | one rerun of the failed target plus one full-suite rerun (~6 min)
M1 | cargo xtask check first run failed: unused_doc_comments on the extern main block (rustdoc does not document extern blocks); moved the rationale link onto _start | ENV-TRAP | one gate rerun (~40 s)
M1 | x86_32 suite first run failed: boot chain not staged (target/boot32/stage1.bin); CI runs cargo xtask build x86_32 before the suite and I started the suite first | ENV-TRAP | one 7 s failing run plus one build (~1 min)
M2 | x86_32 full-suite first run failed on partitioned_hdd_flow and vfs_hdd_flow with 60 s empty-transcript timeouts right after a kernel rebuild; both targets reran green in ~15 s and the full suite rerun passed | ENV-TRAP | two target reruns plus one full-suite rerun (~12 min)
M2 | cargo xtask check first run failed: new rationale file missing final newline (write tool strips it) | ENV-TRAP | one 0 s gate rerun
R1 | review round: the two witness claims (impl log, rationale) had no check behind them; fixed with the piped case, the S5 status pin and the mutation evidence | UNGUARDED | one review round (~50 min)
R1 | temporary diagnostic swap of the piped case's assertion left PIPED_THREADS_MIN_PIPE_BYTES and wc_counts_line unused; -D unused failed the build twice until the panic message referenced them | ENV-TRAP | two compile failures (~1 min)
R1 | while blocked on the background verify I spun no-op calls instead of ending the turn until the user forced recovery; recovered with one blocking wait on the suite PID (tail --pid) | ENV-TRAP | one user interruption
merge | merging main (#248 B3) silently broke the review-round pin: the fix raised the correct-code pipe count 6 to 30 and the mutation count 1 to 9, so the floor of 5 passed under the mutation again; caught by re-running the mutation post-merge, floor raised to 12 | UNGUARDED | one extra mutation round (~5 min)
