# Test console channels — implementation evidence log

Parent document: `plans/harness-console-channels.md`. Base: `main@d68d2c3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason. The
  milestone entries below carry the full text; this is the index.
- **M2** — `Console` carries only the output half until M3 adds the keys field, because the
  plan introduces `KeyInjector` in M3.
- **M2** — the new `console` and `control` modules are `pub`, like every other module of
  this crate; nothing outside the crate uses them yet.
- **M3** — `InjectError::Unmappable` and the exhausted-retry panic keep the exact legacy
  wording, which names the monitor: the plan pins the existing messages and the monitor
  injector is the only production injector; the first UART injector widens the enum with its
  own change.
- **M3** — `Delivery` derives `Clone`/`Copy` so the test fake can report its policy per call.
- **M4** — `Console::for_arch` takes the registry's arch name (`&str`): no arch enum exists
  in `runner-core` or the harness.
- **M4** — `plans/riscv64-virt-port.md` is not on `main` yet; the todo and the architecture
  paragraph reference it as PR #232's plan.

## Milestones

### M0 — pin the behaviour

No production code changes; this entry records the three M0 results.

**1. Unit baseline (Today item 6).** `cargo test -p tests-integration --lib -- --test-threads=1`
on the base head `0bb8df5`: **68 passed, 0 failed** (finished in 0.26s), matching the plan's
baseline. Proves the lib target builds and passes with no QEMU and no `ROSX_KERNEL_ELF`, which
is what M1 pins into the gate.

**2. Monitor one-client claim (Today item 5) — settled.** Experiment 2026-12-19 on QEMU
(system default on this host), against a live `QemuSession::spawn()` on x86_64 with the base
kernel; a throwaway driver in `/tmp/opencode/monitor-experiment` (a path-dependency on
`tests-integration`, no repo file changed) ran, with the session's first monitor client
connected, this sequence:

- First client: `Monitor::connect` ok; `info status` served (`VM status: running`).
- Second client while the first is connected: the `connect()` **syscall blocks and does not
  return** (still blocked after 20 s; `Monitor::connect`'s 15 s retry cap is never reached
  because the cap is only checked between attempts and the blocking syscall never returns).
  The connection is **not refused** — it sits in the server backlog unserved.
- First client after the second attempt: still served (`info status` ok).
- A third client after the first disconnects: connect resolves in 464 µs and is served.

**Consequence for M2 (which assumed one client):** the claim holds, and the failure mode is
worse than assumed — a second client hangs rather than erroring, so no retry cap inside
`Monitor::connect` can rescue a two-owner design. `QemuControl` as the single owner of the
monitor connection is **required**, and a stray second connect would hang the test process,
not fail it. `QemuControl` must therefore also make a second connection unrepresentable in
the type system (the injector borrows, never connects).

**3. Integration baseline (oracle for M2/M3) — both arches green on the base head.**

- x86_64: `bash .claude/skills/xtask-verify/scripts/suite.sh m0-x86_64 cargo xtask test` →
  **PASS exit=0 head=0bb8df5 217 s** (log `target/suite-logs/m0-x86_64.log`). The log shows all
  43 test targets ran (38 test files plus the unit-test binaries): 2292 passed, 0 failed.
- x86_32: `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m0-x86_32 cargo xtask test` →
  **PASS exit=0 head=0bb8df5 242 s** (log `target/suite-logs/m0-x86_32.log`). The log shows the
  x86_32 build chain (stage2-32, `build x86_32 kernel`) and all 43 targets: 2292 passed, 0 failed.
- Both verdicts carry `DIRTY-TREE` because this impl log was being edited while they ran; the
  tree delta is confined to `plans/`, and no code path changed on the base head, so both runs are
  valid baselines for M2/M3. (They are characterisation evidence, not merge evidence; V runs on
  the final head.)

M0 gate: the three results above are recorded with their commands and outcomes; the only file
changed is this impl log (`plans/`). No production code changed.

### M1 — Put the crate's own unit tests in the gate

**Edit.** `xtask/src/main.rs`, `check_command`: one new stage after the unit-test stage —
`cargo test -p tests-integration --lib -- --test-threads=1`, no `ROSX_ARCH` set (exactly the
environment the M0 baseline pinned; the lib target needs no QEMU and no `ROSX_KERNEL_ELF`).
`verify` is untouched: its `run_tests(spec, false)` runs the whole workspace, which already
includes this crate's lib tests, so the new stage would only duplicate work there.

**Gate.** `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check`
→ **PASS exit=0 head=4014d83 17 s** (DIRTY-TREE: the stage edit itself); log
`target/suite-logs/m1-check.log` shows `==> check stage: tests-integration unit tests` and
**68 passed, 0 failed** — the M0-pinned baseline, unchanged after the stage landed.

**Deliberate-failure proof.** Broke one assertion in `tests-integration/src/sendkey.rs`
(`token_for('\n')` expected `"RET"`), ran `cargo xtask check`: **exit 101**, the log names the
stage (`==> check stage: tests-integration unit tests`, `failed: run the integration crate's own
unit tests (no QEMU needed)`) and the failing test with the assertion diff. Reverted;
`git diff` shows only the xtask edit.

**Risk 6 measured.** The stage adds ~2 s to a warm `cargo xtask check` (15 s → 17 s); the lib
test binary is already built by the preceding workspace stage on a warm target.

Commit: see the SHA recorded below in the M2 entry (the impl log carries it in the next commit).

### M2 — `QemuControl` and the output channel

**Edits.**
- New `tests-integration/src/control.rs`: `QemuControl` owns the monitor socket path and the
  lazily connected `Monitor`; `monitor_mut` (lazy connect, 15 s cap, panic names the socket),
  `quit` (existing connection or a fresh one with the 5 s drop cap, best effort), and a private
  `connect(cap)` that wraps the io error with the socket path. `DROP_QUIT_CAP` moved here as
  `QUIT_CONNECT_CAP`.
- New `tests-integration/src/console/mod.rs`: `OutputChannel` (`qemu_args`, `start`),
  `DebugconStdout` (args `-serial none -parallel none`; `start` takes the child's stdout into
  `output::spawn_reader`) and `Console` holding the output half.
- `qemu.rs`: `spawn_capturing` takes a `Console`; the `-serial none -parallel none` args and the
  stdout reader come from `DebugconStdout`, appended **after** `-monitor` so the QEMU argument
  order is byte-identical to before. The `monitor` field became `control: QemuControl`;
  `send_key` injects through `control.monitor_mut()`; `quit_qemu` is `control.quit()`. The five
  `spawn_capturing` call sites each pass `Console::new(Box::new(DebugconStdout))` (M4 replaces
  this with `Console::for_arch`). `-monitor unix:…` stays in `spawn_capturing`.
- `lib.rs`: `pub mod console;` and `pub mod control;`.

**Decisions taken.** The plan's M2 bullet says `spawn_capturing` takes a `Console`, but
`KeyInjector` lands in M3; `Console` therefore carries only the output half in M2 and gains the
keys field in M3. New modules are `pub` like every other module of this crate; nothing outside
the crate uses them yet.

**Unit tests (+2, now 70).** `DebugconStdout::qemu_args` equals exactly `["-serial", "none",
"-parallel", "none"]`; `QemuControl::connect` to a missing socket yields an error naming the
socket and the OS reason.

**Gate.** All from `target/suite-logs/`, head `085e978` with the M2 edits in the tree
(DIRTY-TREE is the edits themselves; no code path beyond the harness changed):
- `m2-check`: **PASS exit=0 15 s** — `cargo xtask check`, including the 70 lib tests.
- `m2-x86_64`: **PASS exit=0 192 s** — `cargo xtask test`; 43 targets, **2294 passed, 0 failed**
  (M0 baseline 2292 + the 2 new unit tests).
- `m2-x86_32`: **PASS exit=0 190 s** — `ROSX_ARCH=x86_32 cargo xtask test`; 43 targets,
  **2294 passed, 0 failed**.
- The oracle held: same target count, same test totals, zero failures on both arches — no flag
  drift, no lost output, no shutdown hang.

### M3 — The key injector, `ConsoleIo` and the fake

**Edits.**
- New `tests-integration/src/console/keys.rs`: `KeyInjector` (`qemu_args`, `inject`,
  `delivery`), `Delivery` (`Acked { attempts, cap }` | `Direct`), `InjectError` and
  `MonitorSendkey` — the existing `sendkey::token_for` encoder plus `QemuControl`, reporting
  `Acked { 3, 500 ms }` (the former `KEY_ATTEMPTS`/`ECHO_ACK_CAP`, moved here).
- New `tests-integration/src/console/io.rs`: `ConsoleIo` owns the `SharedOutput`, the
  `Box<dyn KeyInjector>` and the stderr tail; it carries the moved pacing logic (`mark`,
  `expect_output*`, `wait_until_since`, `content_since`, `send_key`, `send_key_acked`,
  `send_text`, `send_line`, `run_command`). `send_key_acked` now reads the policy from
  `delivery()`: `Direct` injects once and never waits for an echo; `Acked` keeps the 3-attempt
  echo-ack retry with the same panic text.
- `console/mod.rs`: `Console` gained the keys half and `into_io`, which moves the injector
  into the `ConsoleIo`.
- `qemu.rs`: the session now holds `io: ConsoleIo` and `control: QemuControl`; every console
  method delegates with an unchanged public signature. `spawn_capturing` appends the injector's
  `qemu_args` (empty for the monitor injector — the argument line is unchanged) and builds the
  `ConsoleIo` from the console. The pacing constants and `sendkey`/`strip_ansi` imports left
  the file.

**Decisions taken.**
- `InjectError::Unmappable`'s message keeps the exact legacy wording "cannot send character
  … over monitor sendkey", and the exhausted-retry panic keeps "sendkey attempts": the plan
  pins the existing messages, and the monitor injector is the only production injector. The
  first UART injector (riscv plan M6) widens the enum and the wording with its own change.
- `Delivery` derives `Clone`/`Copy` so the fake can report its policy per call; both fields
  are `Copy`.
- The fake injector lives in `console/io.rs`'s `#[cfg(test)]` module, per the no-test-only-
  surface rule; `ConsoleIo` is the unit-test seam the plan asked for.

**Unit tests (+10, now 80).** On a fake injector and a hand-fed `SharedOutput`: characters
arrive in order; a dropped keystroke is retried and the retry succeeds; exhausting the
attempts panics naming the character and the attempt count; `Direct` never waits for an echo
and injects exactly once; `run_command` sends once when `done` holds and resends until the
attempts run out on `Unknown command`; the mark window excludes earlier pushes; the monitor
injector panics on an unmappable character with the legacy message; the monitor injector
reports `Acked { 3, 500 ms }` and adds no QEMU flags. One test bug found and fixed on the
way: the first draft drove the retry tests through `send_key` (the raw seam) instead of the
acked path; the failure was immediate and local.

**Gate.** Head `705b745` with the M3 edits in the tree (DIRTY-TREE is the edits):
- `m3-check`: **PASS exit=0 16 s** — the gate's new stage shows **80 passed, 0 failed**.
- `m3-x86_64`: **PASS exit=0 192 s** — 43 targets, **2304 passed, 0 failed**
  (M2 total 2294 + 10 new unit tests).
- `m3-x86_32`: **PASS exit=0 190 s** — 43 targets, **2304 passed, 0 failed**.
- First `m3-check` attempt failed on the final-newline rule for the rewritten
  `console/mod.rs`; fixed at the cause (append the newline), never loosened.

### M4 — Selection, documentation and recorded deferrals

**Edits.**
- `console/mod.rs`: `Console::for_arch(arch: &str)` selects `(DebugconStdout,
  MonitorSendkey)` for `"x86_64"` and `"x86_32"`; any other name panics naming the arch and
  the todo file. Two unit tests pin the selection for both x86 arches and the refusal.
- `qemu.rs`: the five `spawn_capturing` call sites (the public `spawn_*` constructors) now
  pass `Console::for_arch(crate::arch::current().facts().name)`. There is no shared `Arch`
  enum to take — `runner-core` has none — so the selection key is the registry's arch name,
  the same string `ROSX_ARCH` carries.
- `docs/architecture/boot-media-and-harness.md`: one invariant line (console I/O crosses the
  two seams only; `QemuControl` is the single monitor owner and a second `connect()` blocks
  forever) and a "Test console channels" paragraph in Detail.
- `docs/todo/harness-uart-console.md`: the UART implementation deferral with its trigger
  (the first riscv64 `QemuSession`, planned as M6 of `plans/riscv64-virt-port.md`, which
  deletes the file); content is Design 3.5 by reference.
- `docs/decisions/harness-console-uart-for-x86.md`: `status: open`,
  `revisit-when: an x86 serial console ships as a product feature`; records D4 and the
  PS/2-coverage consequence.

**Decisions taken.** `for_arch` takes the arch *name* (`&str`) rather than an `Arch` type:
no arch enum exists in `runner-core` or the harness, and the name is the registry's own key.
`plans/riscv64-virt-port.md` does not exist on `main` yet — it is PR #232, unmerged — so the
todo and the architecture paragraph reference it as that PR's plan; the todo's trigger line
was corrected to name PR #232 before the V run (a docs-only touch-up committed with this
milestone's follow-up).

**Gate.** Head `bd27fca` with the M4 edits in the tree (DIRTY-TREE is the edits):
- `m4-check`: **PASS exit=0** — `cargo xtask check` with the lib stage at **82 passed, 0 failed**.
- `cargo xtask decisions` lists `harness-console-uart-for-x86.md` (open) and
  `harness-uart-console.md` (triggered todo).
- `m4-x86_64`: **PASS exit=0 195 s** — 43 targets, **2306 passed, 0 failed**.
- `m4-x86_32`: **PASS exit=0 190 s** — 43 targets, **2306 passed, 0 failed**.

## V — merge evidence

- **PASS verify exit=0 head=a95e6a98eeea seconds=369** — clean head, clean tree; log
  `target/suite-logs/verify.log`. The log shows every stage: the gate (check-style,
  check-arch, check-skills, skill-smoke, check-isa with the 486-clean audit), both builds,
  integration on x86_64 and x86_32 (**4612 tests passed, 0 failed** across the run) and
  **boot-test: 26 checkpoints, 0 failures, 0 skipped**.
- The earlier interrupted `verify` attempt (killed to correct the todo's PR #232 reference)
  produced no verdict and is not evidence.
- The per-milestone verdicts above belong to their recorded heads with the milestone edits
  in the tree; this verdict is the merge evidence for the final head.
- **Review round 1 re-evidence: PASS verify-round2 exit=0 head=a20498fcfaba seconds=372** —
  clean head, clean tree; log `target/suite-logs/verify-round2.log`: gate, both integration
  suites (**4614 tests passed, 0 failed**, the +2 over round 1 are the new shutdown test in
  the gate stage and the workspace run) and boot-test (**26 checkpoints, 0 failures,
  0 skipped**). The review-fix commits after `a95e6a9` are one test and docs; this verdict
  covers the round-1 head `a20498f`.

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Review round 1 (2026-12-19, rghisi, marker `pr-review:d934616`)

Findings and their disposition; each fix is its own commit with the gate green.

1. **Required** — the Risk 2 mitigation says the M3 tests include the shutdown-after-
   keystrokes path via the fake control seam; no test covered it and the deviation was not
   recorded.
   Fixed: `shutdown_after_keystrokes_reuses_the_one_monitor_connection` in
   `console/io.rs` drives a real keystroke (`ConsoleIo::send_key` through `MonitorSendkey`)
   against a fake monitor — a `UnixListener` that records every connection and command — and
   then `QemuControl::quit`; it asserts exactly one connection saw `["sendkey a", "quit"]`,
   so a dropped or doubled connection fails the test. Mutation-checked: making `quit` drop
   the shared connection and reconnect fails the test; reverted.
2. **Required** — the plan's status line still says "planned" and "Nothing in this plan is
   built yet". Fixed: the status line now states the executed state, following the
   `plans/syscall-host-seam.md` convention.
3. **Note** — the impl log's "Decisions taken" section still held the template placeholder.
   Fixed: the section now lists the decisions the milestone entries record.
4. **Required (body vs log)** — the PR body claimed a `quiet-host.sh` friction entry and
   three dropped-newline entries; the log had one newline entry and no quiet-host entry.
   Cause found: the two M0 `friction.sh` appends ran as parallel tool calls and one lost a
   read-modify-write race on this file. Fixed: the quiet-host entry is restored (marked as
   restored), the M4 newline drop is recorded, and the PR body is regenerated from the
   corrected log.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | plan-status.sh reported NEXT: M2 and showed commits for M0/M1/M4, but those commits only authored the plan docs and the impl log's milestone sections were empty template placeholders the script counted as entries; the executor had to verify by hand | ENV-TRAP | medium
M2 | the pre-commit gate refused the first M2 commit: the two new files were written without a final newline; fixed with printf and re-committed | ENV-TRAP | low
M3 | the file-writing tool dropped the final newline of the rewritten console/mod.rs a second time in this plan; check-style caught it at the gate; verify the final newline right after writing any file | ENV-TRAP | low
V | pkill -f 'xtask verify' matched the invoking shell's own command line and killed both the harness shell and the running verify; the restart cost a re-run; use the suite's own process or a pattern that cannot match the caller | ENV-TRAP | medium
M0 | restored in review round 1 — the original append raced a parallel friction.sh call and was lost: quiet-host.sh aborted its awk quiet-host check with 'cannot use gawk builtin load as variable name' on this host's gawk; the suite still ran and the verdict was printed, but the quiet check was partially broken | ENV-TRAP | low
M4 | the file-writing tool dropped the final newline of the two new docs files a third time in this plan; caught by checking the bytes before the commit | ENV-TRAP | low
Review round 1 | two friction.sh appends issued as parallel tool calls raced on this file and silently lost the M0 quiet-host entry; the reviewer caught it by comparing the PR body with the log; append friction entries sequentially, never in parallel | ENV-TRAP | medium
