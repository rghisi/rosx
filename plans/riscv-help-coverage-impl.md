# CLI help on riscv64 — implementation evidence log

Parent document: `plans/riscv-help-coverage.md`. Base: `main@32f3a7f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The branch was rebased onto `origin/main` (`1f6812f`) before any milestone: the plan's precondition — PR #232 merged — became true after the plan commit was written, and every plan target (`apps/uartd`, `apps/mmio`, `RISCV64_APPS`) exists only on that merged port. The rebase kept the single plan commit (`ebd0d85`); the PR branch was pushed with `--force-with-lease`.
- `docs-for.sh` flags the `system/` path with the ABI/wire approval trigger. Checked against the real change: M0 adds a `pub const` name list to `system::boot_disk` — no ABI, no wire, no layout change, matching the plan's "What does not change". The approval the plan itself carries covers it.

## Milestones

### M0 — pin the roster at its new home

Edits:

- `system/src/boot_disk.rs`: `RISCV64_APPS: [&str; 32]` added beside `APP_DIRECTORIES`, byte-identical content moved from `xtask/src/arch.rs`; three unit tests in the module's existing model — 32 entries with unique names, every name resolves through `directory_of`, `uartd` and `mmio` present.
- `xtask/src/arch.rs`: local const deleted; `spec_of` reads `system::boot_disk::RISCV64_APPS` (xtask already depends on `system`, and three of its modules already use `system::boot_disk`).
- `docs/architecture/boot-media-and-harness.md`: the per-arch roster sentence names each const's real home (`BOOTSTRAP_APPS` in `xtask/src/arch.rs`, `RISCV64_APPS` in `system::boot_disk` beside `APP_DIRECTORIES`) — the old text named only `xtask/src/arch.rs`, which the move makes false.

Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → PASS, exit=0, head `ebd0d85` (tree carried the uncommitted milestone edits, as a pre-commit gate must), 55 s; log `target/suite-logs/m0-check.log`. The three new tests ran and passed: `boot_disk::tests::riscv64_roster_carries_thirty_two_unique_apps`, `boot_disk::tests::riscv64_roster_resolves_every_name_in_the_directory_table`, `boot_disk::tests::riscv64_roster_carries_uartd_and_mmio`. What it proves: the move is pure — the same 32 names now live in `system` and every one still resolves in the directory table, while `check` green carries the x86 unit surfaces and the check-arch dependency arrows, so neither the ROM build path nor the x86 sweep changed behaviour.

The first run of the gate failed E0277 in the new uniqueness test (`&str` compared with `str` inside the filter closure); fixed by comparing `&str` with `&str` and rerunning green. No size or behaviour claim changes: an unreferenced const emits no bytes, and no target's codegen changes.

Commit: `59044b5`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | first gate run (m0-check) failed E0277 in the new boot_disk uniqueness test: &str compared with str inside the filter closure; the compiler caught it first-run, fixed and rerun green | TASK | one extra gate run, ~2 min
takeover | resume.sh checked out a branch whose base (32f3a7f) predates the plan precondition (#232 merged as ca6f913), so the plan targets were not in the tree; rebased onto origin/main and force-pushed before M0 | TASK | one rebase, ~2 min
