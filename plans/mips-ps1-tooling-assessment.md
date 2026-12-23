# MIPS / PlayStation 1 tooling assessment (2026-12-23)

Question: can RosX take a MIPS port toward the PS1, given Rust, LLVM and emulator support?

## Verdict

Go, aimed at the PS1's MIPS I directly, with PCSX-Redux as the test machine. A MIPS32 port on QEMU `malta` is not a useful stepping stone. The compiler needs a mitigation and a permanent audit: stock `rustc` miscompiles for MIPS I today.

## Measured

Toolchain `nightly-2026-10-03` (LLVM 23.1.1) unless stated. QEMU 8.2.2. PS1 emulator in the table below: Ubuntu 24.04 `libretro-beetle-psx` (a 2015 Beetle PSX snapshot), driven headless, running a Rust image in place of the BIOS. No real hardware.

| Item | Result |
| --- | --- |
| Targets | `mipsel-sony-psx` and `mipsel-unknown-none` (MIPS32r2) are tier 3; `-Zbuild-std` works |
| Built-in PS1 target | `max-atomic-width: 0`, so `kernel` and `usrlib` do not compile; `os = "psx"` also misses the apps' `cfg(target_os = "none")` dependencies |
| Custom MIPS I target with atomics on | `kernel` and all 52 apps build (with a stub `usrlib/src/arch/mips.rs`), but LLVM emits `ll`/`sc`, which MIPS I lacks |
| `ll` on the emulator | traps with Cause 11 (coprocessor unusable) |
| Load delay | wrong code: a load in a branch delay slot is consumed on the fall-through path |
| Same, latest `nightly` 2026-12-22 (LLVM 23.1.8) | unchanged |
| `-C llvm-args=-disable-mips-delay-filler` | no load-delay hits in the 51 user ELFs scanned; text+rodata +5.5% |
| HI/LO | 340+ places write HI/LO within two instructions of `mfhi`/`mflo`, which MIPS I forbids; effect on PS1 silicon not tested |
| `rfe` | LLVM's assembler rejects the mnemonic; `.word 0x42000010` works |
| Inline asm | needs `asm_experimental_arch`; `clobber_abi` is unsupported |
| PIE apps | link, but only part of the GOT has `R_MIPS_REL32` entries (`shell`: 184 local GOT slots, 89 relocations), and code derives `$gp` from `$t9` |
| Size, 51 apps, text+rodata | MIPS I 3487 KiB, i486 2251 KiB (+55%) |
| QEMU `malta`, `-cpu 24Kc` | Rust kernel boots; UART, `syscall` and timer interrupt work |
| QEMU fidelity | no R3000 CPU and no PS1 machine; `rfe` raises reserved instruction; load delay is not modelled |
| PS1 emulator | PRId `0x2`, load delay modelled, `syscall` + `rfe` round trip works |

## The miscompile

`core`'s `<char as Display>::fmt`, built by stock `rustc` for MIPS I:

```
beqz  $1, <unpadded path>
lw    $2, 0x0($4)        # delay slot
sltiu $1, $2, 0x80       # fall-through: reads $2 one instruction too early
```

Formatting `'é'` with `{:3}` while `$2` holds 0 gives `e9 20 20` on the emulator; correct output is `c3 a9 20 20`. The result depends on a stale register, so it can stay hidden in ordinary runs. The same sequence appears in `shell`, `ted` and `threads`.

Upstream LLVM is still fixing MIPS I hazards: <https://github.com/llvm/llvm-project/pull/254860> was open on 2026-12-23. It is not confirmed to cover this case.

## What a port needs

1. **Own target JSONs** (`os = "none"`, `cpu = mips1`), as the other ports have.
2. **Atomics**, split by side (see Atomics): `lower-atomic` for the kernel, `ll`/`sc` emulation for user space.
3. **Delay filler off** in every build, kernel, `core` and apps.
4. **A MIPS I ISA and hazard audit** in the gate, like `check-isa x86_32`: forbidden mnemonics, load delay, HI/LO.
5. **ELF loading.** Relocate the local GOT and set `$t9` at entry. This changes the `ElfArch` boundary.
6. **A new runner** for PCSX-Redux. The integration harness is QEMU-based.
7. **A memory budget.** The PS1 has 2 MiB. A RAM-resident ROM with today's app set does not fit, and 32-bit task stacks are 48 KiB each.

## Atomics

| Way | Effect |
| --- | --- |
| `-C passes=lower-atomic` | plain load/op/store, no `ll`/`sc`, no exception, no source change. Sound only where nothing can interrupt the sequence |
| `ll`/`sc` emulated in the exception handler | no source change, sound under preemption, one trap per `ll` and per `sc` |
| `atomic-cas: false` plus our own CAS and `fetch_*` | `kernel` fails to compile (9 errors) until call sites change; `portable-atomic` is out for `kernel` |
| `__sync_*` libcalls we implement | not available: LLVM 23 emits `ll`/`sc` inline for `mips1` |

Choice to get it working: `lower-atomic` for the kernel target, emulation for user space. The kernel runs with IF=0 on one core, so its sequences cannot be interrupted; a read-modify-write added where interrupts are on would be a silent race. With the flag, `kernel`, `core` and `alloc` hold no `ll`/`sc`. User tasks are preempted and share a heap lock, so `lower-atomic` is wrong there. The workspace configures no LTO; recheck the flag if that changes.

## PCSX-Redux (measured 2026-12-23)

Official Linux AppImage, build `b9df8e0d`, from `distrib.app`, run here without a display with its bundled OpenBIOS:

```
pcsx-redux -cli -testmode -interpreter -bios openbios.bin -loadexe <image>.ps-exe -run
```

- A byte written to `0x1f802080` appears on stdout; a halfword written to `0x1f802082` ends the run with that exit code.
- A Rust PS-EXE boots, reports and exits in about 0.7 s, under `-interpreter` and `-dynarec` alike.
- Both model the load delay: the miscompile reproduces (exit 3) and disappears with the delay filler off (exit 0).
- `ll` traps with Cause 11, as on Beetle.
- It has `-gdb` and `-gdb-port` (seen in the source, not exercised).
- The emulator is GPL-2.0. OpenBIOS ships in the AppImage and its source is in `pcsx-redux/nugget`; that license was not read.

## Development memory: 8 MiB

`pcsx-redux -8mb` gives the guest 8 MiB (measured with both CPU cores: 7 of 7 one-MiB probes above the first MiB keep their value, against 2 under `-2mb`). Retail consoles have 2 MiB, so this is a development setting. Size RAM at boot with an aliasing probe: under 2 MiB, writes above it silently land lower, and `RAM_SIZE` read `0xb88` in both runs.

8 MiB is not enough for the ROM as the apps link today. The 38 apps of the riscv64 roster, which the ROM packs as they are on disk:

| Build | Bytes |
| --- | --- |
| as linked (64 KiB max page size, delay filler on, unstripped) | 7,833,748 |
| 4 KiB max page size, filler off, unstripped | 5,845,584 |
| 4 KiB max page size, filler off, stripped | 2,979,488 |

So pass `-zmax-page-size=4096` and strip from the start. The ramfs unpack holds a second copy of most apps until `init` releases the ROM. Neither a stripped app nor a full boot has been run.

## Not verified

- Real PS1 hardware, including its behaviour on `ll`.
- The HI/LO effect on silicon or any emulator.
- Hazards other than load delay and HI/LO, such as COP0 and GTE.
- Emulation of `ll`/`sc`: the trap is measured, the handler is not written.
- A linked MIPS I kernel with an arch crate, and a MIPS PIE app actually loaded and run.
- Keyboard-style input into the guest for the harness.

## Next spikes

1. Load and run one relocated PIE app under PCSX-Redux.
2. Write the `ll`/`sc` handler and measure its cost.
3. Find the input path for the harness.
4. Report the miscompile upstream with the three-instruction case (needs the maintainer's say-so).
