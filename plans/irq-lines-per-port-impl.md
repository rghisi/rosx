# IRQ lines per port — implementation evidence log

Parent document: `plans/irq-lines-per-port.md`. Base: `main@c16b3bc`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The psx `USER_IRQ_LINES` constant lives in the psx **lib** (`arch/mips/psx/src/lib.rs`), not beside the controller in the bin: the bin is `test = false` in `arch/mips/psx/Cargo.toml`, so `cargo test -p psx` never compiles it, and the plan's "one test pins that psx offers 2 and not 6" needs a host-testable home. The bin's `PsxInterruptController` reads `psx::USER_IRQ_LINES`.
- `MockController` keeps the PC set (`0xfef8`) so every M0 pin passes unchanged; the "kernel follows the controller" proof is a second mock (`ForeignLinesController`, set `0x0007` — lines the PC refuses) that delegates to `MockController`'s methods. With it, `subscribe(2)` succeeds where `MockController` refuses the same line, and `subscribe(3)` fails where the PC would admit it.
- The kernel's line check now reads only the stored controller set; `system::irq::is_subscribable` loses its last kernel caller in M1 and keeps its two daemon callers until M2 removes them (the plan splits it this way).
- The M2 removal of `system::irq::is_subscribable` trips the design-review `system/` stop-and-ask trigger; it is not an ABI or wire change — no syscall number, error code or event frame moves, and the plan (written against the maintainer's request and committed in this PR) states "system loses one function, irq::is_subscribable". The trigger's approval path is the plan itself.
- The two new subsystem-map paths: `arch/mips/psx/*` and `arch/riscv/riscv-generic-kernel/*`, each with `scheduling-and-interrupts.md` beside its port/shared doc, sections 1,4 (trait boundary and unsafe seams — the shape the x86-generic and riscv-generic entries already use).
- M3 (amendment, maintainer request after V): the cleanup removes only the `pcsx-redux-wram-*` files whose PID is dead, checked through `/proc/<pid>` — a concurrent live session's file is never touched, and a removal failure never fails the run (the file is a dead session's artifact either way). The plan's V evidence re-runs on the M3 head so the merge evidence belongs to the final head.

## Milestones

### M0 — pin the behaviour

No edits — M0 pins the existing behaviour on the unchanged code (head
`6214d8d0`, the plan commit).

- `cargo test -p system --lib irq::` — 4 passed, 0 failed; includes
  `reserved_lines_are_not_subscribable` (0, 1, 2, 8 refused; 3–7 and
  9–15 admitted on every port).
- `cargo test -p kernel --lib platform::interrupt -- --test-threads=1` —
  13 passed, 0 failed; includes `subscribe_configures_then_registers_then_unmasks`,
  `subscribe_refuses_reserved_and_out_of_range_lines`,
  `subscribe_before_install_registers_nothing` and
  `clear_rearms_a_subscribed_line_and_refuses_the_unsubscribed`.
- Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check`
  — **PASS**, exit=0, head `6214d8d0d831`, 212 s.
- psx build: `cargo xtask build psx` — packed
  `target/rosx-psx-boot.psexe`.
- psx suite: `ROSX_ARCH=psx ROSX_KERNEL_ELF=<abs>/target/rosx-psx/release/psx bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-psx cargo test --no-fail-fast -p tests-integration -- --test-threads=1`
  — **PASS**, exit=0, head `6214d8d0d831`, 283 s; 48 test binaries,
  191 passed, 0 failed, 6 ignored.

What it proves: the pins M1 and M2 must keep pass on the base — the
system-side PC line set, the kernel subscribe/clear discipline and the
whole psx boot-to-suite path — so any later failure is attributable to
the change under test. The psx run also settles the plan's **Unverified:**
row's negative half: the port boots and the suite is green before any
change. (Whether a user task can stop the tick by subscribing IRQ 6
stays unverified until M1's pin test exists.)

### M1 — the controller owns the set

Edits:

- `kernel/src/platform/interrupt.rs`: `InterruptController` gains
  `const USER_LINES: u16`; a new `USER_LINE_SET` cell (initial 0) is
  stored by `install::<C>()`; `subscribe` and `clear` refuse every line
  outside the set — including every line before a controller is
  installed, since the initial set admits none. The `is_subscribable`
  calls are gone from the kernel. Tests: `MockController` carries the PC
  set `0xfef8` (the M0 pins pass unchanged); `ForeignLinesController`
  (set `0x0007`, delegating to `MockController`) with
  `subscribe_follows_the_installed_controller_set` proves the kernel
  follows the installed controller — it admits 2 where the PC set
  refuses, and refuses 3 where the PC set would admit; plus
  `clear_before_install_is_invalid`.
- `arch/x86/x86-generic/src/lib.rs`: `PC_USER_IRQ_LINES = 0xfef8` and
  `the_pc_set_keeps_the_reserved_lines_and_admits_the_rest` (0, 1, 2, 8
  refused; 3–7 and 9–15 offered).
- `PicController` and `LocalApic` (`x86_64-generic`), `Pic8259`
  (`x86_32`): `USER_LINES = x86_generic::PC_USER_IRQ_LINES`.
  `x86_64-generic` gains the `x86-generic` dependency; the arrow is
  recorded in `xtask/arch-rules.txt`.
- `arch/riscv/riscv-generic-kernel`: `TIMER_IRQ` moves from `trap.rs`
  to `virt.rs` (re-exported from `trap.rs`, so `timer.rs` is
  unchanged); `PlicController::USER_LINES = !(1u16 << TIMER_IRQ)` —
  every line but the timer's 0, which newly admits 1, 2 and 8 as the
  plan's table states. The move is what lets the controller (built on
  the host) name the fact; `trap` is riscv-gated.
- `arch/mips/psx`: `USER_IRQ_LINES = 0x07bf` in the lib — the wired
  lines 0–10 minus the tick's 6 — with
  `the_wired_set_offers_the_cd_rom_line_and_refuses_the_tick` (2
  offered, 6 and 11–15 refused); `PsxInterruptController` reads it.

Gate:

- Unit pins: `cargo test -p kernel --lib platform::interrupt -- --test-threads=1`
  — 15 passed (13 M0 pins + 2 new); `cargo test -p x86-generic -p psx
  -p riscv-generic-kernel --lib -- --test-threads=1` — 20, 21 and 6
  passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check`
  — **PASS**, exit=0, head `fc1c39f35454` + dirty tree (the change
  under test), 46 s; the pre-commit hook re-ran the gate on the
  committed tree.
- `docs-for.sh` on the working diff: checklist §1 (the new crate arrow
  points down, the plan records it), §4 (no new `unsafe`), §7 (no
  measurement changes); no stop-and-ask trigger fires — the
  `Cargo.toml`/`arch-rules.txt` changes are the internal arrow the plan
  specifies, not a third-party dependency.

What it proves: the line set is now a per-port fact the kernel
enforces, the PC behaviour is bit-identical (`0xfef8` = today's
`is_subscribable`), riscv admits its own lines, and psx offers the
CD-ROM line 2 while refusing its tick line 6 — the tick-stopping hole
the plan marked **Unverified:** is now pinned closed at the kernel
edge.

### M2 — `system` keeps the contract only

Edits:

- `system/src/irq.rs`: `is_subscribable` and its test
  `reserved_lines_are_not_subscribable` removed — `system` keeps
  `MAX_IRQ`, `SOURCE_NAMES` and the event frame only. The remaining
  irq tests pass (3 passed, 0 failed).
- `apps/uartd/src/main.rs` and `apps/ne2kd/src/main.rs`: the
  `is_subscribable` pre-check is gone; both take the source name with
  `SOURCE_NAMES.get(irq as usize)`, so an out-of-range line prints and
  returns instead of panicking, and a refused line is the kernel's
  answer at `irq_subscribe` ("subscribe refused"), not the daemon's.
- `docs/architecture/scheduling-and-interrupts.md`: one new invariant —
  each `InterruptController` declares `USER_LINES`, `install` stores
  the set, `subscribe`/`clear` refuse lines outside it and every line
  before install; `system::irq` names no port's line policy.
- `docs/architecture/psx.md`: a new invariant — the user-visible set is
  `psx::USER_IRQ_LINES`, the wired lines 0–10 minus the tick's 6 — and
  the "SIO1 has no subscribable interrupt" claim replaced by the
  present fact: the port delivers no SIO1 interrupt, and moving
  `sio1d` to IRQ 8 is out of scope (the plan's Out of scope list).
- `docs/architecture/input.md`: the same claim reworded for `sio1d`.
- `.claude/skills/design-review/references/subsystem-map.tsv`: the two
  new paths `arch/mips/psx/*` and `arch/riscv/riscv-generic-kernel/*`
  (the M1 diff's files with no map entry).

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check`
  — **PASS**, exit=0, head `fa49bfc816e7` + dirty tree (the change
  under test), 78 s; the pre-commit hook re-ran the gate on the
  committed tree. The gate builds every app, so the two daemons'
  new code compiles for all user targets.

What it proves: the kernel is the single authority on lines — no
user-space code judges them any more — and the docs claim what the
code does: the contract in `system`, the per-port sets the controllers
declare, and the psx SIO1 claim restated as a port fact instead of a
system fact.

### M3 — the runner clears the stale working-RAM files (amendment, 2026-12-29)

Added at the maintainer's request after V: the leak that broke V's
first psx attempts is a recurring host trap, so the runner fixes it.

Edits:

- `arch/mips/psx-runner/src/lib.rs`: `prepare` now calls
  `remove_stale_wram_files` before anything else — it runs on every
  session path (the harness calls `prepare` per session,
  `tests-integration/src/qemu.rs`; `xtask run` calls it too). The
  selection is `stale_wram_files(dir, pid_alive)`: it keeps only
  `pcsx-redux-wram-<numeric>` entries whose PID is dead (`/proc/<pid>`
  absent via `pid_is_running`), so a concurrent live session's file is
  never touched, and non-wram or non-numeric entries are left alone.
  Removal is best-effort (`let _ = remove_file`): a failure must not
  fail the run, and the file is a dead session's artifact either way.
- Tests: `the_stale_wram_selection_takes_only_the_files_of_dead_pids`
  (fake dir, fake oracle — the dead-PID file is selected, the live one,
  the non-numeric and the memcard files are not),
  `the_stale_wram_selection_of_a_missing_directory_is_empty`,
  `the_liveness_oracle_answers_from_proc`.
- `docs/architecture/psx.md`: the Platform treaty paragraph gains the
  cleanup line.
- `docs/todo/psx-emulator-leaks-wram-shm-file.md` deleted in this
  commit — the fix completes the work the todo tracks (AGENTS rule);
  the diagnosis stays in this log's V section.

Gate:

- `cargo test -p psx-runner -- --test-threads=1` — 12 passed (9
  existing + 3 new), 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check`
  — **PASS**, exit=0, head `21f612a9934f` + dirty tree (the change
  under test), 46 s; the pre-commit hook re-ran the gate on the
  committed tree.
- psx suite and the re-run of `cargo xtask verify` on the M3 head:
  recorded in the V section below.

What it proves: the next psx run cannot inherit a full tmpfs from the
last one — the files of dead sessions are removed before the first
session of every run, and the selection logic is pinned by unit tests
against a fake directory and oracle.

## V — merge evidence

Verdicts from the `xtask-verify` verdict files (`target/suite-logs/`),
all on head `e6d80727651d` (the M2 commit):

PASS v-verify exit=0 head=e6d80727651d seconds=1796
PASS v-psx-2 exit=0 head=e6d80727651d seconds=256

- `v-verify` — `cargo xtask verify` — **PASS**, exit=0, 1796 s:
  gate, build, integration on every arch and boot-test. 900 test
  result lines, 18024 passed / 0 failed / 36 ignored; boot-test 26
  checkpoints, 0 failures. The riscv32 firmware the plan's evidence
  base lacked on the trial host is present here
  (`/usr/share/qemu/opensbi-riscv32-generic-fw_dynamic.bin`), so every
  arch ran.
- `v-psx` — the psx suite, first attempt — **FAIL**, exit=101, 1306 s:
  180 passed / 11 failed / 6 ignored. Every failure is a boot-wait
  timeout with an empty captured output tail. Not a code regression —
  see the diagnosis below.
- `v-psx-rerun` — the 9 failed targets, second attempt — **FAIL**,
  exit=101, 61 s: the first target (`ipc_vfs`) failed identically; the
  run stopped there (no `--no-fail-fast`).
- `v-psx-2` — the full psx suite after the host fix — **PASS**,
  exit=0, 256 s: 48 test binaries, 191 passed / 0 failed / 6 ignored —
  identical to the M0 baseline on the unchanged code.

Diagnosis of `v-psx` (evidence: strace of the emulator,
`/dev/shm` listing, `target/suite-logs/v-psx*.log`): the pinned
PCSX-Redux maps the PSX working RAM as `/dev/shm/pcsx-redux-wram-<pid>`
(8 MiB, `MAP_SHARED` tmpfs). A full tmpfs makes the new session's `mmap`
succeed and the first touch raise `SIGBUS` (`BUS_ADRERR`) — the strace
shows it on the mapping itself. The host's 3.6 GiB tmpfs held 383
leaked wram files (2.9 GiB) accumulated over four days of psx runs;
graceful sessions unlink, killed ones (test end, timeouts) leak, and
the accumulation crossed the capacity between the M0 run and `v-psx`.
Deleting the stale files (all owned by the work user, all dead PIDs)
cleared it: `v-psx-2` passes 191/191 with the same kernel ELF. The
workaround and the candidate runner-side fix were recorded in
`docs/todo/psx-emulator-leaks-wram-shm-file.md`; M3 implements the fix
and deletes the todo in the same commit.

The commits after `e6d80727` carry the docs-only records of this
section; no code or gate input changed after the verdicts above.
(The runner fix in M3 does change code, so the evidence re-runs below
belong to `e4a9bebf`, the M3 head — the final head.)

### Re-run on the M3 head `e4a9bebf`

PASS v-verify-3 exit=0 head=e4a9bebf0137 seconds=1601
PASS v-psx-3 exit=0 head=e4a9bebf0137 seconds=256

- `v-verify-2` — first re-run attempt — **FAIL**, exit=101, 1711 s:
  one failure, the riscv64 suite's `ipc_bulk`
  (`bulk_data_transfer_echo_and_limits_roundtrip`), 480.70 s for the
  target, timing out after 180 s waiting for `BULK Done` with an empty
  output tail. The same case passed on x86_64, x86_64-mmu and x86_32
  inside the same run. This is the catalogued riscv input-stall family
  (`docs/todo/riscv-input-stall-flake.md`, sighting twenty-three,
  recorded with this entry): the same case as the fifth sighting. The
  failed-target rerun on the same head —
  `v-verify-2-rerun-ipc_bulk` — **PASS**, exit=0, the case green in
  0.77 s (x86_64 runs of the case take 2.1–2.3 s, so the rerun is a
  real session). The chain stopped at the failure, so psx did not run
  on that attempt.
- `v-verify-3` — the full `cargo xtask verify` — **PASS**, exit=0,
  1601 s: 900 test result lines, 18042 passed / 0 failed / 36
  ignored; boot-test 26 checkpoints, 0 failures; every arch ran.
- `v-psx-3` — the full psx suite — **PASS**, exit=0, 256 s: 48 test
  binaries, 191 passed / 0 failed / 6 ignored — identical to the M0
  baseline. The run was marked DIRTY-TREE: the only uncommitted change
  was the sighting record in
  `docs/todo/riscv-input-stall-flake.md`, a docs file the suite does
  not read; the commit that lands it changes nothing the verdicts
  above observe.

The merge evidence therefore belongs to `e4a9bebf` for both suites:
`v-verify-3` and `v-psx-3`, both PASS. M3's own runner cleanup is
pinned by its unit tests (M3 entry) and exercised on every psx session
of `v-psx-3`.

## Review round one (2026-12-29, head `348b57c3`)

One review (`rghisi`, COMMENTED) with two body findings and four
inline findings; all applied in four fix commits (`c2769e20` to
`3cbb2497`, re-split in round two) and recorded in the records commit
(`2edcab96`).

Findings and dispositions:

1. **Body — CI line.** The `Not verified` section said CI at the head
   was unobserved. CI passed at `348b57c3` (all builds, unit and
   integration jobs). Fixed in the PR body.
2. **Body — sighting attribution.** The body said sighting
   twenty-three was recorded in the M3-head commit; it is recorded in
   `06745f40`. Fixed in the PR body.
3. **Required — no test pins the riscv line set.** Added
   `the_plic_set_refuses_the_timer_and_admits_the_wired_lines` to
   `arch/riscv/riscv-generic-kernel/src/interrupt_controller.rs`:
   `PlicController::USER_LINES` refuses `TIMER_IRQ` and admits 1, 2
   and 8. The crate's host tests run it (7 passed).
4. **Note — the psx set repeats the tick line number.** `TICK_IRQ`
   moved from `virt.rs` (bin-only) to the psx lib;
   `USER_IRQ_LINES` is now derived —
   `WIRED_IRQ_LINES & !(1u16 << TICK_IRQ)` — so a change to `TICK_IRQ`
   moves the refused set with it, as the riscv controller does with
   `TIMER_IRQ`. `virt.rs` re-exports the lib's constant, so
   `interrupts.rs` is unchanged. The pin test now asserts the tick
   line is wired (else refusing it is vacuous) and refuses
   `1 << TICK_IRQ` instead of the literal bit 6. The derived value is
   `0x07bf`, bit-identical to before.
5. **Note — a refused line leaves the `irq/<n>` name bound.** The
   daemons bind the `EventSource` name before `irq_subscribe`, and
   `EventSource` has no `Drop`; a refusal leaves the binding until the
   daemon ends. Recorded in
   `docs/todo/refused-irq-name-stays-bound.md`. Round two corrected
   the todo's reason for the order: bind-first is a requirement, not a
   removed pre-check — `subscribe` unmasks with `auto_unmask = false`,
   dispatch masks again on every interrupt, `deliver_to_service` drops
   the event when no task holds the name, and `irq_clear` (the only
   re-arm) runs only after the driver receives an event; unmasking
   before binding would drop the first event and leave the line masked.
   See the review round two section.
6. **Note — nothing ties `WRAM_PREFIX` to the emulator's file name.**
   The `Updating the emulator pin` steps in `docs/architecture/psx.md`
   now require verifying the new emulator still names its working-RAM
   file `pcsx-redux-wram-<pid>` under `/dev/shm`, with the
   `WRAM_PREFIX` update as the follow-through.

Verdicts:

- `cargo test -p riscv-generic-kernel -p psx --lib -- --test-threads=1`
  — 7 and 20 passed, 0 failed (the new riscv pin and the reworked psx
  pin among them).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet r1-check cargo xtask check`
  — **PASS**, exit=0, head `348b57c3b238` + dirty tree (the change
  under test), 39 s; the pre-commit hook re-runs the gate on the
  committed tree.
- `cargo xtask build psx` + the psx suite on the same tree —
  `r1-psx` **PASS**, exit=0, head `348b57c3b238` + dirty tree, 256 s:
  48 test binaries, 191 passed / 0 failed / 6 ignored — identical to
  the M0 baseline and `v-psx-3`. The `abicalls` linker warning in the
  kernel build is the pre-existing, recorded one
  (`plans/mips-psx-port-impl.md`, M3 note), present in the gate log
  too; not from this round.

## Review round two (2026-12-29, head `6c2f0263`)

One review (`rghisi`, COMMENTED) with one required inline finding and
two body notes; all applied.

Findings and dispositions:

1. **Required — the todo gives a wrong reason for the bind order.**
   `docs/todo/refused-irq-name-stays-bound.md` offered
   bind-after-subscribe as an option and implied bind-first was a
   leftover of the removed pre-check. Both are wrong: subscribe before
   bind adds no pre-check (the kernel still judges the line), and it
   would stop the driver — `subscribe` unmasks with `auto_unmask =
   false`, dispatch masks again on every interrupt,
   `deliver_to_service` drops the event when no task holds the name
   (`kernel/src/ipc/ipc_manager.rs`), and `irq_clear` (the only re-arm)
   runs only after the driver receives an event, so an unmasked-before-
   bound line drops its first event and stays masked. The todo now
   states that reason and drops the re-order option; item 5 of round
   one above and the PR body's `Out of scope` carried the same wrong
   claim and are corrected too.
2. **Note — the body lists results that did run under `Not verified`.**
   The `r1-check`, `r1-psx` and unit-pin lines sat under `Not
   verified`; they moved to `Verification`.
3. **Note — `6c2f0263` holds all the fixes in one commit.** Checklist
   §8 asks for one fix per commit, each gate-green, each naming its
   review comment. The branch was rewound to `348b57c3` and the tree
   re-committed as four fix commits (`c2769e20`, `7b974470`,
   `12b2a6e4`, `3cbb2497`) and one records commit (`2edcab96`); the
   pre-commit hook ran `cargo xtask check` on each. `6c2f0263` itself
   is gone from the branch; the verdicts it carried (`r1-check`,
   `r1-psx`, the unit pins) ran on this same tree and stand.

## Review round three (2026-12-29, head `2edcab96`)

No required findings. One note (inline, this file): the log said the
rewritten branch held "five single-fix commits"; it holds four fix
commits (`c2769e20` to `3cbb2497`) and one records commit
(`2edcab96`), and round one's section still spoke of "the review-round
commit" in the singular. Both lines now say four fix commits and one
records commit. Docs-only; the pre-commit hook ran the gate.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
V | psx suite failed twice with empty session output before the cause was found: the pinned emulator leaks one 8 MiB /dev/shm wram file per session and the host tmpfs was full (SIGBUS BUS_ADRERR on first touch); deleting the stale files cleared it | ENV-TRAP | two failed runs plus a strace diagnosis, about 35 min
