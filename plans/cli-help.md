# CLI help — every app explains itself

> **Status:** planned (2026-12-19). Written against `main@63ca205`. Nothing in this plan is built yet.
> **Origin:** the maintainer wants the system usable without prior knowledge or a manual: every app, `/srv` daemons included, answers `help`, and `AGENTS.md` and the docs say so as a rule.
> **Evidence base:** `system/src/boot_disk.rs` (`APP_DIRECTORIES`), `apps/*/src/main.rs` argument handling, `usrlib/src/runtime.rs`, `xtask/src/check_skills.rs`, `docs/architecture/shell.md`, `tests-integration/tests/boot_and_exit_status.rs`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/shell.md` first.

## Goal

A. Every app in `APP_DIRECTORIES` answers `<app> help`. An app with subcommands also answers `<app> help <subcommand>`.
B. An app whose zero-argument call has no meaningful behaviour prints its help when called with no arguments (`cp`, `rm`, `mkdir`, `rmdir`, `mount`, `format`, `tcp`).
C. One shared description type in `usrlib` renders help and every usage error, and a gate fails when an app lacks it.
D. `AGENTS.md` and the docs state the rule: every CLI app with more than one argument or option, and every daemon, answers `help`; the system must be usable without a manual.

Does not change: ABI, `system/`, `protocol/*`, `unsafe` counts, the 486 floor, the shell's five built-ins. Only `help`, spelled exactly so, is recognised: no `--help` or `-h`.

## Today

- 45 apps in `system/src/boot_disk.rs`; about 20 read `usrlib::args()` ad hoc. **Unverified:** the count of apps that read arguments. `grep -l "usrlib::args" apps/*/src/*.rs | wc -l` settles it at M0.
- Usage text appears only on error and in many shapes: `arp usage: …`, `usage: ata read …`, `tcp::USAGE` in `apps/tcp/src/lib.rs`, `Unknown test: … (available: …)` in `apps/stress`. `ip`, `ata`, `ne2k` print only `unknown subcommand: x`.
- Daemons in `/srv` take no arguments and bind their IPC name at once. `/srv` is off the shell search path, so they run by full path only.
- Integration test `malformed_exit_request_reports_usage_and_the_shell_survives` expects the line `usage: exiter [code|panic]` and exit code 2.
- `usrlib` has host unit tests (`cargo test -p usrlib`). **Unverified:** that `usrlib` can host a pure formatting module with no syscalls; `cargo test -p usrlib` at M0 settles it.

## Design

**Spec type.** `usrlib::help` holds `Spec { name, summary, usage: &[&str], commands: &[Command], examples: &[&str] }` and `Command { name, usage, summary }`. A spec is a `const` in the app. Pure functions, host-testable:
- `help::wants_help(args) -> Option<Topic>`: `args[1] == "help"` gives the overview, `args[2]` the topic.
- `help::render(&Spec, Topic) -> String`: an unknown topic renders the overview preceded by `unknown help topic: x`.
- `help::usage_error(&Spec) -> String`: the `usage:` line(s) and `try: <app> help`.

Output goes through `println!`, so no new syscall and no `unsafe`.

**Order in `main`.** `help` is the first thing `main` handles: before `connect()`, before `ipc_bind`, before any port or device access. So `/srv/ipd help` starts no second daemon and works with the service down. This follows "the kernel is the single authority": the check is argument-only and holds no kernel state.

**Zero-argument rule.** Required-argument commands print help and exit 0 when called bare. A command with a meaningful default keeps it (`ip` shows status, `attach` lists devices, `ps`, `mem`, `ata`, `bench` runs its sweep, `ted` opens an empty buffer). Daemons run when called bare.

**Reserved word.** A file named `help` cannot be the first argument of `cp`, `rm`, `mkdir`, `rmdir`, `mount`, `format` or `ted`; write `./help` or an absolute path. Recorded as an accepted decision in `docs/decisions/help-is-a-reserved-first-argument.md`.

**Usage errors.** Every existing usage or unknown-subcommand message becomes `help::usage_error`. The first line keeps the `usage: <app> …` shape so the exiter test passes unchanged; exit codes do not change.

**Content by class.**
- Subcommand tools (`ip`, `ata`, `arp`, `ne2k`, `pci`, `attach`): one `Command` per subcommand, with arguments and units; `help <sub>` gives the detail and an example.
- File tools (`cp`, `rm`, `mkdir`, `rmdir`, `mount`, `format`, `ted`): arguments, root-relative paths, and a warning where the tool is destructive (`format`, `rm`).
- Test and bench tools (`bench`, `fsbench`, `stress`, `threads`, `exiter`, `ping`, `pi`, `bulk`, `waitset`, `leaky`, `spinner`, `tcp`): scenario names, flags (`--tsc`, `burst`), the existing `list` mode.
- Daemons (`init`, `vfsd`, `blockd`, `atad`, `ipd`, `tcpd`, `ne2kd`, `pcid`, `inputd`, `ps2d`, `randomd`, `echo`, `pong`): the role, the IPC service name it binds, the client tool that talks to it, "started by init; do not run by hand".
- Zero-argument apps (`mem`, `ps`, `vfs`, `snake`, `tetris`, `conway`, `shell`): what it does, keys, "takes no arguments".

**Gate.** `xtask/src/check_help.rs`, wired into `cargo xtask check` after `check-skills`: every name in `APP_DIRECTORIES` has `apps/<name>/src/main.rs` that calls `usrlib::help::` and defines a `Spec`. The failure message names the rule and the app. **Unverified:** the exact set of source files per app (`main.rs` versus `lib.rs`, as in `tcp`); `ls apps/*/src` settles it at M0.

**Size.** Help strings grow every ELF and the ROM. M0 records ELF and ROM bytes; V records the delta. A growth that crosses a ROM or boot-disk limit is a stop-and-ask. **Unverified:** whether any limit is near; `docs/app-elf-size-investigation.md` and the `cargo xtask build` output settle it.

## Milestones

### M0 — pin the behaviour
Record per-app ELF and ROM sizes in the impl file. Settle every **Unverified:** claim above. Confirm `cargo test -p usrlib` passes and the exiter integration case passes on both arches.
Gate: `cargo xtask check` green; the impl file holds the size table.

### M1 — the helper and its first callers
Add `usrlib/src/help.rs` with unit tests (overview, topic, unknown topic, usage error, zero-argument decision). Convert `exiter` and `cp` in the same commit so the helper has callers; add the missing `exiter` unit coverage by keeping its line byte-identical.
Gate: `cargo test -p usrlib`; `cargo xtask check` green; exiter integration case unchanged.

### M2 — subcommand tools
Convert `ip`, `ata`, `arp`, `ne2k`, `pci`, `attach`, with `help <sub>`. Replace each `unknown subcommand` line with `usage_error`.
Gate: `cargo xtask check`.

### M3 — file tools
Convert `rm`, `mkdir`, `rmdir`, `mount`, `format`, `ted`, `tcp` (keep `tcp::USAGE` as the spec's usage line so the lib's parser tests stay valid), with the zero-argument rule.
Gate: `cargo xtask check`; `cargo test -p tcp` if the crate has unit tests.

### M4 — test, bench and stress tools
Convert `bench`, `fsbench`, `stress`, `threads`, `ping`, `pi`, `bulk`, `waitset`, `leaky`, `spinner`. Scenario lists come from the existing `available_names()` so help cannot drift from the real set.
Gate: `cargo xtask check`.

### M5 — daemons and zero-argument apps
Convert the 13 daemons and `mem`, `ps`, `vfs`, `snake`, `tetris`, `conway`, `shell`. `help` returns before any bind or connect.
Gate: `cargo xtask check`.

### M6 — gate and integration case
Add `check_help.rs`, its unit tests (a fixture app without help fails, one with it passes) and the stage in `xtask/src/main.rs`. Add an integration case that runs `<path> help` for every app in `APP_DIRECTORIES`, expects its `usage:` line and the prompt, and for each `/srv` daemon expects no new service in `ps`. Pick the existing integration file that boots the shell; read the `qemu-integration-debugging` skill first.
Gate: `cargo xtask check`; `cargo xtask test` through the `xtask-verify` skill, both arches.

### M7 — docs
- `AGENTS.md`: one Invariants index line and one Code style bullet: every CLI app with more than one argument or option, and every daemon, answers `help`; the system must be usable without a manual.
- New `docs/architecture/cli-help.md`: invariants first, then the spec type, ordering, zero-argument rule and reserved word.
- `docs/architecture/shell.md`: one line pointing at it. `docs/architecture/design-review-checklist.md`: item "a new app ships its help spec".
- `docs/decisions/help-is-a-reserved-first-argument.md` with `status: accepted`.
- **Unverified:** that `check-skills` and `docs-for.sh` need no change for a new architecture doc; `cargo xtask check` settles it.
Gate: `cargo xtask check` green.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head. Impl file records the size delta against M0.

## Out of scope

- A shell `help` built-in: `ls` already lists commands (maintainer decision).
- `--help` and `-h` aliases (maintainer decision).
- Per-option help for `bench` and `stress` beyond the existing scenario lists.
- Localisation, paging of long help text, and tab completion.
