# CLI help on riscv64 — the platform roster answers help, and uartd's summary matches the driver-daemon pattern

> **Status:** planned (2026-12-20). Written against `main@32f3a7f`. Nothing in this plan is built yet.
> **Amendment (2026-12-21, maintainer request):** goal D and milestone M3 added before the PR closes — `init`'s help must print every primitive its config grammar accepts, each with a behavior description and an example.
> **Precondition:** PR #232 (the riscv64 port) must be merged first. Every target of this plan — `apps/uartd`, `apps/mmio`, the riscv platform, `RISCV64_APPS` — exists only on that branch. Verify with `git log origin/main --oneline -1 -- apps/uartd` printing a commit before starting.
> **Origin:** the audit of PR #232's new apps against the CLI-help convention landed by PR #235. Two findings: (P1) `uartd`'s help summary deviates from the driver-daemon phrasing its peer `ps2d` uses; (P2) the all-apps help sweep guards on `disk_root()`, so on riscv64 no app's help has ever run in any test — only the static `check-help` gate covers it, and doubly so for `uartd`/`mmio`, which exist solely in the riscv path's shape.
> **Evidence base:** `docs/architecture/cli-help.md`, `docs/decisions/help-is-a-reserved-first-argument.md`, `xtask/src/check_help.rs`, `tests-integration/tests/boot_and_exit_status.rs` (`every_app_answers_help`, `requires_full_app_set`, `daemon_pids`), and on PR #232's branch: `apps/uartd/src/main.rs`, `apps/ps2d/src/main.rs`, `apps/inputd/src/main.rs`, `xtask/src/arch.rs` (`RISCV64_APPS`), `system/src/boot_disk.rs` (`APP_DIRECTORIES`), `xtask/src/rom_recipe.rs`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/cli-help.md` and `docs/architecture/riscv64-virt.md` first.

## Goal

- A. Rephrase `uartd`'s help summary to the driver-daemon pattern its topology matches (`ps2d`: "the PS/2 keyboard driver, source PS2KEYBOARD; client: inputd; started by init, do not run by hand").
- B. Move the riscv ROM roster (`RISCV64_APPS`, 32 apps) from `xtask/src/arch.rs` to `system/src/boot_disk.rs`, next to `APP_DIRECTORIES`, so the integration tests can iterate it; `xtask` reads it from the new home.
- C. Generalize the all-apps help sweep to run on riscv64: on an unpacked root it sweeps the platform roster (with the `/srv/` invocation the directory table gives), keeping the same needles and the daemon-PID invariance check.
- D. (Amendment) `init`'s help prints the whole config grammar: one command per primitive (`service`, `run`, `handoff`, `conf`, `mkdir`, `copy`) with its behavior description and argument shape, and one real shipped example line per primitive — the config file is init's only input and its help is the only manual it ships.

What does not change: no ABI or wire format in `system/` or `protocol/*` (B adds a const list beside the existing one), no new `unsafe`, no change to the 486 floor, no `--help`/`-h` alias (the cli-help decision rejects it), and `APP_DIRECTORIES` itself is untouched.

## Today

- On PR #232's branch, `xtask/src/arch.rs` holds `RISCV64_APPS: [&str; 32]` — the ROM roster — while `system/src/boot_disk.rs` holds `APP_DIRECTORIES` (47 apps with their `/bin`, `/srv` directories). `tests-integration` depends on `system` but not on `xtask`, so the tests cannot see the roster.
- The help sweep `every_app_answers_help_and_a_daemon_help_starts_no_second_daemon` in `tests-integration/tests/boot_and_exit_status.rs` iterates `APP_DIRECTORIES` and guards on `requires_full_app_set`, which returns false off `disk_root()` — so riscv64 skips the whole sweep. `uartd help`, `mmio help` and the other 30 roster apps have never been executed under test on any platform they actually ship on; only `mmio`'s bare probe runs there (`tests-integration/tests/mmio_probe.rs`).
- `apps/uartd/src/main.rs`'s spec reads `the UART input driver, service UART; started by init, do not run by hand`. `ps2d` — the same topology (binds a source, connects to `inputd`) — reads `the PS/2 keyboard driver, source PS2KEYBOARD; client: inputd; started by init, do not run by hand`. The wire constants confirm the topology: `protocol/input/src/wire.rs` has `SERVICE_NAME = "INPUTD"` (uartd connects) and `SOURCE_NAME_UART = "UART"` (uartd binds).
- Everything else about the two apps conforms: help is the first thing `main` handles (before `ipc_bind`/`MmioWindow::acquire`), neither takes arguments (zero-arg rule and `usage_error` N/A), both carry the three literals `check-help` requires, and the shared `render` emits the exact needles the sweep asserts (`<app> - <summary>`, `usage: <app>`).

**Unverified:** the ROM byte delta of the summary rephrase (a few dozen bytes expected; the `rom_release` riscv64 pin at 255650 KiB has ~150 KiB margin, so no re-pin is expected). Settled at M1 by running the `rom_release` test and reading the reported size.

## Design

- **B — the roster's home.** `system::boot_disk` already owns app-name lists and their directories ("the shared treaty holds the contract, not the mechanism" — names are numbers-and-layouts, the same class as `APP_DIRECTORIES`). The roster moves there as `RISCV64_APPS: [&str; 32]`; `xtask/src/arch.rs` re-exports or reads it (xtask already depends on `system`). Alternatives rejected: hardcoding the list in the test file (drifts from the ROM silently — the exact failure mode the x86 sweep avoids by reading `APP_DIRECTORIES`), and adding `xtask` as a `tests-integration` dependency (xtask is the tool, not a library the tests build against).
- **C — one sweep, two rosters.** The sweep picks its roster by platform: `disk_root()` → `APP_DIRECTORIES` (unchanged), riscv64 → `RISCV64_APPS` with each name resolved through `APP_DIRECTORIES` for its invocation path (`/srv/` daemons vs `/bin/` apps — `uartd` and `inputd` are the `/srv` ones on riscv). Same needles (`usage: <app>`, `<app> - `, prompt return), same `ps` daemon-PID invariance assertion. This follows the cli-help invariant "every app … answers `help`" and the harness rule that a claim names the check that pins it: after this, the riscv ROM's help claim is pinned by a riscv run, not only by a text scan. The skip message for neither-platform cases stays.
- **A — the summary.** `the UART input driver, source UART; client: inputd; started by init, do not run by hand` — mirroring `ps2d` field for field (role; source; client; lifecycle). "service" was wrong: uartd *binds* a source, it is not the service (`inputd` is).
- **D — the grammar in help (amendment).** `init`'s `SPEC` today carries `commands: &[]` and `examples: &[]`, so `init help` says nothing about the config grammar its one argument contains. Fill both from the parser (`apps/init/src/plan.rs` is the grammar's single home — the help text must match what `parse_step` accepts, argument shapes included: `conf` and `mkdir` take explicit sources only, `copy`'s source must be `rom:<name>`). The examples are real lines from shipped artifacts (the riscv64 `init.cfg`, the generated `unpack.recipe`), one per primitive. The existing `usrlib::help` contract carries this as-is — `Command { name, usage, summary }` renders the behavior description, the overview's `examples:` section carries one line per primitive, and `init help <verb>` renders that verb's description plus usage. Rejected: extending `Command` with an example slot — it would touch every app that carries commands (`ne2k`, `arp`, `ip`, `ata`, `threads`, `pci`, `bench`, `stress`) and the `cli-help.md` Detail, to serve one app whose commands are config-file lines rather than subcommands.

## Milestones

### M0 — pin the roster at its new home
Move `RISCV64_APPS` from `xtask/src/arch.rs` to `system/src/boot_disk.rs`; `xtask` reads it from `system`. Add unit tests in `system/src/boot_disk.rs` (the model is the existing `APP_DIRECTORIES` tests): 32 entries, no duplicates, every name resolves in `APP_DIRECTORIES`, and `uartd` and `mmio` are present. Pure move — no behaviour changes; the x86 sweep and the ROM build must be untouched.
Gate: `cargo xtask check` green (includes the new unit tests and the check-arch dependency arrows).

### M1 — uartd's summary matches the driver-daemon pattern
Change the one `summary:` line in `apps/uartd/src/main.rs` to `the UART input driver, source UART; client: inputd; started by init, do not run by hand`. Measure the ROM delta; expected no re-pin (margin ~150 KiB). If the `rom_release` riscv64 pin fails, record a re-pin decision entry in this file before changing the pin.
Gate: `cargo xtask check` green; `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs release kernel path> cargo test -p tests-integration --test rom_release -- --test-threads=1` passes with the pin unchanged (or the re-pin recorded).

### M2 — the help sweep runs on riscv64
Generalize `every_app_answers_help` in `tests-integration/tests/boot_and_exit_status.rs`: roster selection by platform as in Design; resolve each roster name through `APP_DIRECTORIES` for the invocation path; keep the `requires_full_app_set` skip for any future platform that has neither root shape. Update the first invariant bullet of `docs/architecture/cli-help.md` to state the rule the sweep now enforces per platform ("every app in `APP_DIRECTORIES` on a disk root; every app in `RISCV64_APPS` on riscv64").
Gate: `cargo xtask test` green on both arches — the riscv suite now executes 32 `help` invocations plus the PID check, the x86 suite the unchanged 47-app sweep.

### M3 — init's help documents the config grammar (amendment)
Test first: add `init_help_documents_the_plan_grammar` to `tests-integration/tests/boot_and_exit_status.rs` — `init help` must list all six primitives, each with a behavior description (the `  <verb> - ` command line, which the renderer emits only for a non-empty summary) and its example line verbatim. The case runs on every platform: `init` is in `APP_DIRECTORIES` and `RISCV64_APPS` alike, so every port's root carries it. It fails on the unchanged code (today's SPEC lists no commands). Then fill `SPEC` in `apps/init/src/main.rs`: six `Command` entries (name, argument shape, one-line behavior description taken from what `run_one_step` actually does) and six example lines — real shipped config lines. Add one sentence to `docs/architecture/boot-plan.md`'s Grammar paragraph noting that `init help` prints the grammar.
Gate: `cargo xtask check` green; the new case green on riscv64 and x86_64 (red first, then green — the red run is the characterization); the riscv64 `rom_release` pin holds (init's strings grow the ROM by a few hundred bytes against ~151 KiB margin).

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head; the verdict goes in the evidence log with its elapsed time and head. The amendment's code changes invalidate the pre-amendment verdicts: V runs again on the amended head.

## Out of scope

- `--help`/`-h` aliases: rejected by the cli-help decision, not deferred.
- Sweeping all 47 `APP_DIRECTORIES` apps on riscv64: the 15 non-roster apps are not on the riscv root; making them ship there is a port-scope decision, not a help decision.
- The audit's P3 (giving `mmio` a movable probe address): weighed and rejected — the hardcoded window is the diagnostic.
- No `docs/todo/` file: nothing here is noticed-but-deferred work.
