# CLI help

## Invariants

- Every app in `system::boot_disk::APP_DIRECTORIES` answers `help`; an app with subcommands also answers `help <subcommand>`. The runtime sweep proves it per platform: every app in `APP_DIRECTORIES` on a disk root, every app in `RISCV64_APPS` on riscv64. Only `help`, spelled exactly so, is recognised: no `--help`, no `-h`. The `check-help` gate stage fails an app whose `src/main.rs` carries no `usrlib::help::` call and no `Spec`.
- The help check is the first thing `main` handles: before `connect()`, before `ipc_bind`, before any port or device access. `/srv/ipd help` starts no second daemon and works with the service down.
- A required-argument app prints its help and exits 0 when called bare. A command with a meaningful default keeps it: `ip` shows status, `attach` lists devices, `ata` shows drive 0, `ne2k` shows the MAC, `pci` lists bus 0, `bench` and `stress` run their sweeps, `fsbench` runs all phases, `threads` runs the safe scenarios, `ted` opens an empty buffer. Daemons run when called bare.
- `help` is a reserved first argument of the file tools (`cp`, `rm`, `mkdir`, `rmdir`, `mount`, `format`, `ted`, `cat`, `wc`): a file named `help` must be named `./help` or by an absolute path (`docs/decisions/help-is-a-reserved-first-argument.md`).
- Every usage and unknown-subcommand error goes through `usrlib::help::usage_error`, whose first line keeps the `usage: <app> ...` shape. The exceptions carry their own dynamic list: `bench` and `stress` keep `Unknown benchmark/test: x (available: ...)` and `tcp` keeps `tcp::USAGE`, which its lib test pins.

## Detail

`usrlib::help` holds the one description type: `Spec { name, summary, usage, commands, examples }` and `Command { name, usage, summary }`. A spec is a `const` in the app. The functions are pure over `alloc::string::String` and host-tested by `cargo test -p usrlib`; output goes through `println!`, so there is no new syscall and no `unsafe`.

- `wants_help(args) -> Option<Topic>`: `args[1] == "help"` selects the overview, `args[2]` a named topic.
- `render(&Spec, Topic) -> String`: the overview (summary, usage lines, commands, examples) or one command's detail; an unknown topic renders `unknown help topic: x` preceded, then the overview.
- `render_with(&Spec, Topic, commands)`: the same with a runtime command list. `bench` and `stress` build theirs from the tables the runs use (`scenario_commands()`), so the help list cannot drift from the real scenario set.
- `usage_error(&Spec) -> String`: the `usage:` lines and `try: <app> help`.

The gate is `xtask/src/check_help.rs`, wired into `cargo xtask check` after `check-skills`; the integration case `every_app_answers_help_and_a_daemon_help_starts_no_second_daemon` in `tests-integration/tests/boot_and_exit_status.rs` runs `<app> help` for every app of the platform's roster — the directory table on a disk root, `RISCV64_APPS` on riscv64 — in a real boot and compares the `/srv` daemon PIDs across the sweep.

The cost is bytes: every help string grows that app's ELF and the ROM. M0 of `plans/cli-help-impl.md` records the per-app sizes before the change; V records the delta.
