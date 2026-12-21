# Kernel pipes — implementation evidence log

Parent document: `plans/kernel-pipes.md`. Base: `main@ca6f913`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The plan's new integration case `a_program_prints_its_arguments_to_the_console` (drive `pi a b`, assert the `args(` line) was **not** added: `shell_forwards_command_arguments_to_elf_app` in `tests-integration/tests/shell_single_shots.rs` already drives `pi alpha beta` and asserts `args(3): ["pi", "alpha", "beta"]` from console output — the same pin on the same path M2 reroutes, in the same suite M2's gate reruns. A duplicate case would add QEMU time with no new evidence. The existing case is M0's pin and the M2 regression gate.
- Unverified 1 and 2 settled with facts narrower than the plan's wording: IPC data release is writer-only, so a server cannot release a client-written object and a reader cannot release a reply object (see the M0 entry). M1 adapts inside the approved op set, no wire change: the client releases its `WriteBulk` object after the `Wrote` reply; `kpiped` releases its own `DataBulk` objects. The M1 entry records the concrete choice.
- A write wakes a parked read. The plan's D2 wakes a parked read only on `Close(Writer)`, but the milestone's own test list requires "parked read woken by a write", and without it a reader starves until the writer closes. `kpiped`'s `write()` answers `Wrote` and then wakes a parked read with the landed data. Consequence: a parked read never coexists with ring data, so `Close(Writer)`'s data branch (`wake_parked_read` with a non-empty ring) is defensive only.
- End connections bind lazily. D2 says the ends are "declared by `Create`", but `Create` carries no ends on the wire; the first `Read` on a pipe binds `reader_conn` and the first `Write` binds `writer_conn`. Those bindings are what dead-peer eviction (`peer_died`) and nothing else consults — `Close` names its end explicitly and never checks the sender.
- The slot generation bumps at `Create`, not at free. A free that reset the generation would let the first recycle reuse a stale generation; keeping it and bumping at `Create` makes every recycled slot answer `NoSuchPipe` on the old id from its first life.
- `kpiped` releases its previous `DataBulk` object on a reader connection when the next bulk reply goes to that connection (at most one outstanding per connection, 16 × 4096 B worst case, far under the 256 KiB per-task budget). The reader must consume a `DataBulk` object before sending its next request on the connection; `usrlib` (next milestone) keeps that ordering.
- `docs/architecture/pipes.md` is linked from the AGENTS.md invariant index because check-style requires every architecture doc to be linked; the index line was added in the same change as the doc.
- M2 keeps the usrlib `unsafe` ratchet flat: the marker scan in `runtime::start` and the marker-stripping `args()` share one `for_each_arg` helper that holds the crate's existing argv `unsafe` block (moved, not added), so no `docs/decisions/` record is needed.
- M2 client guards: `Wrote(0)` ends the write loop as a protocol error (the service never answers it, but a stale peer must not hang the writer); `BrokenPipe` and `NoSuchPipe` both surface as `StdioError::BrokenPipe` (the pipe is gone either way); any other unexpected reply is `StdioError::Protocol`. `print`/`println!` swallow all of them, as the console path cannot fail.
- M2 read sizing: the `Read` request caps `max` at `min(buf.len(), RING_BYTES)`, so a `DataBulk` object can never exceed the caller's buffer and one `ipc_data_read` suffices; the client never releases a `DataBulk` object (the service owns it and releases the previous one on the connection), and releases only its own `WriteBulk` object after the `Wrote` reply.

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

### M1 — `system::pipe` and `kpiped`

**Edits.**

- `system/src/pipe.rs` (new) + `pub mod pipe` in `system/src/lib.rs`: the wire contract — `KPIPED_SERVICE_NAME`, `MAX_PIPES = 16`, `RING_BYTES = 4096`, `PipeId(u32)` (slot low 8 bits, generation bits 8..24, bits 24+ invalid), `End` 0/1, ops `Create`/`Write`/`WriteBulk`/`Read`/`Close` (tags 1–5), replies `Created`/`Wrote`/`Data`/`DataBulk`/`Eof`/`Error` (tags 16/17/18/19/20/22), error codes `NoSuchPipe`/`Busy`/`BrokenPipe`/`TableFull`/`Malformed` (1–5), inline budgets `MAX_WRITE_INLINE = 54` / `MAX_DATA_INLINE = 58`, and the stdio marker codec behind the `alloc` feature (`encode_marker`/`parse_marker`: `0x01` prefix, `stdio=` head, lowercase full-width hex ids, malformed rejected). 27 system unit tests: codec round trips at the limits, byte-layout pins, trailing-zero pins, marker accept/reject forms.
- `kernel/src/kpiped.rs` (new) + `pub mod kpiped`: the service — pure `PipeTable` (16 slots; ring allocated at `Create`, freed with the slot; one parked read and one parked write per pipe; generation bumps at `Create`), `KpipedHost` trait and the zero-sized `KernelKpipedHost` mirroring `kstatsd`, `serve_one` (accept → await → decode → bulk read for `WriteBulk` → `apply` → deliver), `main` with the table a local (no static, no `IrqCell`), dead-peer eviction on `ConnectionNotFound` (`peer_died` closes the dead end), and bulk-reply bookkeeping (release the previous `DataBulk` on a connection when the next goes out). 24 kernel unit tests: every D2 rule with a fake host (ring wrap, partial write, parked write woken by a read with the fitting count and the writer looping the remainder, parked read woken by a write, `Busy` ×2, `TableFull`, stale generation, double close, unknown end, `BrokenPipe` ×2, dead-peer eviction both ends, failed-send eviction through `serve_one`, bulk write/token/release), plus a full `Create`→`Write`→`Read` turnaround through the real `IpcManager`.
- `kernel/src/ipc/data_manager.rs`: `MAX_DATA_BYTES` becomes `pub(crate)` so `kpiped` sizes its `WriteBulk` read buffer; no behaviour change.
- `[K] Kpiped` scheduled beside `[K] Kstatsd` in all three arch `main.rs` (x86_64, x86_32, riscv64).
- `docs/architecture/pipes.md` (new) with the invariants above; AGENTS.md invariant-index line added (check-style requires the link).

**Characterisation and gate.** All suite runs on head `070469e` with the M1 working tree (DIRTY-TREE expected for pre-commit runs); the three kernels were built from the full M1 tree after the last code edit, and only impl-log edits followed.

- `m1-check` — `PASS exit=0 head=070469eab57e seconds=62 DIRTY-TREE`. `cargo xtask check`: check-style (first run failed on the missing AGENTS.md index link, fixed), check-arch, check-skills, check-help, skill-smoke, check-isa, tests — kernel unit suite 782 tests (758 + 24 kpiped), all passed.
- `m1-unit` — `PASS exit=0 head=070469eab57e seconds=17 DIRTY-TREE`. `cargo xtask test --skip-integration`: workspace unit suites green, system 155 tests passed.
- `m1-boot64` — `PASS exit=0 head=070469eab57e seconds=8`. `kstats_mem` on x86_64 with the M1 kernel.
- `m1-boot32` — `PASS exit=0 head=070469eab57e seconds=7`. `kstats_mem` on x86_32 with the M1 kernel.
- `m1-bootriscv` — `PASS exit=0 head=070469eab57e seconds=2`. `kstats_mem` on riscv64; the log shows both tests ran (1.34 s), not a stub.
- Boot proof `[K] Kpiped`: a hand-replicated riscv64 session (the runner's QEMU command, UART stdio, scripted `ps`; `cargo xtask run` needs a display) shows the live process table row `4  blocked  1  64  [K] Kpiped` beside `3  running  1  64  [K] Kstatsd` — scheduled, bound, parked on the message wait. Capture: `/home/ghisi/tmp/opencode/m1-riscv-ps.log`.

### M2 — `usrlib` stdio

**Edits.**

- `usrlib/src/stdio.rs` (new) + `pub mod stdio` in `usrlib/src/lib.rs`: per-image stdio state (stdin/stdout pipe ids and one lazily opened, cached connection per end, `AtomicU32`/`AtomicUsize` statics); the fragmentation core generic over a `Transport` trait — `write_bytes` loops inline `Write` (≤ `MAX_WRITE_INLINE`) and `WriteBulk` (store the remainder as one data object, release it after the reply) over partial `Wrote`, `read_bytes` answers `Data`/`DataBulk`/`Eof` with `max` capped at the buffer and the ring; `init(marker)` wires the ids, `print(args)` routes console vs pipe, `read(buf)` answers `ConsoleStdin` on an unwired stdin, `stdin_is_console()`, and `detach()` firing `Close` per wired end (fire-and-forget, allocation-free, idempotent). `StdioError { BrokenPipe, Transport, Protocol, ConsoleStdin }`. 13 host unit tests via the fake transport: inline/bulk split at the limit, partial-`Wrote` loops for both shapes, object release ordering, `BrokenPipe`/`NoSuchPipe` mapping, the `Wrote(0)` guard, unexpected-reply guards, `Data` copy, `DataBulk` read, `Eof`, connect failure before any request, read sizing, console-stdin answer.
- `usrlib/src/out.rs`: `print!`/`println!` route through `stdio::print`; new `eprint!`/`eprintln!` call `Syscall::print` unconditionally.
- `usrlib/src/runtime.rs`: `start` parses the marker out of argv before `main` (`stdio::init`) and calls `detach` after `main` returns; the panic handler detaches before `exit` (the panic message stays on the console via `print_raw`); `args()` strips marker arguments so the first-argument `help` rule is unchanged; `argc()`/`argv()` stay raw; the argv scan is one shared `for_each_arg` helper holding the crate's existing `unsafe` block (ratchet flat, see Decisions taken).
- `usrlib/src/syscall.rs`: `exit` calls `stdio::detach()` first (idempotent with the `start` and panic paths).
- `docs/architecture/pipes.md`: four stdio invariants and the client-half design paragraph.
- No app changed: nothing passes a marker yet (M3 wires the shell), so every current app keeps the console path byte for byte.

**Characterisation and gate.** All suite runs on head `aae7d0f` with the M2 working tree (DIRTY-TREE expected for pre-commit runs); the three platforms were rebuilt from the full M2 tree after the last code edit, and only impl-log edits followed.

- `cargo test -p usrlib` (direct) — 76 lib tests (63 + 13 stdio) and 3 handle-kind-guard tests passed.
- `m2-check` — `PASS exit=0 head=aae7d0f276a4 seconds=42 DIRTY-TREE`. First attempt failed at 0 s on a missing final newline in the rewritten `out.rs`, fixed at the cause. `cargo xtask check`: all stages green; the tests stage ran the usrlib suite through its harness with the 13 stdio tests visible in the log.
- `m2-unit` — `PASS exit=0 head=aae7d0f276a4 seconds=16 DIRTY-TREE`. `cargo xtask test --skip-integration`: 80 result lines, all ok.
- `m2-shots64` — `PASS exit=0 head=aae7d0f276a4 seconds=5`. `shell_single_shots` on x86_64 with the M2 build; the group asserts `args(3): ["pi", "alpha", "beta"]` from console output — the M0 `pi a b` pin, now through the rerouted `print!`.
- `m2-shots32` — `PASS exit=0 head=aae7d0f276a4 seconds=4`. Same suite and pin on x86_32.
- `m2-boot64` — `PASS exit=0 head=aae7d0f276a4 seconds=7`. `kstats_mem` on x86_64; the log shows both tests ran (6.63 s).
- `m2-boot32` — `PASS exit=0 head=aae7d0f276a4 seconds=6`. `kstats_mem` on x86_32; both tests ran (6.63 s).
- `m2-bootriscv` — `PASS exit=0 head=aae7d0f276a4 seconds=1`. `kstats_mem` on riscv64; both tests ran (1.40 s).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | quiet-host.sh prints a gawk error ('cannot use gawk builtin load as variable name') at every suite start: its -v load= assignment collides with gawk's builtin load(); the verdict is unaffected | ENV-TRAP | noise only, four lines per suite
M0 | the 1.19 s riscv64 shell PASS looked like a harness stub; about 15 min to establish it is real: the pi case pins only the args(...) line, not the 20000-digit computation, and riscv64 sessions run in seconds | MISSING-FACT | ~15 min
M0 | plan-status.sh attributed the M0 commit to M1 because the commit body names M1 ('facts M1 builds on'); plan-table.sh matches step names anywhere in the message, so NEXT read M2 while M1 had not started | ENV-TRAP | ~5 min to diagnose; keep step names out of other steps' commit bodies
M1 | cargo xtask run (Interactive) fails on a headless host ('gtk initialization failed'); the [K] Kpiped boot proof had to replicate the harness riscv64 QEMU command by hand (UART stdio, piped stdin, scripted ps) | ENV-TRAP | ~10 min; a headless-safe interactive flag or a harness one-shot capture would remove the replication
M1 | first m1-check run failed: check-style requires every docs/architecture doc to be linked from the AGENTS.md invariant index; the new pipes.md link was missing until the gate said so | MISSING-FACT | one gate rerun (~1 min); the rule lives only in the gate, not in AGENTS.md's rule list
M1 | plan D2 wakes a parked read only on Close(Writer), but the M1 test list requires 'parked read woken by a write'; without a write-wakes-read rule readers starve until the writer closes | PLAN-DEFECT | resolved in M1: write wakes a parked read with the landed data; Close(Writer)'s data branch is defensive only
M2 | the usrlib unsafe count is baselined (68), so a naive marker scan in runtime::start would raise the ratchet and demand a decision record; refactored the argv access into one shared for_each_arg helper so the existing unsafe block moved instead of a new one being added | TASK | the refactor cost ~15 min but kept the unsafe ratchet flat and concentrated argv access behind one safe wrapper
M2 | rewriting usrlib/src/out.rs with the write tool dropped the final newline; check-style caught it at 0s and the file was fixed before the real run (same miss as the three M1 files) | TASK | one 0s gate rerun; the write-tool misses the final newline on rewrites and should append it by hand
