# Test Console Channels — output channel and key injector seams for the QEMU harness

> **Status:** done on branch `plan-harness-console-channels-refresh` (2026-12-19, PR #233); evidence log and review round in `plans/harness-console-channels-impl.md`. Written 2026-11-21 against `main@d68d2c3`, refreshed 2026-12-19. It is the prerequisite of `plans/riscv64-virt-port.md` (PR #232, unmerged), whose M0 refuses to start until this plan has landed.
> **Origin:** the riscv64 feasibility survey found that `QemuSession` hard-wires debugcon output and monitor `sendkey` input, so a UART-only platform would need a rewrite of `spawn_capturing`. Decisions D1-D5 in Design 3.0 came from the maintainer's review on 2026-11-21; the 2026-12-19 refresh is logged at the end of this file.
> **Evidence base:** `tests-integration/src/{qemu,sendkey,monitor,output}.rs`, `arch/x86/x86-runner/src/lib.rs`, `xtask/src/main.rs`, `plans/platform-runner-abstraction.md` (landed, #222), and the UART measurements on QEMU 8.2.2 recorded in Today item 11.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/boot-media-and-harness.md` first.

## Goal

Separate the two halves of console I/O that `QemuSession` fuses today:

A. **Two seams.** An `OutputChannel` (how the guest's console text reaches the test) and a
   `KeyInjector` (how a keystroke reaches the guest) inside `tests-integration`. The x86 pair
   (debugcon out, PS/2 keystrokes through the monitor) becomes one implementation among
   several, so a UART console (riscv64 `virt`, Design 3.5) is an additive change instead of a
   branch inside `spawn_capturing`.
B. **Unit-testable session logic.** Keystroke pacing, echo-ack retry, `run_command` repetition
   and mark/window arithmetic move into `ConsoleIo`, testable against a fake console with no
   QEMU in the loop (today they have no unit tests at all, Today item 7).
C. **The crate's own unit tests join the gate** (they do not run in `cargo xtask check`
   today, Today item 6).

Not changed: x86 behaviour (same QEMU flags, same monitor traffic, same retry constants; the
38 test files and `QemuSession`'s public signatures stay), the kernel, `system`, protocols,
apps, the runner and `x86-runner`, any ABI or wire format, `unsafe`, the 486 floor. No UART
implementation is built here: no kernel arch has a UART, so it would have no production caller
and AGENTS.md forbids test-only production surface (Design 3.6); it is specified in Design 3.5
and recorded as a todo with a trigger (M4). Moving x86 to a UART is a recorded decision with a
revisit trigger (M4).

## Today

Base `main@d68d2c3`; paths verified 2026-12-19. Claims this plan could not prove are marked **`unverified`** and settled by M0.

1. **Output is stdout-as-debugcon.** `x86_runner::qemu_command` adds `-debugcon stdio
   -no-reboot` (`arch/x86/x86-runner/src/lib.rs:112` for the interactive command, `:405` for
   the headless one). `QemuSession::spawn_capturing` (`tests-integration/src/qemu.rs:128`) pipes stdout and feeds it to `SharedOutput` through
   `output::spawn_reader`; stdin is `Stdio::null()`; stderr is tailed separately for
   diagnostics.
2. **Other channels are switched off by the harness.** `spawn_capturing` appends
   `-monitor unix:<tmp>/monitor.sock,server=on,wait=off -serial none -parallel none`.
3. **Input is monitor `sendkey`.** `send_key` (`qemu.rs:295`) maps a `char` through
   `sendkey::token_for` (`tests-integration/src/sendkey.rs`, PS/2-oriented QEMU key names;
   arrows and Escape come from the `input_protocol::wire` sentinels) and sends
   `sendkey <token>` over the monitor; an unmappable character panics.
4. **Echo-ack retry.** `send_key_acked` (`qemu.rs:303`) re-sends up to `KEY_ATTEMPTS = 3`
   times, waiting `ECHO_ACK_CAP = 500 ms` for the character to appear in the output, then
   panics with the whole transcript. `send_text`, `send_line` and `run_command` build on it.
5. **One monitor connection.** `monitor_mut` (`qemu.rs:352`) connects lazily; `quit_qemu`
   (`qemu.rs:418`, called from `Drop` and `shutdown`) reuses it or connects with a 5 s cap.
   A QEMU unix chardev server serves one client at a time (QEMU behaviour, from memory:
   **`unverified`** here), so the injector and the shutdown path must share one connection.
6. **The gate skips this crate's unit tests.** `xtask/src/main.rs:161-163` runs
   `cargo test --workspace --exclude tests-integration` when `--skip-integration` is in
   force, which is exactly what `cargo xtask check` uses. The unit tests already in the crate
   (`arch.rs`, `sendkey.rs`, `output.rs`, `kernel_build.rs`, `bench_history.rs` and the three
   in `qemu.rs:471`) therefore run only inside the 15-40 minute integration passes. Baseline,
   re-run 2026-12-19: `cargo test -p tests-integration --lib` builds without QEMU or
   `ROSX_KERNEL_ELF` and reports **68 passed, 0 failed** (it was 42 on 2026-11-21).
7. **The session logic has no fake-driven tests.** `qemu.rs`'s only unit tests cover
   `should_keep_temp_dir`; pacing, retry and `run_command` can only be exercised against QEMU.
8. **The test-facing surface is narrow** (call counts across `tests-integration/tests/*.rs`):
   `expect_output` 92, `expect_output_since` 109, `mark` 75, `send_line` 62, `content_since`
   43, `send_text` 11, `run_command` 11, `wait_until_since` 12, `temp_dir` 6, `shutdown` 6,
   `send_key` 7 (re-counted 2026-12-19; Ctrl+C, Enter and the ted keys). Only `ted_edit.rs` reaches for
   `temp_dir`.
9. **No kernel arch has a UART.** `KernelOutput` implementations are VGA text and the 0xE9
   debug console (`arch/x86/x86-generic/src/{vga_buffer,debug_console}.rs`); the only COM1 write
   is in the x86 bootloader's stage 2 (`arch/x86/x86-bootloader/stage2/src/entry.rs:120`).
   The riscv64 port gets its console from SBI and a UART daemon (`plans/riscv64-virt-port.md`).
10. **Repo rules this plan honours** (AGENTS.md): no comments; no test-only production
    surface (every new item has a non-test caller, Design 6); `#[cfg(test)]` scaffolding lives in
    the unit under test; commit messages carry no prefix; every step ends with the `retro`
    skill's step-end report; nothing is skipped or loosened to get a gate green.

11. **UART behaviour, measured 2026-12-19** on QEMU 8.2.2 (`-machine virt`, a throw-away S-mode
    kernel; one run each, so these are sanity bounds, not benchmarks):
    - `-chardev stdio,id=c,signal=off -serial chardev:c` with a separate
      `-monitor unix:<path>,server=on,wait=off` starts and carries input and output on the
      same stdio pair.
    - A guest that kept the receive interrupt off for 5 s while the host wrote a 300-byte burst
      to QEMU's stdin received all 300 bytes, in order, with none dropped: QEMU holds the
      chardev data until the 16-byte FIFO has room, so `Delivery::Direct` holds (Design 5).
    - Transmit is not baud-paced: 160 000 characters written through the SBI console took
      305 ms of guest time (about 0.5 MB/s). Risk 3 in Risks is measured, not just accepted.
    - Both results used the SBI console path and a guest-side 16550 read loop; they do not
      prove a different guest driver.

## Design

### 3.0 Decisions taken (from review, 2026-11-21)

| # | Decision | Source |
|---|---|---|
| D1 | Two seams (output channel, key injector), not one console trait | maintainer |
| D2 | The UART implementation uses a stdio chardev, not a Unix socket | maintainer |
| D3 | No throughput spike before RISC-V work; the risk is accepted and recorded (Risks); the 2026-12-19 refresh measured it anyway (Today item 11) | maintainer |
| D4 | x86 keeps debugcon + `sendkey`; moving it to a UART is a later, recorded decision | default under the autonomy rules |
| D5 | The UART implementation is specified here but built with its first caller, not in this plan | maintainer (accepted 2026-11-21), per the no-test-only-surface rule |

### 3.1 Why two seams
Today's x86 pair is (debugcon out, PS/2 in). RISC-V is (UART out, UART in). A third pairing —
(debugcon out, UART in) — is the natural first step if x86 ever adopts a serial console. The
halves vary independently, so they are separate traits composed per platform.

### 3.2 The seams (module `tests-integration/src/console/`)

```
trait OutputChannel          // how the guest's console text reaches SharedOutput
    qemu_args(&self) -> Vec<OsString>
    start(&self, child: &mut Child, sink: SharedOutput)

trait KeyInjector            // how a keystroke reaches the guest
    qemu_args(&self) -> Vec<OsString>
    inject(&mut self, control: &mut QemuControl, c: char) -> Result<(), InjectError>
    delivery(&self) -> Delivery          // Acked { attempts, cap } | Direct

struct Console { output: Box<dyn OutputChannel>, keys: Box<dyn KeyInjector> }
```

- **The key vocabulary stays `char`.** Arrow keys and Escape remain the
  `input_protocol::wire` sentinels, so no test call site changes. Each injector owns its own
  encoding: the monitor injector keeps `token_for`; a UART injector would emit the byte or an
  ANSI sequence (Design 5).
- **`qemu_args` returns data, not a mutated `Command`**, so unit tests can assert the exact
  arguments (the same habit as the arg-vector tests in `x86-runner/src/lib.rs:377-536`).
- **`Delivery`** carries the retry policy that is today hard-wired in `send_key_acked`: the
  monitor injector reports `Acked { attempts: 3, cap: 500 ms }` (the existing constants); a
  UART injector will report `Direct`, because QEMU flow-controls a serial chardev.
- **Trait objects, not generics**: the choice is made at runtime from the selected arch, and
  the call frequency (one call per keystroke) makes dispatch cost irrelevant.

### 3.3 `QemuControl` — the monitor, owned once
The lazily connected monitor and `quit` move out of `QemuSession` into `QemuControl`
(`tests-integration/src/control.rs`). `QemuSession` owns it; injectors borrow it per call.
This respects Today item 5: exactly one connection, shared by keystrokes and shutdown. A UART injector
ignores it; `quit` stays the shutdown path on every arch.

### 3.4 Splitting the session
`QemuSession` currently mixes process lifecycle (child, stderr tail, temp dir, reaping) with
console interaction (marks, waits, keystrokes). The interaction half becomes `ConsoleIo`
(`console/io.rs`): it owns `SharedOutput`, the `Box<dyn KeyInjector>` and the pacing logic, and
exposes `mark`, `expect_output*`, `wait_until_since`, `content_since`, `send_key`,
`send_text`, `send_line`, `run_command`. `QemuSession` keeps every public method by delegating.
`ConsoleIo` can be built over a `SharedOutput` the test feeds by hand and a fake injector —
that is the unit-test seam.

### 3.5 The UART design (specified now, built with its first caller)
Recorded so the RISC-V port plan does not re-derive it:
- **Who owns which flag.** The runner owns where the console device is wired, as it owns
  `-debugcon stdio` on x86: for riscv64 it contributes `-chardev stdio,id=rosxcon,signal=off
  -serial chardev:rosxcon`. The console seam owns what the harness disables or attaches around
  that wiring: `UartStdio::qemu_args` returns `-parallel none` and never `-serial none`.
  `DebugconStdout::qemu_args` stays `-serial none -parallel none`.
- **Arguments (the runner's riscv64 headless command):** `-display none -chardev
  stdio,id=rosxcon,signal=off -serial chardev:rosxcon`. Not `-nographic`: it multiplexes the monitor onto the same stream and QEMU then swallows
  Ctrl+A (`0x01`), a character the tests send. `signal=off` keeps Ctrl+C (`0x03`) a byte.
- **One stream, both directions.** The session pipes the child's stdin as well as stdout; the
  output channel reads the child's stdout, the injector writes the child's stdin. The
  control monitor stays a separate `-monitor unix:` socket.
- **Preconditions on the base command:** it must not also claim stdio (no `-debugcon stdio`,
  which is the runner's x86 contribution, Today item 1) — QEMU refuses two stdio chardevs. The hybrid
  (debugcon out, UART in) therefore needs a Unix-socket chardev for the input leg; that is not
  built and not needed for the RISC-V pairing.
- **Encoding:** printable ASCII and control bytes pass through unchanged; Enter is `\n`;
  backspace is `0x08`; Up/Down/Right/Left are
  `ESC [ A`, `ESC [ B`, `ESC [ C`, `ESC [ D`; a lone Escape is `0x1B`. Because a lone Escape
  and the start of a sequence are ambiguous to the guest decoder, the injector must follow a
  lone Escape with no further bytes until the test's next wait; the guest-side decoder's
  timeout is owned by the port plan.
- **Contract with the guest decoder** (owned by `plans/riscv64-virt-port.md` M6, recorded here
  so the two sides cannot drift): the guest accepts `\n` and `\r` as Enter, `0x08` and `0x7f` as
  backspace, passes every other control byte through and decodes the four `ESC [ A..D`
  sequences into the arrow sentinels; a round-trip test of the injector's encodings against the
  guest decoder lands in that plan's M6.
- **Delivery:** `Direct` (measured, Today item 11).
- **Wiring test:** a `cat`-backed unit test (a child that echoes stdin to stdout) proves the
  stdin write path, stdout read path, ANSI encoding and no-reordering with no QEMU. It lands
  with the implementation, because it is exercised by no production code until then (Design 6).

### 3.6 Why the UART implementation is not built here
AGENTS.md: *every production item has a non-test caller; production API with no caller is
deleted.* A `UartStdio` console selected by no arch would be exactly that. The seams built
here pass the rule: both have a production caller (`QemuSession`'s x86 console), and the fake
used by the new unit tests lives in the `#[cfg(test)]` module of the unit under test. When the
first riscv64 `QemuSession` exists, the UART implementation and its `cat` wiring test land in
that same change; that change is M6 of `plans/riscv64-virt-port.md`. Until then the design is a
`docs/todo/` file with that trigger (M4).

A trait with one production implementation is a deliberate, bounded cost: it is justified by
the unit-test seam it buys today and the second implementation scheduled behind it.


### What moves, what stays

| Piece | Verdict |
|---|---|
| `SharedOutput`, `strip_ansi`, `output::spawn_reader` | **stay**, untouched; implementations push bytes into them |
| `-serial none -parallel none`, stdout reader | **move** from `spawn_capturing` into `DebugconStdout` |
| `Monitor` (`monitor.rs`) | **stays**; `QemuControl` wraps it |
| `monitor_mut`, `quit_qemu`, `monitor_socket` | **move** into `QemuControl` |
| `send_key`, `send_key_acked`, `send_text`, `send_line`, `run_command`, `mark`, `expect_*`, `content_since`, `wait_until_since` | **move** into `ConsoleIo`; `QemuSession` delegates, signatures unchanged |
| `sendkey.rs` token table | **stays**, becomes the private encoder of `MonitorSendkey` |
| `-debugcon stdio`, `-no-reboot`, `-display none` in the base command | **stay** with `x86_runner::qemu_command` |
| `-monitor unix:…` | **stays** in `spawn_capturing` (it is session control, not console) |
| The 8 `spawn_*` constructors | **stay**; each picks `Console::for_arch(Arch::current())` |
| All `tests/*.rs` | **unchanged** |

## Milestones

Every milestone ends with the `retro` skill's step-end report in the commit report. The evidence
log and friction log live in `plans/harness-console-channels-impl.md`.

### M0 — pin the behaviour
No production code changes. Characterisation that passes on the unchanged code and settles every
claim this plan leaves **`unverified`**:
- Record in the impl log: `cargo test -p tests-integration --lib -- --test-threads=1` reports
  68 passed, 0 failed on the base (Today, item 6).
- Settle the one-client monitor claim (Today, item 5): connect a second client to a running
  session's monitor socket and record whether it is served while the first is connected. The
  result decides whether `QemuControl` must be the single owner (M2 assumes it).
- Record the current x86_64 baseline: `cargo xtask test` and the x86_32 integration run both
  green on the base, so M2 and M3 have an oracle.
Gate: the three results written in the impl log with the commands and their output; no file
outside `plans/` changed.

### M1 — Put the crate's own unit tests in the gate
- `xtask`: the check stage that runs unit tests also runs
  `cargo test -p tests-integration --lib -- --test-threads=1` (the lib target needs no QEMU and
  no `ROSX_KERNEL_ELF`). The baseline is 68 passing tests (Today, item 6, pinned by M0); record the count after the
  stage lands in the impl log.
Gate: `cargo xtask check` green with the new stage visible; **deliberate failure proof**:
  temporarily break one assertion in `sendkey.rs`, observe the gate fail naming the stage,
  revert.
Commit: `Run the integration crate's own unit tests in the gate`

### M2 — `QemuControl` and the output channel
- New `control.rs` (`QemuControl`: lazy monitor connection, `send_command`, `quit`) and
  `console/mod.rs` with `OutputChannel` and `DebugconStdout`.
- `spawn_capturing` takes a `Console`; the stdout reader and `-serial none -parallel none`
  now come from `DebugconStdout`; `quit_qemu` goes through `QemuControl`.
- Unit tests: `DebugconStdout::qemu_args` equals exactly `["-serial", "none", "-parallel",
  "none"]`; `QemuControl` reports a clear error for a missing socket (existing
  `Monitor::connect_with_cap` is already testable with a temp path).
Gate: `cargo xtask check`; `cargo xtask test` (x86_64) and
  `ROSX_ARCH=x86_32 cargo test -p tests-integration -- --test-threads=1` (x86_32), both
  green. This is the oracle: any flag drift fails loudly.
Commit: `Move console capture and monitor ownership out of QemuSession`

### M3 — The key injector, `ConsoleIo` and the fake
- `console/keys.rs`: `KeyInjector`, `Delivery`, `InjectError`, `MonitorSendkey` (wraps
  `sendkey::token_for` and `QemuControl`; reports `Acked { 3, 500 ms }`).
- `console/io.rs`: `ConsoleIo` with the moved pacing logic; `QemuSession` delegates.
- Unit tests on a fake injector and a hand-fed `SharedOutput` (in `console/io.rs`'s
  `#[cfg(test)]`): characters arrive in order; a dropped keystroke is retried and the retry
  succeeds; exhausting the attempts panics naming the character and the attempt count;
  `Delivery::Direct` never waits for an echo; `run_command` re-sends until `done` holds and
  stops at `Unknown command`; `mark`/`content_since` window correctly across pushes; the
  monitor injector turns an unmappable character into the existing panic message.
Gate: as M2, plus the new tests visible in the M1 stage.
Commit: `Split key injection and console pacing out of QemuSession`

### M4 — Selection, documentation and recorded deferrals
- `Console::for_arch(Arch)` returns `(DebugconStdout, MonitorSendkey)` for both x86 arches;
  the eight constructors use it.
- `docs/architecture/boot-media-and-harness.md`: a short "Test console channels" paragraph and
  one invariant line (console output and keystrokes reach the harness only through
  `OutputChannel` / `KeyInjector`; x86 uses debugcon and monitor `sendkey`).
- `docs/todo/harness-uart-console.md` (trigger: the first riscv64 `QemuSession`, planned as
  M6 of `plans/riscv64-virt-port.md`, which deletes the file; content: Design 5 by reference to
  this plan) and `docs/decisions/harness-console-uart-for-x86.md`
  (`status: open`, `revisit-when:` an x86 serial console ships as a product feature, because
  the PS/2 path would then lose its only integration coverage unless a dedicated keyboard test
  set is kept).
Gate: `cargo xtask check` (including `cargo xtask decisions` listing the new records),
  then `cargo xtask test` for both arches.
Commit: `Select the test console per arch and record the UART follow-ups`

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head; the verdict comes from
the log files and belongs to that head.

## Risks

| # | Risk | Mitigation |
|---|------|------------|
| 1 | x86 sessions drift (flag order, lost output, shutdown hang) | The seams change who owns the code, not what runs; M2 and M3 gate on the full integration suite for both arches; arg vectors asserted exactly |
| 2 | The shared monitor connection is dropped or used twice | One owner (`QemuControl`); the injector only borrows it; M3's tests include the shutdown-after-keystrokes path via the fake control seam |
| 3 | UART output throughput: QEMU's serial model may pace transmit at the programmed baud rate, which could slow kernel logging in heavy tests | **Accepted by the maintainer (D3), then measured 2026-12-19 (Today item 11):** no baud pacing, 160 000 characters in 305 ms of guest time. Heavy-log tests on riscv64 still get measured in the port plan's M7. If it bites, the seam lets a platform keep a faster output channel and use the UART for input only; benchmarks stay on x86 |
| 4 | A one-implementation trait reads as speculative generality | Bounded by Design 6: a real caller exists, a unit-test seam is delivered now, and the second implementation is named and triggered |
| 5 | `qemu.rs` conflicts with the runner work | The runner plan landed (#222). The riscv64 port plan's M1 changes `headless_command` and the constructors (`BootMedium`), so this plan lands first; its own M0 checks that |
| 6 | The new gate stage lengthens `cargo xtask check` | The lib unit tests need no QEMU; measured in M1 and recorded |

## Verification matrix

| Command (cwd) | Proves |
|---|---|
| `cargo xtask check` (root) | the gate, now including `tests-integration --lib` (M1+) |
| `cargo test -p tests-integration --lib -- --test-threads=1` (root) | the unit tests, including the fake-console tests, in isolation |
| `cargo xtask test` (root) | x86_64 QEMU suite through the seams (M2-M4) |
| `ROSX_ARCH=x86_32 cargo test -p tests-integration -- --test-threads=1` (root, `ROSX_KERNEL_ELF` set) | x86_32 QEMU suite through the seams |
| `cargo xtask verify` (root) | merge evidence for the PR series (~40 min) — **`unverified`** until run at the final head |

The QEMU rows are **`unverified`** until the executor runs them on the final head; the
authoring session ran only the unit baseline (Today item 6) and the UART measurements (Today item 11).


### Interfaces summary
After M4 `tests-integration` gains `console::{OutputChannel, KeyInjector, Delivery,
InjectError, Console, ConsoleIo, DebugconStdout, MonitorSendkey}` and `control::QemuControl`.
`QemuSession`'s public methods, the `ROSX_*` environment variables, every test file, the
`x86-runner` API, xtask's user-facing commands, the kernel, `system`, the protocols and the
apps are unchanged. No ABI or wire change anywhere in this plan.

## Out of scope
- **`UartStdio` implementation and its `cat` wiring test** — `docs/todo/harness-uart-console.md`.
- **x86 on a UART** — `docs/decisions/harness-console-uart-for-x86.md`. Needs an x86 UART
  driver and a serial input daemon in the product; justified only as a real serial-console
  feature (no test-only surface).
- **Hybrid (debugcon out, UART in)** via a Unix-socket chardev — only if the decision above
  moves; not designed beyond Design 5's precondition note.
- **Keyboard-device injector (virtio-input + `sendkey`)** — rejected for the first RISC-V
  milestone (needs a driver and a decoder); the trait would take it unchanged.

## Refresh log (2026-12-19)

What the refresh changed, so a reader of the 2026-11-21 text can tell:
- Rebased on `main@d68d2c3`: every cited path moved under `arch/x86/` (PR #221) and every line
  number was re-read; the runner abstraction landed (PR #222), so the plan is now "after" it.
- Re-measured: the crate's unit baseline is 68 (was 42); call counts in Today item 8; the eight
  `QemuSession::spawn_*` constructors (the 2026-11-21 text said nine; `SharedSession::spawn` in
  `shared.rs` is a separate type and is not touched by M4).
- Added: Today item 11 (UART flow control and transmit speed, measured), the flag-ownership rule and the
  guest-decoder contract in Design 5, and the link to `plans/riscv64-virt-port.md` as the first
  production caller of the UART implementation.
- Unchanged: the two-seam design (D1), the stdio chardev (D2), the deferral of the UART
  implementation (D5), the four milestones and their gates.
