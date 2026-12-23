# MIPS / PlayStation 1 tooling assessment (2026-12-23)

Question: can RosX take a MIPS port toward the PS1, given Rust, LLVM and emulator support?

## Verdict

Go, aimed at the PS1's MIPS I directly, with a PS1 emulator as the test machine. A MIPS32 port on QEMU `malta` is not a useful stepping stone. The compiler needs a mitigation and a permanent audit: stock `rustc` miscompiles for MIPS I today.

## Measured

Toolchain `nightly-2026-10-03` (LLVM 23.1.1) unless stated. QEMU 8.2.2. Emulator: Ubuntu 24.04 `libretro-beetle-psx` (a 2015 Beetle PSX snapshot), driven headless, running a Rust image in place of the BIOS. No real hardware.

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
2. **Atomics.** Either emulate `ll`/`sc` in the exception handler (no source change, a trap per atomic update), or set `atomic-cas: false` and replace CAS and `fetch_*` in `kernel` and `usrlib`. `portable-atomic` is out for `kernel`.
3. **Delay filler off** in every build, kernel, `core` and apps.
4. **A MIPS I ISA and hazard audit** in the gate, like `check-isa x86_32`: forbidden mnemonics, load delay, HI/LO.
5. **ELF loading.** Relocate the local GOT and set `$t9` at entry. This changes the `ElfArch` boundary.
6. **A new runner and harness console.** The integration harness is QEMU-based.
7. **A memory budget.** The PS1 has 2 MiB. A RAM-resident ROM with today's app set does not fit, and 32-bit task stacks are 48 KiB each.

## Not verified

- Real PS1 hardware.
- DuckStation, PCSX-Redux (including OpenBIOS and its GDB server) and MAME. One of these, or a newer Beetle core, has to provide a console channel for the harness.
- The HI/LO effect on silicon or any emulator.
- Hazards other than load delay and HI/LO, such as COP0 and GTE.
- A linked MIPS I kernel with an arch crate, and a MIPS PIE app actually loaded and run.

## Next spikes

1. Pick the harness emulator: it needs headless runs, a text output channel and a freely licensed BIOS or direct image load.
2. Load and run one relocated PIE app on it.
3. Report the miscompile upstream with the three-instruction case (needs the maintainer's say-so).
