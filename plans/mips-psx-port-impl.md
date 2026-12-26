# MIPS I PlayStation port — implementation evidence log

Parent document: `plans/mips-psx-port.md`. Base: `main@2f125ef`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64 (Ubuntu 26.04.1), 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02), pinned `nightly-2026-10-03` with `rust-src` + `llvm-tools-preview`. Emulator: PCSX-Redux `b9df8e0d` (Linux x86_64 AppImage, sha256 `45e1a81c93cc213f7ff6d019543944ccb97b0f9172163fe22191fb130c6a9cdc`), run headless with `-interpreter -8mb` and the bundled `openbios.bin`. All spike work lives outside the repo in `/home/ghisi/tmp/opencode/psx-m0/`; the verdict lines below are the durable evidence.

## Decisions taken

- **ll/sc are dispatched by opcode alone on the pinned emulator.** `psxLSCz` (psxinterpreter.cc:1413) is `copUsable((code>>26)&3)` — it distinguishes `ll`/`sc` by the opcode field (bits 31-26), not the funct field (bits 5-0). The spike's first encodings put the funct in bits 15-0 (the offset field), so the handler's funct checks never matched. Fixed encodings: `ll` = `0xc4880000`, `sc` = `0xe4880000` (offset 0); the funct checks are removed from `_h_ll`/`_h_sc`. Code that must keep this true: `spike/src/handler.S`.
- **The exception prologue uses `$k0` as the save-area base, never a live register.** The first prologue built the base into `$t0` (`lui`/`ori`) *before* saving `$t0`, so `sw $t0, 32($t0)` stored the base address instead of the live `$t0` — exactly the `word=0x80015cd0` a stale `sc` stored. `$at` cannot be sacrificed (LLVM allocates `$1` as normal scratch in the Rust output). `$k0`/`$k1` are the reserved scratch registers: Cause/EPC stay readable from cop0 `$13`/`$14` and are reloaded with `mfc0` after the saves, so no live register is clobbered before being stored. Code that must keep this true: `spike/src/handler.S` prologue.
- **Hand-written asm carries its own load-delay nops.** The pinned interpreter cancels a pending load when its destination is written, and `-disable-mips-delay-filler` is off for hand asm, so every `lw`/load in `handler.S` is followed by a `nop` before the destination is read or written. The Rust/LLVM side is scheduled correctly by the compiler. Code that must keep this true: `spike/src/handler.S` (audited: `boot.S` has no memory loads; `common.rs` is pure Rust with `read/write_volatile`).
- **SIO1 Raw mode is selected only by the settings file, as an integer, and only outside safe mode.** Two independent facts: (1) `-safe`, `-testmode` and `-cli` all set safe mode (arguments.cc:62), and safe mode makes `UI::loadSettings` skip `pcsx.json` entirely — so a spike that needs SIO1 config must run `-no-ui` (headless TUI, no safe mode). (2) `SIO1Mode` deserializes from its **integer** (`Raw` = `1`); the string `"Raw"` throws in nlohmann `get<enum>` and the per-setting `try/catch{reset()}` falls it back to `Protobuf`. Working config: `{"emulator":{"Debug":{"SIO1Mode":1,"SIO1Server":true,"SIO1ServerPort":45761}}}`. Code that must keep this true: `spike/run_spikes.sh` (spike2 case) and the M3/M4 SIO1 driver + harness.
- **The kernel's IF=0 invariant is what makes lowered atomics safe; the audit confirms no RMW atomic runs with interrupts on.** See the M0 audit below. Code that must keep this true: the psx port's `Cpu` and interrupt entry/exit asm (M2 obligation).
- **I_STAT clear is write-1-to-KEEP, calibrated at runtime.** The interrupt status register at `0x1f801070` keeps a bit when 1 is written and clears it when 0 is written (the inverse of the usual write-1-to-clear); the spike calibrates `_istat_invert=1` rather than assuming. Root counter 2 ticks in mode `0x25A` (RcIrqRegenerate) at ~100 Hz. Code that must keep this true: the M2 interrupt controller.
- **The M0 ELF test pins today's GOT behaviour and lives entirely in `#[cfg(test)]`.** The loader must not act on `DT_MIPS_LOCAL_GOTNO`/`DT_MIPS_GOTSYM` until M3, so those tags are test-module constants, not production ones (a production const would be dead code and fail `check-style`). The test's fixture builder mirrors `build_elf32_with_rel` and uses the existing `unsafe write_at` helper in one `unsafe` block; the `unsafe` ratchet rose 384→385 with a decision record (`docs/decisions/gate-baseline-unsafe-raised-2026-12-26.md`), per the 2026-12-25 precedent for the RELA-gap pin test. Code that must keep this true: `kernel/src/elf/mod.rs` tests; M3 flips the behaviour and the test with it.
- **No plain comments were added to `kernel/src/elf/mod.rs`.** The `comments` baseline ratchets down only; the explanation lives in assertion messages (strings) and here. Code that must keep this true: any future edit to the ELF tests.

## Milestones

### M0 — pin the behaviour

Every **Unverified:** claim from the plan is settled by a spike on the pinned PCSX-Redux `b9df8e0d`, or turned into a finding below. No real hardware; all claims are emulator claims.

#### Spikes

**Spike 1 — boot, debug output, exit code. PASS.** A minimal kernel boots under OpenBIOS, prints to `0x1f802080`, and exits through `0x1f802082`.
```
Hijacked shell, loading spike.ps-exe...
Successful: new PC = 80010000...
SPIKE-1 hello, exit 0
```

**Spike 2 — SIO1 Raw mode headless, echo both ways over TCP. PASS.** The guest polls `SR_RXRDY`, echoes the peer's 16 bytes plus a one-shot greeting; the TCP client sends 16 bytes and verifies the echo. Run with `-no-ui` (safe mode would skip the config) and integer `SIO1Mode:1`.
```
CLIENT: connected to 127.0.0.1:45761
CLIENT: sent b'0123456789ABCDEF'
CLIENT: received b'S2\n0123456789ABCDEF'
CLIENT: echo-present=True greeting-present=True verdict=PASS
```
Guest side: `SPIKE-2 echoed 16 bytes`, then `PSX software requested an exit with code 0`. Two guest bugs were fixed to get here: the greeting `"S2\n"` had been incrementing the same `echoed` counter as the payload-echo budget (so the guest sent 3+13=16 bytes while the client waited for 19), and the client's display check used a literal `b'S2\\n'` while its `ok` check used a real newline. The client's echo verdict is the evidence; the emulator is killed once the client is done (no `-testmode` auto-quit under `-no-ui`).

**Spike 3 — a ~4 MB PS-EXE with the ROM behind `.bss` loads and reads it. PASS.** The kernel segment loads at `0x80010000`, `.bss` zero-fills, and the 4 MiB ROM sits at the next boundary; the kernel reads it back block by block.
```
SPIKE-3 rom behind .bss
rom_base=80014000 size=00400000
SPIKE-3 verified 1023 blocks, exit 0
```

**Spike 4 — a stripped PIE, relocated by hand code (local GOT + `R_MIPS_REL32`), runs and prints. PASS.** This settles both "a relocated PIE app runs" and "a stripped PIE loads and runs". The hand relocation reads the dynamic facts, rebases the local GOT and applies the REL32 slots; the app's PIC entry computes `$gp` from `$t9`, so a running app also confirms the `$t9` entry convention the kernel will use in M3.
```
SPIKE-4 hand-relocated stripped PIE
entry=000003b8 phnum=6 phentsize=32
base=80027828
pltgot=000034d0 local_gotno=45 rel_off=000030c4 rel_size=96
applied 12 REL32 slots
jumping to app
APP ok r=133 t=deadb002 c=42
```

**Spike 5 — exception takeover, `syscall`+`rfe`, `sc` cause, one `ll`/`sc` pair, root counter 2, SIO IRQ 8. PASS (all six phases, exit 0).** The handler takes over the vector at `0x80000080`, saves the frame, dispatches `syscall` (number in `$v0`, result in `$v0`), emulates `ll`/`sc` on Coprocessor Unusable, counts root-counter-2 ticks, and delivers SIO1 IRQ 8.
```
syscall: v0=42 count=1 exc=1
ll/sc hit: ok=1 word=0x12345679 exc=3
ll/sc miss: ok=0 word=0xaaaaaaaa
counter 2: 5 ticks at ~100 Hz
sio irq8: 1
SPIKE-5 all checks passed
```
`exc` is the per-type exception counter (`syscall` exc=1, `ll`/`sc` exc=3); `sc` traps to the same handler as `ll`, settling "sc traps like ll". Boot status observed: `0x40000000` BEV=0 IE=0 IM2=0, `I_STAT=0x1` (VBLANK pending), CPU Interpreted, `new PC = 80010000`. This settles the interrupt-controller claim (`I_STAT`/`I_MASK`/SR IM2, root counter 2, SIO1 registers) behaving as the PCSX-Redux source says, with the two runtime calibrations recorded in Decisions (I_STAT write-1-to-KEEP, counter mode `0x25A`).

**CI `ubuntu-latest` can run the AppImage binary. PASS (settled on this host, which is the same Ubuntu release as the runner image).** The binary's `DT_NEEDED` resolves to base-system libs only — `libX11.so.6`, `libxcb.so.1`, `libfreetype.so.6`, `libz.so.1`, glibc — everything else is bundled in `usr/lib` via `RUNPATH $ORIGIN/../lib`. This host is Ubuntu 26.04.1, the same release as `ubuntu-latest` (26.04, image 20261214), and the binary runs headless from a stripped environment:
```
env -i HOME=/tmp/cihome PATH=/usr/bin:/bin .../pcsx-redux --version
{ "version": "b9df8e0d", "changeset": "b9df8e0da3182ef31252c835acc561cc98d7d82a", ... }
```
M1's CI job adds `unzip` + `--appimage-extract` (both on the image) and sha256-checks the download. Evidence: `transcripts/ci-compat.log` (scratch).

#### Kernel read-modify-write atomic audit

The plan's claim: *no kernel read-modify-write atomic runs with interrupts on.* The authoritative model (`docs/architecture/scheduling-and-interrupts.md`): **kernel code runs with IF=0 except idle `hlt` and the user-return boundaries.** Tasks — including the kernel-hosted `kstatsd`/`kpiped` daemons — run with IF=0; the only IF=1 windows are the idle `hlt` loop and the user return (`iretd`/`SFMASK`), and neither executes a kernel RMW atomic. On one core with IF=0 a lowered (load-op-store) RMW cannot be interrupted by a handler touching the same word, so `-C passes=lower-atomic` is safe.

Production RMW sites (every `fetch_*`/`compare_exchange`/`swap` under `kernel/src`, test doubles excluded):

| Site | Atomic | IF context | Why safe |
|---|---|---|---|
| `irq_guard.rs:52,67,90` | `depth.fetch_add`, `trip_budget.compare_exchange`, `depth.fetch_sub` | IF=0 | `acquire()`'s `fetch_add` runs at the caller's IF; callers are kernel code (IF=0). `Drop::fetch_sub` runs before `IrqMask` restores IF, i.e. still masked. The `enables`/`disables` counters are test-only `StubCpu`. |
| `memory/free_list_allocator.rs:93` | `BAD_FREE_COUNT.fetch_add` | IF=0 | diagnostic bad-free counter; the allocator's windows hold a `mask_interrupts` guard. |
| `memory/memory_manager.rs:69` | `BOOTSTRAPPED.swap` | IF=0 | bootstrap-once flag, set during boot. |
| `rom.rs:37,61` | `state.compare_exchange` (HELD→MAPPED, MAPPED→RELEASED) | IF=0 | ROM state transitions from the syscall/boot path. |
| `task.rs:88` | `NEXT_GROUP_ID.fetch_add` | IF=0 | group-id counter at task creation. |
| `once.rs:38,54,178` | `state.compare_exchange`, `runs.fetch_add` | IF=0 | lazy-init state machine. |

The specifically-named subsystems carry **no RMW atomic of their own**: `kstatsd.rs` and `kpiped.rs` contain no `Atomic`/`fetch_*`/`compare_exchange`/`swap` (kstatsd's only touch is the `PROCESS_TABLE_SECTION` `IrqCell`, whose depth counters are the `irq_guard` rows above), and `idle_entry` is an `enable_interrupts(); halt()` loop with no atomics. Test-only RMW sites (`platform/interrupt.rs` `OP_COUNT`/`MockController`, `scheduler/scheduler.rs` `FakeTaskManager`, `kernel_services.rs` `RecordingResched`) are all under `#[cfg(test)]` and do not run in the kernel. **Conclusion: the claim holds; lowering atomics is safe for the psx port under the IF=0 invariant.** The psx port must keep IF=0 (M2 obligation).

#### Rebase of the plan's facts on the merged PRs

The plan was written against `main@2f125ef`; three PRs have since merged and the plan's facts are rebased on them here.

- **#251 (riscv32 port on QEMU virt), merged `2f3b2469`.** Adds a second non-x86 port with 32-bit mechanisms. The plan already leans on it ("Time is held in 32-bit words, as the riscv32 port does"); the psx port follows the riscv32 shape for the trap frame, two-word tick state and `DT_RELA`/`DT_REL` relocation path. `runner-core`'s `PlatformRunner` still exposes `qemu_command` (lib.rs:93) — the plan's M1 rename to `emulator_command` plus a `prepare()` default is still pending, as written. `xtask` build/run now list `x86_64|x86_32|riscv64|riscv32`; M1 adds `psx`.
- **#245 (user entry at `_start`), merged `055c5d03`.** `usrlib/src/runtime.rs:26` is now `pub extern "C" fn _start(argc, argv) -> !`; programs enter at `_start`, threads at `thread_start`. The psx port's M3 user-entry path implements this convention (the loader hands the entry to the task; spike4 confirms the relocated image runs from its entry).
- **#247 (`MemoryModel` on `Platform`), merged.** `Platform::Memory: MemoryModel + 'static` exists (platform.rs:13) with `memory/flat`, and `check-modes` gates it. The psx port implements `MemoryModel` via `Platform::Memory` (the plan's aliasing-probe RAM size fits the flat model); `kernel/` names no implementation and holds no `cfg(feature`.

No plan fact is invalidated by the merges; each is confirmed or refined above.

#### ELF unit tests (`kernel/src/elf`)

- **New:** `load_into32_keeps_the_mips_local_got_unchanged` — an ELF32 MIPS PIE whose dynamic block carries `DT_MIPS_LOCAL_GOTNO` and `DT_MIPS_GOTSYM` alongside zero `DT_REL`/`DT_RELSZ`. It pins that the loader copies the GOT verbatim (`dst == elf`), raises no relocation (`mock.calls().is_empty()`), and leaves the GOT words at their pre-relocation values. M3 flips this by rebiasing the local GOT entries against the load base; the test flips with it. The `DT_MIPS_*` tags are test-module constants because the loader must not act on them yet.
- **Kept:** the `REL` path test `load_into32_applies_relocations_against_the_destination` is unchanged and still green.

#### Gate

- `cargo test -p kernel -- --test-threads=1`: **856 passed, 0 failed** (the new ELF test included).
- `cargo xtask check`: **PASS** (suite `m0-check`, exit 0). The `unsafe` ratchet rose 384→385 for the test fixture builder, recorded in `docs/decisions/gate-baseline-unsafe-raised-2026-12-26.md`.

New `unsafe` token (recorded per `record-unsafe-or-baseline-raise`):

- `kernel/src/elf/mod.rs:1099` — the M0 `DT_MIPS_LOCAL_GOTNO` pin test's fixture builder writes the synthetic ELF32 header, program headers, dynamic table and GOT words through the loader's existing `unsafe write_at` helper inside one `unsafe` block in `#[cfg(test)]` code, mirroring `build_elf32_with_rel`. Test code gets no exemption from the unsafe rule.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict. _(filled at V)_

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | ll/sc encodings put funct in bits 15-0 (the offset field); psxLSCz dispatches on opcode only, so the handler's funct checks never matched | MISSING-FACT | 2 rounds
M0 | exception prologue built the save-area base into $t0 before saving $t0, so sc stored the base address not the live $t0 | TASK | 1 round
M0 | hand asm needed an explicit nop after every load; the pinned interpreter cancels pending loads on destination writes | MISSING-FACT | 1 round
M0 | spike2 greeting incremented the payload-echo counter, so the guest sent 16 bytes while the client waited for 19 | TASK | 1 round
M0 | PCSX-Redux ignored portable/pcsx.json: -cli and -testmode both enable safe mode, which skips the settings file entirely | MISSING-FACT | 3 rounds
M0 | SIO1Mode deserializes from its integer (Raw=1); the string "Raw" throws and the per-setting catch resets it to Protobuf | MISSING-FACT | 1 round
M0 | I_STAT clear is write-1-to-KEEP, the inverse of write-1-to-clear; had to calibrate _istat_invert at runtime | MISSING-FACT | 1 round
M0 | root counter 2 needed tick mode 0x25A (RcIrqRegenerate), not the obvious mode | MISSING-FACT | 1 round
M0 | LLVM hoisted a volatile MMIO read; had to use read_volatile/write_volatile, not plain deref | ENV-TRAP | 1 round
M0 | llvm-objdump -d elides nops without -z, hiding delay slots in the disassembly | ENV-TRAP | 1 round
M0 | .bss layout shifts on every rebuild; had to re-run llvm-nm on the fresh ELF before reasoning about addresses | ENV-TRAP | 1 round
M0 | llvm-as in the pinned toolchain is the LLVM IR assembler, not the MC assembler; no mips .S assembler in the toolchain | ENV-TRAP | 1 round
M0 | spike runner used `return` at script top-level (not in a function); had to be `exit` | ENV-TRAP | 0
M0 | suite.sh needs --no-quiet before the suite name, not after; after it lands in the command and the quiet-host awk path fires | ENV-TRAP | 1 round
M0 | first draft of the ELF test added plain // comments; the comments baseline ratchets down only, so they had to go (explanation moved to assertion messages) | UNGUARDED | 1 round
M0 | new ELF fixture builder added one unsafe token (write_at), tripping the unsafe ratchet 384->385; raised with a decision record per the 2026-12-25 precedent | TASK | 0
M0 | the impl log written by the write tool lacked the final newline; check-style caught it at the pre-commit gate (known recurring trap, 15 plans in recurrence.sh, ledger rule since 2026-12-16 — the gate worked as designed, no new lesson) | ENV-TRAP | one gate round-trip
