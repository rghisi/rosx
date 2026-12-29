# IRQ lines per port — implementation evidence log

Parent document: `plans/irq-lines-per-port.md`. Base: `main@c16b3bc`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
