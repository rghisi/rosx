# psx CD-ROM root — implementation evidence log

Parent document: `plans/psx-cdrom-root.md`. Base: `main@c16b3bc`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Before M0, on the maintainer's request: the reserved IRQ lines moved from `system::irq::is_subscribable` to `InterruptController::USER_LINES`. x86 keeps the same set (`x86_generic::irq::PC_USER_IRQ_LINES`; `x86_64-generic` gains the `x86-generic` arrow in `xtask/arch-rules.txt`). riscv keeps only the timer line, so lines 1, 2 and 8 become subscribable there. psx keeps only the tick (line 6), which the shared list had offered to user space. `uartd` and `ne2kd` no longer pre-judge a line. `cdd` therefore uses IRQ 2 instead of polling.

## Milestones

### M0 — pin the behaviour

Edits, then the gate: the exact command, the result and what it proves.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
