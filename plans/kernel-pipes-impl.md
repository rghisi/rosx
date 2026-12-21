# Kernel pipes — implementation evidence log

Parent document: `plans/kernel-pipes.md`. Base: `main@ca6f913`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The plan's new integration case `a_program_prints_its_arguments_to_the_console` (drive `pi a b`, assert the `args(` line) was **not** added: `shell_forwards_command_arguments_to_elf_app` in `tests-integration/tests/shell_single_shots.rs` already drives `pi alpha beta` and asserts `args(3): ["pi", "alpha", "beta"]` from console output — the same pin on the same path M2 reroutes, in the same suite M2's gate reruns. A duplicate case would add QEMU time with no new evidence. The existing case is M0's pin and the M2 regression gate.
- Unverified 1 and 2 settled with facts narrower than the plan's wording: IPC data release is writer-only, so a server cannot release a client-written object and a reader cannot release a reply object (see the M0 entry). M1 adapts inside the approved op set, no wire change: the client releases its `WriteBulk` object after the `Wrote` reply; `kpiped` releases its own `DataBulk` objects. The M1 entry records the concrete choice.

## Milestones

### M0 — pin the behaviour

**Edits.** Three kernel unit tests pinning the Unverified 1–3 facts; no production code changed and no new integration case was added (the deviation is recorded under Decisions taken):

- `kernel/src/ipc/ipc_manager.rs` — `release_of_a_client_written_object_is_writer_only`, `a_pipeline_worth_of_connections_stays_well_under_the_arena_cap`.
- `kernel/src/ipc/data_manager.rs` — `server_reply_budget_is_refunded_when_the_writer_releases`.

**Answers to the Unverified items.**

1. *A kernel server task reads a client-written data object:* **read yes, release no.** `IpcManager::read_data` allows the server on a client-written object (`writer == conn.client_task`); the existing `client_written_object_readable_by_server_task` pins it. But `release_data` is writer-only: `IpcDataManager::release` answers `NotFound` to every caller but the writer. The new `release_of_a_client_written_object_is_writer_only` pins the whole flow: the client writes, the server reads 14 bytes, the server's release fails, the client's release succeeds, a read after release answers `NotFound`. The plan's "reads and releases it" is half wrong; the M1 consequence is recorded under Decisions taken.
2. *The per-task data budget is refunded:* **on the writer's release, or on task/connection death through `gc_task`/`gc_connection` — never on a reader's release**, because the reader cannot release (the same writer-only rule). The new `server_reply_budget_is_refunded_when_the_writer_releases` asserts `outstanding` through a kpiped-shaped flow: four 64 KiB writes fill the writer's 256 KiB budget; the reader's `copy_out` succeeds, its `release` answers `NotFound`, `outstanding` is unchanged and a fifth write answers `BudgetExceeded`; the writer's release refunds exactly 64 KiB and the next write succeeds. The plan's D2 wording "when the reader releases a reply object `kpiped` wrote" is wrong; the M1 consequence is recorded under Decisions taken.
3. *Limits on live connections and bindings:* `ARENA_MAX_SLOTS = 1024` (`kernel/src/collections/arena.rs:12`) caps every arena — bindings, connections, mailboxes, data objects and tasks. The service registry is a per-name `BTreeMap`; a mailbox congests at 32 queued messages (the existing `send_congested_at_32_and_recovers_after_receive`). A pipeline needs at most `2×(N−1)` app connections plus the shell's one; even the `MAX_PIPES = 16` worst case (33 connections) sits far under 1024. The new `a_pipeline_worth_of_connections_stays_well_under_the_arena_cap` opens 7 + 33 connections on one binding, all succeed.
4. *The riscv64 harness runs the shell suites:* **yes.** All four suites (`shell_single_shots`, `shell_background`, `ctrl_c`, `kstats_mem`) ran and passed under `ROSX_ARCH=riscv64` (verdict `m0-riscv64-all` below); M5's pipes suite runs there too. Harness facts settled on the way: the riscv64 console is UART-stdio with direct key delivery plus a monitor socket for `quit`; sessions are fast (all four suites in 8 s); the `pi` case waits only for the `args(...)` line, not the 20000-digit computation, so millisecond case bodies are real, not stubs; keys sent before the prompt appears are dropped (a manual probe lost the `p` of `ps` and got `Unknown command: i`) — the harness always waits for the prompt first, so it is unaffected.
5. *`/bin/shell` is larger than 4096 bytes on every arch:* **yes.** The built user ELFs that ship as `/bin/shell`: 76064 B (x86_64), 71504 B (x86_32), 119688 B (riscv64) — each far over one 4096-byte ring, so the M5 backpressure case has its file on every arch.
6. *How the bench windows are registered:* `apps/bench/src/main.rs` holds `const BENCHMARKS: &[Benchmark]`, each entry `{ name, run: fn(), in_default_sweep: bool }`; `run_benchmark` spawns the `run` fn and waits on its completion future. Each scenario drives `windows::run_phase(phase, detail, operation)` (`apps/bench/src/windows.rs`): it calibrates iterations into an 800/1200 ms window (a 100/150 ms TSC window on x86_64 under icount), warms up, runs three measured reps and prints `bench.<phase> <detail> rep=...` lines plus a `bench.<phase>.best` line. M5 adds one `Benchmark` entry in the same shape.

**Characterisation and gate.** All runs on head `32b0038` (the plan commit). The M0 diff is `#[cfg(test)]` code plus this log, so the kernel and test binaries the suites ran on are identical to what the commit produces; `tests-integration` does not compile the kernel crate.

- `m0-x86_64-baseline` — `PASS exit=0 head=32b003855ec9 seconds=28`, clean tree. Command: `env ROSX_KERNEL_ELF=<abs target/rosx/release/rosx> cargo test -p tests-integration --test shell_single_shots --test shell_background --test ctrl_c --test kstats_mem -- --test-threads=1`. Every test ran (1 + 2 + 1 + 1) and passed: the console, background-job and `^C` behaviour is pinned before any change. The `Command::parse` unit tests (11 in `apps/shell/src/command.rs`) pass under the gate below.
- `m0-x86_32-baseline` — `PASS exit=0 head=32b003855ec9 seconds=24 DIRTY-TREE`. Same command with `ROSX_ARCH=x86_32` and the x86_32 kernel; same five tests ran and passed. The DIRTY-TREE flag: two `#[cfg(test)]`-only kernel files were edited mid-run; the kernel binary was built before the edits and nothing the suites compile depends on them, so the run is equivalent to the unchanged tree.
- `m0-riscv64-all` — `PASS exit=0 head=32b003855ec9 seconds=8 DIRTY-TREE` (same caveat). All four suites ran and passed on riscv64; this settles Unverified 4.
- `m0-check` — `PASS exit=0 head=32b003855ec9 seconds=51 DIRTY-TREE` (DIRTY-TREE is expected for a pre-commit gate run). `cargo xtask check`: check-style, check-arch, check-isa, the build surfaces and the unit tests all green; the kernel unit suite ran 758 tests (755 existing plus the 3 new ones), all passed.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | quiet-host.sh prints a gawk error ('cannot use gawk builtin load as variable name') at every suite start: its -v load= assignment collides with gawk's builtin load(); the verdict is unaffected | ENV-TRAP | noise only, four lines per suite
M0 | the 1.19 s riscv64 shell PASS looked like a harness stub; about 15 min to establish it is real: the pi case pins only the args(...) line, not the 20000-digit computation, and riscv64 sessions run in seconds | MISSING-FACT | ~15 min
