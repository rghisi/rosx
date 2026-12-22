# Kernel pipes — Unix-style pipelines through a kernel-hosted `kpiped`

> **Status:** implemented (2026-12-21) — all milestones M0–M5 and the V merge evidence are complete; `v2-verify` PASS on `c3a77e1`. See `plans/kernel-pipes-impl.md` for the evidence log.
> **Origin:** the maintainer wants `a | b | c` in the shell. Today a program has no stdin or stdout: `println!` is the `Print` syscall straight to the console, input is a keyboard-event service, and the launcher passes only argv. Design discussion in the session that wrote this plan; Option A2 chosen over a kernel pipe syscall family.
> **Evidence base:** `docs/architecture/{shell,ipc-and-futures,input,exit-status-and-ownership,syscall-edge,kstatsd-and-rom}.md`; `kernel/src/kstatsd.rs` (the kernel-hosted service model); `kernel/src/ipc/{ipc_manager,data_manager}.rs`; `kernel/src/task.rs` (`validate_arguments_blob`); `usrlib/src/{lib,out,runtime,syscall,input,ipc}.rs`; `apps/shell/src/{command,launcher,shell}.rs`; `system/src/{lib,boot_disk}.rs`; `xtask/src/arch.rs`; `tests-integration/tests/{shell_background,ctrl_c}.rs`; `docs/decisions/help-is-a-reserved-first-argument.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. A kernel-hosted service `kpiped` (binding `"KPIPED"`, a function task like `kstatsd`) owns byte pipes: a bounded ring per pipe, one reader and one writer, backpressure by not answering, EOF when the writer end closes.
B. `usrlib` gets a per-loaded-image-group stdio table. `println!`/`print!` become stdout and go to the pipe when one is wired; a new `eprintln!`/`eprint!` always goes to the console. A stdin API reads the pipe. The shell wires a pipeline by appending one reserved marker argument to each stage's argv.
C. The shell parses `a | b | c`, launches external stages, waits on all of them, kills all of them on `^C`, and releases their pipe ends when they finish. New apps `cat` and `wc` are the first filters.

Not changing: no new syscall, no kernel-side change to `LoadElf` or the argv blob (the kernel validates its format only), no new third-party crate, no new `unsafe` token expected, no widening of the 486 floor. The one wire addition is the new module `system::pipe`, **approved by the maintainer** (service name, op tags, pipe id layout, stdio marker). Interactive apps (`ted`, `snake`, `tetris`, `conway`) stay console-only; built-ins are not pipeable in v1.

## Today

- **Output:** `usrlib::println!` → `Syscall::print` (syscall 0) → `KernelProcessHost::print` → `platform::output::print`. No destination other than the console (`usrlib/src/out.rs`, `usrlib/src/syscall.rs`, `kernel/src/syscall/hosts.rs`).
- **Input:** `read_char`/`try_read_char` send `READ` to `INPUTD` and get one `char` event (`usrlib/src/input.rs`). Arrow sentinels and `^C` ride the same wire. It is not a byte stream.
- **Launch:** `launcher::run` stats the name over the search path, reads the whole ELF through VFS and calls `Syscall::load_with_args(image, argv)`; only argv reaches the child (`apps/shell/src/launcher.rs`). `validate_arguments_blob` (`kernel/src/task.rs:342`) checks format only: NUL-terminated strings, at most 16, at most 512 bytes, no empty argument. It never interprets contents.
- **Shell grammar:** `Command::parse` splits on whitespace and treats a trailing `&` token as background (`apps/shell/src/command.rs`). Five built-ins run inside the shell task. Foreground wait is a waitset over {child completion future, control receive}; `^C` calls `Kill` on the child (`launcher.rs: wait_for_foreground`). Background jobs are reaped at prompt boundaries (`shell.rs: reap_jobs`).
- **Kernel-hosted service model:** `kstatsd::main` binds once, then loops `serve_one<H: KstatsHost>`: accept, await the request, reply with `host.send(self_task, &Message::new(request.conn(), …))`. A bulk reply is `write_data` plus a data token in the message. One zero-sized production host holds every `kernel()`/`services()` call; a fake host drives unit tests (`kernel/src/kstatsd.rs`). Each arch `main.rs` schedules it: `kernel.schedule_function("[K] Kstatsd", kernel::kstatsd::main, FutureOwner::Kernel)`.
- **Death:** a dead task's connections are closed; the peer learns only when its next send answers `ConnectionNotFound` (`exit-status-and-ownership.md`). There is no teardown notice.
- **App rosters:** `xtask/src/arch.rs` (`USER_APPS`, `RISCV64_APPS`, both length-typed arrays) and `system/src/boot_disk.rs` (`APP_DIRECTORIES`, pinned by `bin_taxonomy_is_pinned`).

**Unverified:** each item below is settled at M0 with the command shown.
1. A kernel server task can read a data object a client wrote and release it (`IpcManager::read_data` allows the caller when `caller == conn.client_task || writer == conn.client_task`; the server is neither on a client-written object unless `writer` is the client). Settle: a kernel unit test in `ipc_manager.rs` that writes as the client and reads and releases as the server task.
2. The per-task data budget (`DATA_BUDGET_BYTES` 256 KiB, `MAX_DATA_BYTES` 64 KiB) is refunded when the reader releases a reply object `kpiped` wrote. Settle: the same unit test, asserting `outstanding`.
3. Limits on live connections and bindings per task or per system. Settle: `grep -rn "ARENA_MAX_SLOTS" kernel/src` and a unit test opening the connections one pipeline needs (two per stage end plus the shell's).
4. The riscv64 harness runs the shell suites (`ROSX_ARCH=riscv64 cargo test -p tests-integration --test shell_single_shots`). Settle at M0 and write the result in the impl file; it decides whether M5's suite runs there.
5. `/bin/shell` is larger than 4096 bytes on every arch (the backpressure case needs a file bigger than one ring). Settle: `cargo xtask build` then `ls -l` of the built image or `ls` through the shell.
6. How the bench windows are registered (`apps/bench/src/windows.rs`, `main.rs`). Settle: read it; M5 adds one window in the same shape.

## Design

### D1. `system::pipe` — the wire (approved)

Numbers and layouts only, in the shape of `system::kstats`. `no_std`, no `alloc` needed.

- `SERVICE_NAME = "KPIPED"`; `MAX_PIPES = 16`; `RING_BYTES = 4096` (both are open decisions with these defaults, D7).
- `PipeId(u32)`: slot in the low 8 bits, generation in bits 8..24. A stale or recycled id answers `NoSuchPipe`; user space treats the id as an opaque token. `End { Reader = 0, Writer = 1 }`.
- Request payloads in the 60-byte message, little-endian, byte 0 the tag:

| op | tag | layout after the tag | reply |
|---|---|---|---|
| `Create` | 1 | none | `Created` |
| `Write` | 2 | id u32, len u8 (≤ 54), bytes | `Wrote` |
| `WriteBulk` | 3 | id u32, data token u32 | `Wrote` |
| `Read` | 4 | id u32, max u16 | `Data`, `DataBulk` or `Eof` |
| `Close` | 5 | id u32, end u8 | none (fire and forget) |

- Replies: `Created` (16, id), `Wrote` (17, count u16), `Data` (18, len u8 ≤ 58, bytes), `DataBulk` (19, data token u32), `Eof` (20), `Error` (22, code u8: `NoSuchPipe`, `Busy`, `BrokenPipe`, `TableFull`, `Malformed`).
- `Close` has no reply so the exit path never waits and never allocates. It is idempotent: closing a closed end, or a stale id, is a no-op.
- The stdio marker codec lives here too, because the shell and `usrlib` must agree on it: one argument starting with byte `0x01`, then `stdio=` and up to two `in:<hex id>` / `out:<hex id>` fields separated by `,`. `encode_marker(stdin: Option<PipeId>, stdout: Option<PipeId>) -> String` (needs `alloc`; behind the same feature gate `system::rom` uses) and `parse_marker(&str) -> Option<Marker>`; a malformed marker is not stripped and not honoured.

### D2. `kpiped` — the service (`kernel/src/kpiped.rs`)

Mirror `kstatsd`: `main()` binds, loops `serve_one<H: KpipedHost>`; a zero-sized `KernelKpipedHost` holds every `kernel()`/`services()` call (`bind`, `accept`, `await_request`, `send`, `read_data`, `release_data`, `write_data`, `pause`, `current_task`); the table is a local in `main`, so there is no shared static and no `IrqCell`.

The core is pure and host-free: `PipeTable::apply(conn, Request, bulk_bytes) -> Vec<Outgoing>` where `Outgoing` is a (connection, reply payload) pair. All parking and waking is inside it. Rules:

- One reader and one writer per pipe, declared by `Create`. A second parked read or write answers `Busy`.
- `Write`: if the ring has room, accept `min(len, room)` bytes and reply `Wrote(count)`; if it has none, park the request (connection kept, bytes held) and reply when space frees, with the count that then fits. The client loops over the remainder. `WriteBulk` is the same, after `kpiped` reads the object into a `Vec` and releases it.
- `Read(max)`: data present → `Data` (≤ 58 bytes) or, when more is available than fits, a `DataBulk` object `kpiped` writes on the reader's connection; ring empty and writer open → park; ring empty and writer closed → `Eof`.
- `Close(Writer)`: a parked read gets the remaining data or `Eof`. `Close(Reader)`: a parked write answers `BrokenPipe`, and later writes answer `BrokenPipe`. When both ends are closed the slot is freed and its generation bumps.
- A reply whose `send` fails (`ConnectionNotFound`) means the peer died: the host reports it back and the table closes that end. This is the only death notice the kernel gives, and it is the arm `ne2kd` and `inputd` already implement. It fires only when `kpiped` has something to say to the dead peer; the shell backstop (D5) covers the rest.
- `RING_BYTES` per pipe is allocated at `Create` and freed with the slot, so idle memory is zero. `Create` on a full table answers `TableFull`.

Boot: each arch's `main.rs` schedules `kernel.schedule_function("[K] Kpiped", kernel::kpiped::main, FutureOwner::Kernel)` beside `Kstatsd` (x86_64, x86_32, riscv64). Its bind must complete before the shell runs; the existing connect-retry pattern (`usrlib/src/input.rs`) covers the race.

### D3. `usrlib` stdio

New `usrlib/src/stdio.rs`, per loaded-image group (statics, atomics of at most 32 bits):

- State: `stdin`/`stdout` each `Console` or `Pipe { id, connection }`. One connection per end, opened lazily on first use, cached like `input.rs`. No implicit inheritance: only the marker wires a pipe.
- `runtime::start` parses the marker out of argv before `main`. `usrlib::args()` returns argv without the marker and strips it before `help::wants_help` sees anything (the `help` rule is first-argument; the marker is the last argument, so `help` handling is unchanged). `argc()` and `argv()` stay raw.
- Output: `print!`/`println!` call `stdio::print(fmt::Arguments)`. Console stdout → `Syscall::print` exactly as today. Pipe stdout → format to bytes, then `write_bytes`. **No batching: each `println!` is one request/reply round trip**, plus extra round trips only when the formatted text exceeds the inline size or the pipe is full. `write_bytes` sends `Write` for ≤ 54 bytes, otherwise `WriteBulk`, and loops on `Wrote(count)` until all bytes are accepted; `BrokenPipe` or a failed send ends the loop and reports an error that `println!` swallows, as the console path does.
- New `eprint!`/`eprintln!` call `Syscall::print` unconditionally (the console is stderr).
- Input: `stdio::read(&mut [u8]) -> Result<usize, StdioError>`; `Ok(0)` is EOF; console stdin answers `Err(ConsoleStdin)` and never touches `INPUTD`. `stdio::stdin_is_console()` lets an app print help instead of hanging. `Syscall::read_char`/`try_read_char` are untouched.
- `stdio::detach()` sends `Close` for each wired end, fire and forget, allocation-free. It runs after `main` returns in `runtime::start`, at the top of `Syscall::exit`, and in the panic handler before `exit`. The panic message itself stays on the console through `print_raw`.
- Testability: the routing and fragmentation core is generic over a small `Transport` trait so host unit tests (`cargo test -p usrlib`) cover the inline/bulk split, partial `Wrote`, `Eof`, `BrokenPipe` and console fallback without a kernel.

### D4. Shell pipelines

- `Command::parse` is untouched. New `Pipeline::parse(&str) -> Result<Pipeline, PipelineError>`: whitespace-delimited tokens, `|` only as a separate token (no `a|b`), a trailing `&` backgrounds the whole pipeline, an empty stage (leading, trailing or doubled `|`) is `PipelineError::EmptyStage`, a user argument starting with `0x01` is refused. A one-stage line takes today's path unchanged (pinned at M0).
- A built-in name in a multi-stage pipeline prints `Built-in cannot be piped: <name>` and starts nothing.
- `launcher` splits into `prepare(cmd)` (resolve + stat, no read) and `start(cmd, wiring)` (read ELF, encode marker into argv, `load_with_args`). A pipeline first prepares **every** stage, so an unknown name fails before any pipe exists. It then sends `Create` for each of the N−1 links, starts stages left to right, wiring stage *i* with stdin = link *i−1* and stdout = link *i* (the first stage's stdin and the last stage's stdout stay console).
- Launch failure at stage *k*: kill the stages already started (`Kill` through their completion futures), send `Close` for both ends of every link, report, return.
- Foreground wait generalises `wait_for_foreground`: one waitset over all stage completion futures plus the control receive. Each stage that completes (or is killed) triggers the **backstop**: the shell sends `Close` for that stage's read end and write end (idempotent with the app's own `detach`). `^C` kills every stage still running. When all stages are done the shell sends a final `Close` for both ends of every link, which frees any slot a dead creator would leak, then reports. The pipeline's status is the last stage's; every stage that ended abnormally (`Panicked`, non-zero `Clean`, `Unknown`) is reported by name; `Interrupted` stays silent as today.
- Background: the job holds all stage futures plus its link ids; `reap_jobs` runs the backstop for each completed stage at the prompt boundary and prints `finished` once, when the last stage completes. A hard-killed stage in a background pipeline can therefore leave its neighbour parked until the next prompt; that is the recorded limit of the shell backstop (D7).
- The shell's own `println!` output is never wired; the shell is console-only.
- The pipeline controller is generic over a small `StageLauncher` seam so host unit tests cover teardown order, backstop calls and status selection without QEMU.

### D5. `cat` and `wc`

- `cat [files…]`: with files, read each through the VFS client the way `cp` does and write the bytes to stdout; with none, copy stdin to stdout until `Eof`. With none **and** console stdin, print help and return.
- `wc [files…]`: counts lines, words and bytes (`<lines> <words> <bytes>` plus the file name when given) from stdin or from files; the same bare-console-help rule. Words split on ASCII whitespace; invalid UTF-8 is counted as bytes only.
- Both ship `usrlib::help` specs (more than one possible argument, so `cargo xtask check-help` requires them), answer `help`, and write diagnostics with `eprintln!`. Both join `USER_APPS`, `RISCV64_APPS` and `system::boot_disk` `Directory::Bin`; update the pinned taxonomy test and the array lengths.

### D6. Documents

New `docs/architecture/pipes.md` (invariants first, then design, in the shape of its siblings). Updates: `shell.md` (grammar, built-ins not pipeable, the backstop), `kstatsd-and-rom.md` (one sentence: `kpiped` is the second kernel-hosted service), `AGENTS.md` (one `Invariants (index)` line, and `kpiped` in the platform paragraph if it lists services). No comments in code; no `#[allow]`; follow `AGENTS.md` style rules.

### D7. Decisions and todos recorded with this plan

Decisions (`docs/decisions/`): `pipe-death-detection-is-a-shell-backstop` (open; lifecycle hook later), `pipe-table-cap-and-ring-size` (open; 16 × 4 KiB), `pipes-are-single-reader-single-writer` (open), `builtins-are-not-pipeable` (open), `println-is-stdout-and-eprintln-is-console` (decided). Todos (`docs/todo/`): `pipe-output-batching`, `shell-redirection-operators`.

## Milestones

### M0 — pin the behaviour and settle the Unverified items
Characterisation, all passing on the unchanged tree: the existing `shell_single_shots`, `shell_background`, `ctrl_c` and `kstats_mem` suites on x86_64 and x86_32 (record riscv64 per Unverified 4); `Command::parse` unit tests; a new integration case `a_program_prints_its_arguments_to_the_console` driving `pi a b` and asserting the `args(` line, pinning the console path that M2 reroutes. Add the kernel unit tests for Unverified 1–3 in `kernel/src/ipc/`. Write each answer in the impl file under M0.
Gate: `cargo xtask check`; `ROSX_KERNEL_ELF=<abs path> cargo test -p tests-integration --test shell_single_shots --test shell_background --test ctrl_c -- --test-threads=1` on both x86 arches through the `xtask-verify` skill (`ROSX_ARCH=x86_32` for the second).

### M1 — `system::pipe` and `kpiped`
Add `system/src/pipe.rs` and `pub mod pipe` in `system/src/lib.rs`; add `kernel/src/kpiped.rs` (pure `PipeTable`, `KpipedHost`, `KernelKpipedHost`, `serve_one`, `main`) and `pub mod kpiped` in `kernel/src/lib.rs`; schedule `[K] Kpiped` in the three arch `main.rs` files; draft `docs/architecture/pipes.md` invariants. Unit tests: codec round trips and marker parse/reject in `system`; in the kernel, with a fake host, every rule of D2 (ring wrap, partial write, parked write woken by a read, parked read woken by a write, `Eof` after writer close with and without data, `BrokenPipe`, `Busy`, `TableFull`, stale generation, double close, dead-peer eviction on a failed send). `cargo xtask check-arch` must keep `kernel` depending on `system` only.
Gate: `cargo test -p system`; `cargo test -p kernel -- --test-threads=1 kpiped`; `cargo xtask check`; `cargo xtask test --skip-integration`; boot proof: the boot log shows `[K] Kpiped` scheduled and `kstats_mem` still passes on x86_64, x86_32 and (per M0) riscv64.

### M2 — `usrlib` stdio
Add `usrlib/src/stdio.rs`, reroute `print!`/`println!` through it, add `eprint!`/`eprintln!` in `usrlib/src/out.rs`, make `args()` strip the marker and `start` parse it, add `detach` to `start`, `Syscall::exit` and the panic path, document `usrlib::stdio` in `pipes.md`. Host unit tests via the `Transport` seam (D3). Fix any app that must keep printing to the console after the change (none expected; daemons carry no marker).
Gate: `cargo test -p usrlib`; `cargo xtask check`; the M0 `pi a b` case still passes on both x86 arches.

### M3 — shell pipelines
Add `Pipeline` and the controller with the `StageLauncher` seam, split `launcher` into `prepare`/`start`, generalise foreground wait and `reap_jobs`, update `shell.md`. Unit tests: parse table (including `a | | b`, `| a`, `a |`, `a | b &`, marker refusal), launch-failure teardown order, backstop calls per completed stage, last-stage status, abnormal-stage reporting. Until M4 lands there is no filter to run; use `pi` and `spinner` by hand through `cargo xtask run`.
Gate: `cargo test -p shell`; `cargo xtask check`; the M0 shell suites unchanged on both x86 arches.

### M4 — `cat` and `wc`
Add `apps/cat` and `apps/wc`, help specs, rosters (`USER_APPS`, `RISCV64_APPS`, `boot_disk`), taxonomy test, `docs/architecture/cli-help.md` roster line if it lists apps. Unit tests for the counting and copy cores.
Gate: `cargo xtask check` (includes `check-help`); `cargo xtask build x86_64`, `x86_32` and `riscv64`; by hand `cat /bin/shell | wc` on x86_64.

### M5 — integration suite, benchmark, docs
New `tests-integration/tests/pipes.rs`, one `SharedSession` group, cases: `cat_into_wc_matches_wc_on_the_file` (`wc /bin/shell` against `cat /bin/shell | wc`, byte counts equal); `a_three_stage_pipeline_reaches_eof` (`cat /bin/shell | cat | wc`); `a_pipe_larger_than_the_ring_does_not_stall` (the same file, which exceeds 4096 bytes: Unverified 5); `ctrl_c_kills_every_stage` (`cat /bin/shell | spinner`, then `^C`, the prompt returns and the next pipeline runs); `repeated_pipelines_free_their_pipes` (run `cat /bin/shell | wc` at least `MAX_PIPES + 4` times); `an_unknown_stage_starts_nothing` (`cat /bin/shell | nosuchprog` prints `Unknown command`); `a_built_in_stage_is_refused`; `a_bare_cat_prints_help`; `a_background_pipeline_reports_finished_once`. Run on x86_64 and x86_32; on riscv64 if M0 says its harness runs shell suites, otherwise record a manual `cargo xtask run riscv64` transcript in the impl file. Add a bench window to `apps/bench` measuring bytes per millisecond through one pipe for 1 MiB at the inline size and at 4096-byte chunks, beside the existing IPC bulk path measured in the same run; record values, commit SHAs and percent differences per the benchmark rule in `new-plan-step`. The plan claims **no speedup**; the numbers are recorded as measured. Finish `pipes.md`, update `AGENTS.md`, and delete no todo (none completes).
Gate: `ROSX_KERNEL_ELF=<abs path> cargo test -p tests-integration --test pipes -- --test-threads=1` on both x86 arches; `cargo xtask check`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head; verdict from the log files; record suite, head SHA, exit code and seconds in the impl file. List each new `unsafe` token in the PR description (none expected; if one appears, run `record-unsafe-or-baseline-raise`).

## Out of scope

- Output batching and a flush: `docs/todo/pipe-output-batching.md`.
- `>`, `<`, `2>` and `|&` operators: `docs/todo/shell-redirection-operators.md`.
- Built-ins as pipeline stages: `docs/decisions/builtins-are-not-pipeable.md`.
- Kernel-notified death of a pipe end: `docs/decisions/pipe-death-detection-is-a-shell-backstop.md`.
- Fan-in, `tee`, several readers or writers per pipe: `docs/decisions/pipes-are-single-reader-single-writer.md`.
- Pipeable interactive apps, a byte-oriented keyboard, an end-of-file key, stderr redirection, filters beyond `cat` and `wc`.

