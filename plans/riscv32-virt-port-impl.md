# RISC-V 32 port on QEMU virt — implementation evidence log

Parent document: `plans/riscv32-virt-port.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **The M0 gate's "settled or turned into a stop" is read against the milestones that own each measurement.** Three **Unverified:** claims are runtime properties of the full kernel that M0's probes cannot measure, and the plan itself assigns their measurement: the `STACK_WORDS` sufficiency (M2 gate: silent stack-watermark tripwire; M3: peak-memory and watermark measurement), the ROM size on this target (M3: "measure the riscv32 ROM-size constant from a real run"), and which shared integration suites pass (M3: the classification of every test file). Each is recorded below with the check that pins it; none is a stop. Every other claim is settled by the M0 probe or spike. Flagged for the maintainer at review.
- **The real-app relocation probe needed a temporary local edit, reverted after recording.** `usrlib/src/arch/mod.rs` has no `riscv32` module today (M2 ships `usrlib/src/arch/riscv32.rs`), so no repo app compiled for the riscv32 user target. The probe added one temporary `#[cfg(target_arch = "riscv32")]` line reusing `riscv64.rs` — its `raw_syscall` is width-independent (register asm, `usize`) and compiled unchanged — built `echo`, recorded the relocations, and reverted the line. The tree carries no usrlib change from M0. M2 must re-observe the relocation shape on the real app once `usrlib/src/arch/riscv32.rs` exists.
- **Spike stdin injection needs a delay; immediate EOF delivers nothing.** `echo -n X | qemu … -serial stdio` ran the spike to its 300-tick timeout with `bytes 0` (run 1); `(sleep 1; printf 'X'; sleep 8) | qemu …` delivered the byte and the UART interrupt fired (run 2). Recorded as a harness fact for M3's console work: the injector must keep stdin open past the guest's UART setup.
- **A trivial PIE binary emits no relocations at all.** The first `uprobe` (a spin loop) linked with an empty `.rela` — the optimizer folded the whole program away. Realistic content (a function-pointer table and a `&str` reference kept alive through `black_box`) produced the shape the real app shows. The relocation facts were then confirmed on the real `echo` app, not the probe alone.
- **`sbi_get_version` (EID `0x10`) returns `0` in `a0` on this firmware too** — the same anomaly the riscv64 M0 spike recorded; the DBCN probe (`0x44434E43`) returns `-2` (`NOT_SUPPORTED`), consistent with the legacy-putchar console decision. Neither affects the console or timer facts below.
- **M1 widens the `usrlib` cfg gate instead of waiting for M2's `usrlib/src/arch/riscv32.rs`.** The M1 gate requires `cargo xtask build riscv32` to build the kernel ELF *and the ROM*, and the ROM packs the riscv roster — but no repo app compiles for the riscv32 user target until usrlib has a riscv32 module. `usrlib/src/arch/riscv64.rs` is width-independent (register asm, `usize`; the M0 probe proved it compiles unchanged for riscv32), so M1 extends the gate in `usrlib/src/arch/mod.rs` to `any(target_arch = "riscv32", target_arch = "riscv64")` reusing `riscv64.rs`; the whole 36-app roster then builds as `ELF 32-bit LSB pie executable, UCB RISC-V, RVC, soft-float ABI`. This is the same kind of register-width cfg widening M1 does in `riscv-generic`, and it changes no syscall ABI (same `ebreak`, same registers). M2 still owns `usrlib/src/arch/riscv32.rs` per the plan's copy-first rule: it creates the file when a 32-bit-specific stub is needed, or keeps the shared gate if the stub stays identical.
- **M2 ships `usrlib/src/arch/riscv32.rs` as a literal copy, superseding M1's shared-gate interim.** The stub stayed identical (the `ebreak` syscall edge and its `usize` registers are width-neutral; the whole roster builds and the shell runs through it), but the plan's layout and the copy-first doctrine both name the file, and the repo already duplicates `x86_64.rs`/`x86_32.rs` the same way. `usrlib/src/arch/mod.rs` now gates `riscv64.rs` and `riscv32.rs` separately; M1's `any(...)` widening is gone. The shared-gate option recorded above stays the fallback if a future port needs no divergence at all.
- **M1 design-review invariants (docs-for.sh on the M1 tree), each with the code that keeps it true.** `kernel/` stays platform-agnostic and depends only on `system` — the riscv32 crate depends on `kernel`, never the reverse, and M1 touches no kernel file (the ELF32-`RELA` loader change is M2's). Hardware access stays in the arch crate and `riscv-generic` (`main.rs`, `virt.rs`, `sbi.rs`, `csr.rs`); the kernel sees only `KernelOutput` and `MemoryBlocks`. The `arch-rules.txt` row for `riscv32` is copied from `riscv64`'s and the crate's actual dependencies (`system`, `kernel`, `riscv-generic`) are a subset — no new dependency arrow; `check-arch` enforces it. `init.cfg` is copied unchanged from riscv64's and M1's kernel does not read it (it validates the ROM and halts); the boot-plan invariant is untouched. No `system`/`protocol/*` file changes, so no ABI or wire change; the x86 ports and the 486 floor are untouched. `HAZARD_ROOTS` gains `arch/riscv/riscv32/`, so the port can never grow an `AtomicU64`/`f32`/`f64` token; the plan's "no `AtomicU64` anywhere on this port" is gate-enforced from M1 on.

## Milestones

### M0 — pin the behaviour

**Edits (the repo).**

- `kernel/src/elf/mod.rs`: the builder `build_elf32_with_rela_only` and the test `elf32_a_rela_only_table_is_left_unrelocated_today` — an ELF32 image whose dynamic table carries only `DT_RELA`/`DT_RELASZ` (tags 7/8, via the existing `DT_RELA`/`DT_RELASZ` constants) pointing at one 12-byte `R_RISCV_RELATIVE` entry; today `apply_relocations32` reads `DT_REL`/`DT_RELSZ` only, so the test asserts zero relocation calls. **M2 flips this test** when the loader learns ELF32 `DT_RELA`. The existing `REL` path keeps its test (`load_into32_applies_relocations_against_the_destination`), untouched.
- `xtask/style-baseline.txt`: kernel `unsafe` 382 → 383, with `docs/decisions/gate-baseline-unsafe-raised-2026-12-25.md` (recorded below).
- No other repo file changed. The spike, the toolchain probes and the real-app build all live in the scratch directory `/home/ghisi/tmp/opencode/riscv32-m0/` (not committed).

**New `unsafe` token (recorded per `record-unsafe-or-baseline-raise`).**

- `kernel/src/elf/mod.rs:923` — the `unsafe` block in the test builder `build_elf32_with_rela_only`, which writes the synthetic ELF32 header, program headers and dynamic table through the loader's existing `write_at` helper; it mirrors the existing `build_elf32_with_rel` builder. Test code gets no exemption.

**Toolchain probe (scratch crate, the repo's real build flags).**

The exact target JSONs (kernel = the repo's `rosx-riscv32.json` shape, user adds the PIE keys; both recorded here as the plan requires):

```json
{
    "arch": "riscv32",
    "llvm-target": "riscv32",
    "data-layout": "e-m:e-p:32:32-i64:64-n32-S128",
    "target-endian": "little",
    "target-pointer-width": 32,
    "target-c-int-width": 32,
    "os": "none",
    "executables": true,
    "linker-flavor": "ld.lld",
    "linker": "rust-lld",
    "panic-strategy": "abort",
    "features": "+m,+a,+c",
    "code-model": "medium",
    "max-atomic-width": 32,
    "llvm-abiname": "ilp32",
    "crt-objects-fallback": "false"
}
```

The user JSON is the same plus `"relocation-model": "pic"` and `"position-independent-executables": true`.

- Kernel-shaped binary (`kprobe`: `no_std`, `global_asm!` entry, `AtomicU32`, `alloc::Vec` over a bump `#[global_allocator]`, linker script at `0x80200000`, `build.rs` emitting `-T<link.ld>` like `arch/riscv/riscv64/build.rs`). Command, from the crate directory:

  ```
  cargo build --release --target ../kernel.json -Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec
  ```

  Result: `core`, `alloc` and `compiler_builtins` build; the binary links — `file` reports **`ELF 32-bit LSB executable, UCB RISC-V, RVC, soft-float ABI, version 1 (SYSV), statically linked`**.
- User-shaped binary (`uprobe`: PIE, the repo's `[target.*-user]` rustflags shape `-C link-arg=-Tlinker.ld -C link-arg=--pie` plus a `-L` for the script, mirroring `usrlib/build.rs`'s `rustc-link-search`; `linker.ld` is a copy of `usrlib/linker.ld`). Result: **`ELF 32-bit LSB pie executable, UCB RISC-V, RVC, soft-float ABI, static-pie linked`**.
- Toolchain: the repo's pinned `nightly-2026-10-03` (rustc 1.101.0-nightly, 0abfedbc7, 2026-10-02), `rust-src` + `llvm-tools-preview` components.

**QEMU.** `qemu-system-riscv32` and `qemu-system-riscv64` were **already installed** — no `qemu-system-misc` install was needed: **QEMU 10.2.1** (Debian `1:10.2.1+ds-1ubuntu3.4`). The OpenSBI banner from the spike run: **OpenSBI v1.8**, Platform `riscv-virtio,qemu`, Runtime SBI Version **3.0**, timer `aclint-mtimer @ 10000000Hz`, console `uart8250`, Boot HART Base ISA **`rv32imafdch`**, extensions `sstc,zicntr,zihpm,zicboz,zicbom,sdtrig,svadu`, `MIDELEG 0x00001666`, **`MEDELEG 0x00f4b509`** (bit 3 set — `ebreak` delegated), `Domain0 Next Address 0x80200000`, `Next Arg1 0x8fe00000`, `Next Mode S-mode`.

**Spike (throw-away, `/home/ghisi/tmp/opencode/riscv32-m0/spike`, not committed).** Linked at `0x80200000` with a 32 KiB stack; run:

```
(sleep 1; printf 'X'; sleep 8) | timeout 60 qemu-system-riscv32 -machine virt -cpu rv32 -smp 1 -m 256M \
  -display none -serial stdio -kernel target/kernel/release/riscv32-spike -initrd <64-byte file> -no-reboot
```

Full transcript: `/home/ghisi/tmp/opencode/riscv32-m0/spike-run2.log` (run 1, the immediate-EOF injection, is `spike-run1.log`). Exit 0 (SBI SRST with `-no-reboot`). Load-bearing lines:

```
a0 hartid: : 0x00000000 a1 fdt: : 0x8fe00000 sstatus: : 0x80006000
[SPIKE] sstatus.SIE at entry: 0
[SPIKE] timebase-frequency found at depth : 2 value 10000000
[SPIKE] isa: : rv32imafdch_zic64b_zicbom_zicbop_zicboz_ziccamoa_ziccif_zicclsm_ziccrse_zicntr_zicsr_zifencei_zihintntl_zihintpause_zihpm_zmmul_za64rs_zaamo_zalrsc_zawrs_zfa_zca_zcf_zcd_zba_zbb_zbc_zbs_sdtrig_shcounterenw_shgatpa_shtvala_shvsatpa_shvstvala_shvstvecd_ssccptr_sscounterenw_ssstrict_sstc_sstvala_sstvecd_ssu64xl_svadu_svvptc
[SPIKE]   prop linux,initrd-end len 8
chosen : linux,initrd-end (len 8): 0x0000000088200040
[SPIKE]   prop linux,initrd-start len 8
chosen : linux,initrd-start (len 8): 0x0000000088200000
sbi spec: : 0x00000000 dcnp probe: : 0xfffffffe
rdtime direct (timeh/time): : 0x00000000/0x000ae0ec retry loop: : 0x00000000000b027a
[T] enter scause 0x00000003 sepc 0x80201b44 stval 0x80201b44
[T] enter scause 0x00000003 sepc 0x80201b48 stval 0x80201b48
ebreak1 (norvc): scause=: 0x00000003 len=: 4 ebreak2 (c.ebreak): scause=: 0x00000003 len=: 2
[T] enter scause 0x80000005 sepc 0x802020c6 stval 0x00000000
[H] timer rearm next 0x00000000000d6a24 rc 0x00000000
[SPIKE] first arm next 0x00000000000d8fb5 rc 0x00000000
[SPIKE] uart irq: claimed 10 byte='X'
[X] exit at iterations 86 ticks 86 bytes 1
ticks: : 86 bytes: : 1 last: : X traps: : 89
```

Facts settled:

- **Load address:** `0x80200000` boots under `-machine virt -cpu rv32` with the built-in OpenSBI and the `-kernel` ELF path (OpenSBI's `Domain0 Next Address` is `0x80200000` — the ELF path needs no 4 MiB alignment; `0x80400000` is not required).
- **Entry registers:** `a0` = hart id = `0`, `a1` = FDT pointer = `0x8fe00000` (at `-m 256M`), `sstatus` = `0x80006000`, **`sstatus.SIE` = 0 at entry** — the rv64 contract holds.
- **FDT:** `timebase-frequency` = `10000000` is a property of `/cpus` (depth 2), as on rv64. **`/chosen/linux,initrd-start` and `linux,initrd-end` are 64-bit properties here (len 8)**: `0x88200000..0x88200040` with `-m 256M`. The root carries `#address-cells`/`#size-cells`; OpenSBI adds `reserved-memory` (`mmode_resv0/1`); devices `serial@10000000`, `plic@c000000`, `clint@2000000` — the rv64 `virt` device set.
- **SBI legacy putchar** (EID `1`, FID `0`): works — every spike line above came through it.
- **TIME extension:** `set_timer` with the deadline split (low word `a0`, high word `a1`) returns `0`; the S-timer trap arrives with **`scause = 0x80000005`**; re-armed from the handler at `timebase/100` it counted ticks at 100 Hz (86 ticks in the run, 300 in the timeout run). `rdtime` is readable in S-mode: `timeh` = `0` (time < 2^32 at boot), and the **`timeh`/`time`/`timeh` retry loop** reads consistently (direct words `0x00000000/0x000ae0ec`, loop value `0x00000000000b027a` a moment later).
- **`ebreak`:** delegated (MEDELEG bit 3). A norvc `ebreak` traps to `stvec` with `scause = 3` and **`sepc` advances 4**; a `c.ebreak` (`0x9002`) traps with `scause = 3` and **`sepc` advances 2**. The rv64 advance rule (length 4 when `instr & 3 == 3`, else 2) holds.
- **UART interrupt:** with the 16550 at `0x10000000` (`IER = 1`), PLIC priority for source 10 = 1, the enable word at **`0x0c002080`** (hart 0, S-context 1) bit 10 set, threshold at `0x0c201000` = 0 and `sie.SEIE` on, an injected `'X'` raised an external interrupt (**`scause = 0x80000009`**): **claim at `0x0c201004` returned 10** and the byte read from `0x10000000` was `'X'`. PLIC, UART0 and their layout are identical to the rv64 `virt`.
- **Trap lessons carry over:** the `.balign 4` `trap_vector` trampoline (`call trap_handler; sret`) and the ordinary-function handler both work unchanged at 32-bit widths; the null-FDT re-entry guard was not exercised (no unexpected trap occurred).

**Real repo user app relocations.** `echo` built for the riscv32 user target (user JSON + the repo's user-rustflags shape; see the usrlib decision above): `file` reports `ELF 32-bit LSB pie executable, UCB RISC-V, RVC, soft-float ABI, static-pie linked`. Its dynamic table carries **`DT_RELA` (tag 7), `DT_RELASZ` = 408, `DT_RELACOUNT` = 34, `DT_RELAENT` = 12** and **no `DT_REL`**; `.rela.dyn` holds **34 entries, every one `R_RISCV_RELATIVE` (type 3)**. The plan's open question is settled: a repo user app on this target relocates through a `DT_RELA` table with `R_RISCV_RELATIVE` — exactly what M2's ELF32-`RELA` loader support and the riscv32 `ElfArch::apply_relocation` must serve.

**The **Unverified:** claims, settled or assigned** (plan "Today", item by item):

| Claim | Outcome |
|---|---|
| boots at `0x80200000` or needs `0x80400000` | **Settled:** `0x80200000` boots (spike above) |
| `a0`/`a1` carry hart id and FDT pointer | **Settled:** `a0 = 0`, `a1 = 0x8fe00000` |
| `/chosen/linux,initrd-start` 32- or 64-bit | **Settled:** 64-bit, len 8 |
| SBI legacy putchar, TIME with split deadline, `rdtime`/`rdtimeh` | **Settled:** all behave as expected (spike above) |
| PLIC, UART0, `timebase-frequency` match the rv64 `virt` | **Settled:** identical addresses and layout; timebase 10 MHz |
| `ebreak` delegated, `c.ebreak` 2 bytes | **Settled:** MEDELEG bit 3; len 4 / len 2 |
| repo user app relocates with `R_RISCV_RELATIVE` in a `DT_RELA` table | **Settled:** real `echo` app: `DT_RELA`, 34 × `R_RISCV_RELATIVE`, no `DT_REL` |
| `STACK_WORDS` 8192 words (32 KiB) enough | **Assigned:** M2 gate (silent stack-watermark tripwire) and M3 (peak-memory + watermark measurement). Not a stop. |
| the ROM size on this target | **Assigned:** M3 measures it from a real run (plan: "do not copy `255650`"). Not a stop. |
| which shared integration suites pass | **Assigned:** M3 classifies every test file. Not a stop. |

**Gates.**

Milestone commit: `5572a398`. Pre-commit runs on the staged tree, then the clean-head re-runs on the committed head (the verdicts below belong to `5572a398`; this record rides the follow-up docs commit):

- `suite.sh --no-quiet m0-check cargo xtask check` → **PASS**, exit 0, head `27d0a7a5` DIRTY-TREE (the staged tree is exactly the commit's content; log `target/suite-logs/m0-check.log`, 135 s). An earlier run of the same suite failed on the impl file's missing final newline — fixed at the cause, recorded in the friction log.
- `suite.sh m0-kernel-units cargo test -p kernel -- --test-threads=1` → **PASS**, exit 0, head `27d0a7a5` DIRTY-TREE (log `target/suite-logs/m0-kernel-units.log`: **852 passed; 0 failed**, including `elf32_a_rela_only_table_is_left_unrelocated_today`, confirmed individually).
- `suite.sh m0-check-clean cargo xtask check` → **PASS**, exit 0, head `5572a398`, tree clean, 30 s (log `target/suite-logs/m0-check-clean.log`: all stages green).
- `suite.sh m0-kernel-units-clean cargo test -p kernel -- --test-threads=1` → **PASS**, exit 0, head `5572a398`, tree clean, 1 s (log `target/suite-logs/m0-kernel-units-clean.log`: **852 passed; 0 failed**).

The clean-head verdicts are the milestone's gate evidence.

### M1 — the riscv32 kernel prints its banner

**Edits (the repo).**

- New crate `arch/riscv/riscv32/`, the 32-bit copy of the riscv64 banner stage: `Cargo.toml` (deps `system`, `kernel`, `riscv-generic`, exactly riscv64's set), `build.rs` (emits `-T<linker.ld>` like riscv64's), `rosx-riscv32.json` and `rosx-riscv32-user.json` (the exact M0-recorded JSONs; the user one adds the two PIE keys), `linker.ld` at `0x80200000` with a 64 KiB `.stack` section, `src/boot.S` (hart-0-only entry, `sp` setup, `.bss` cleared with `sw` at step 4, `stvec` park trampoline at `.align 2` — the rv64 M0 lesson kept), `src/main.rs` (SBI console as `KernelOutput`, FDT sized by `declared_totalsize` then parsed allocation-free, `MemoryBlocks` carved around the initrd and the FDT's reserved ranges, `bootstrap` → `[KERNEL] Initializing` → ROM validate → `[ROM] addr=… size=… files=…` → SBI shutdown — the rv64 banner-stage shape at 32-bit widths), `src/virt.rs` (`UART0`/`UART0_LEN` re-export, `PLIC`, `S_CONTEXT`), `src/init.cfg` (copy of riscv64's, unread by M1's kernel). No `cpu.rs`, `elf_arch.rs`, `interrupts.rs`, `trap.S` or `context_switching.S` yet — those are M2.
- `arch/riscv/riscv-generic`: the `#[cfg(target_arch = "riscv64")]` gates on the CSR read/write helpers and on `ecall`/`console_putchar`/`shutdown` widen to `any(target_arch = "riscv32", target_arch = "riscv64")`; `csr::read_time` gains an RV32 variant (the `timeh`/`time`/`timeh` retry loop the M0 spike proved) and `sbi::set_timer` gains an RV32 variant (deadline low word in `a0`, high word in `a1`, also M0-proven). The rv64 variants are byte-identical to before. The pure tick-arithmetic module stays M2, as the plan places it there.
- `arch/riscv/riscv-runner`: the x86-runner `Arch`-enum pattern — `RiscvArch::{Riscv64, Riscv32}`, `RISCV32_FACTS` with the plan's exact `PlatformFacts`, `pub static RISCV32`, and the refusal/ROM messages rebuilt from `facts.name` so both ports read naturally. New tests pin the riscv32 facts, the riscv32 command vector (`qemu-system-riscv32 -machine virt -cpu rv32 …`, identical elsewhere to the rv64 vector), the riscv32 boot-medium resolution, and the shared capability/flow assertions.
- `arch/runner-registry`: `RUNNERS` 3 → 4 with `&riscv_runner::RISCV32`; the `find` and order tests updated (count, order, `find`).
- `xtask`: `arch-rules.txt` gains `riscv32: input-protocol kernel memory-flat riscv-generic system vfs-protocol` (riscv64's row); `HAZARD_ROOTS` gains `arch/riscv/riscv32/`; `spec_of` picks the roster by the runner's `flow_support().boot_disk` fact (`false` → the riscv roster, `true` → `BOOTSTRAP_APPS`) instead of a second name test, per the plan; the usage text lists `riscv32` for `build` and `run`; the workspace gains the member; `.cargo/config.toml` gains `[target.rosx-riscv32-user]`.
- `usrlib/src/arch/mod.rs`: the cfg gate widens to `any(target_arch = "riscv32", target_arch = "riscv64")` reusing `riscv64.rs` — the deviation recorded under Decisions taken.
- `tests-integration/src/arch.rs`: the two registry-name pins (the panic text and `the_valid_values_text_is_the_registry_names_in_order`) now include `riscv32` — a direct consequence of the registry change; the full harness coverage (console, per-arch arms, ROM-size constant, classification) stays M3.
- `xtask/style-baseline.txt`: riscv-generic `unsafe` 8 → 9, riscv32 `unsafe` 0 → 7, with `docs/decisions/gate-baseline-unsafe-raised-2026-12-25-2.md`.

**New `unsafe` tokens (recorded per `record-unsafe-or-baseline-raise`).**

- `arch/riscv/riscv-generic/src/csr.rs:111` — the RV32 `read_time` retry loop reads the `timeh`/`time`/`timeh` CSRs through inline asm; CSR access has no safe Rust equivalent, and the M0 spike proved the loop reads consistently.
- `arch/riscv/riscv32/src/main.rs:31` — `#[unsafe(no_mangle)]` on `kernel_main`, the symbol `boot.S` calls.
- `arch/riscv/riscv32/src/main.rs:44` — `window_at(initrd.start, initrd.size)`: the initrd window the FDT declares, turned into a slice for `rom::validate`; the firmware never reclaims it.
- `arch/riscv/riscv32/src/main.rs:57` — the `unsafe extern "C"` block declaring the `kernel_phys_end` linker symbol.
- `arch/riscv/riscv32/src/main.rs:69` — `unsafe fn window_at`, the single physical-address-to-slice seam (doc comment links `docs/rationale/riscv-machine-seams.md`).
- `arch/riscv/riscv32/src/main.rs:70` — `core::slice::from_raw_parts` inside `window_at`.
- `arch/riscv/riscv32/src/main.rs:74` and `:77` — the two `window_at` calls in `fdt_blob` (the 8-byte header window, then the full blob at the declared size).
- (`kernel/src/elf/mod.rs:923` is M0's test-builder token, already recorded in the M0 section above; `new-unsafe.sh` lists it because its base is `main`.)

**By-hand run (the M1 gate's QEMU line).** `cargo xtask build riscv32` packed the ROM (`target/rosx-riscv32-user/rom.img`, 36 roster apps + `unpack.recipe` + `init.cfg`) and built the kernel; `cargo xtask run riscv32` (exit 0, SBI shutdown) printed, after the OpenSBI banner:

```
[MEMORY] Region: 0x88200000-0x88545448 (3349 KB)
[MEMORY] Region: 0x80216490-0x88200000 (130982 KB)
[MEMORY] Region: 0x88545448-0x90000000 (125674 KB)
[MEMORY] Total: 253 MB
[KERNEL] Bootstrapped
[KERNEL] Initializing
[ROM] addr=0x88200000 size=3429448 files=38
```

`files=38` = 36 apps + `unpack.recipe` + `init.cfg`, the riscv64 flow's shape; the ROM lands at `0x88200000` under `-m 256M`, matching the M0 spike's initrd property. The ROM size (3429448) is recorded here as a measurement, but the plan assigns the riscv32 ROM-size *constant* to M3 ("measure from a real run").

**Gates.**

- `suite.sh m1-check cargo xtask check` → **PASS**, exit 0, head `947c17c5` DIRTY-TREE (staged tree = the commit's content; log `target/suite-logs/m1-check.log`, 46 s: all stages green, kernel units **852 passed; 0 failed**, tests-integration units **118 passed; 0 failed** including the re-pinned registry names).
- `suite.sh m1-riscv-units cargo test -p riscv-generic -p riscv-runner -p runner-registry` → **PASS**, exit 0, head `947c17c5` DIRTY-TREE (log `target/suite-logs/m1-riscv-units.log`, 1 s: **41 + 13 + 2 passed; 0 failed**, including the new riscv32 facts/command-vector/boot-medium pins).
- `cargo xtask build riscv32` → kernel ELF + ROM (above).
- By-hand `cargo xtask run riscv32` → the banner and `[ROM]` line above, exit 0.

Clean-head re-runs on the committed head `5098ca06` (tree clean; the by-hand build/run above ran on byte-identical tree content — the commit adds only this log, the baseline and the decision record):

- `suite.sh m1-check-clean cargo xtask check` → **PASS**, exit 0, head `5098ca06`, 29 s (log `target/suite-logs/m1-check-clean.log`: all stages green).
- `suite.sh m1-riscv-units-clean cargo test -p riscv-generic -p riscv-runner -p runner-registry` → **PASS**, exit 0, head `5098ca06`, 1 s (log `target/suite-logs/m1-riscv-units-clean.log`: **41 + 13 + 2 passed; 0 failed**).

The clean-head verdicts are the milestone's gate evidence. Milestone SHA: `5098ca06`.

### M2 — traps, 32-bit tick, ELF32 RELA, `init` and the shell

**Edits (the repo).**

- `kernel/src/elf/structs.rs`: `Elf32Rela` (`r_offset`/`r_info` u32, `r_addend` i32 — 12 bytes) with its size test, mirroring `Elf64Rela`.
- `kernel/src/elf/mod.rs`: `apply_relocations32` learns `DT_RELA`/`DT_RELASZ` (explicit addend, 12-byte entries) next to `DT_REL`/`DT_RELSZ`, mirroring `apply_relocations64`; the `DT_RELA`/`DT_RELASZ` constants stay `i64` and the 32-bit match arms cast (`as i32`), the idiom the M0 test builder already used. The M0 pin test flips: `elf32_a_rela_only_table_is_left_unrelocated_today` → `elf32_a_rela_only_table_is_relocated`, asserting one `apply_relocation` call with the entry's explicit addend. Two new boundary tests mirror the ELF64 ones (`load_into_rejects_an_elf32_rela_table_reaching_past_the_span`, `load_into_rejects_an_elf32_reloc_offset_reaching_past_the_span`), both answering `ElfError::MalformedSegment` with zero relocation calls. The i386 `REL` regression test is untouched and its code path is byte-identical (the RELA arms are purely additive; an i386 image carries `DT_REL`, never `DT_RELA`).
- `arch/riscv/riscv-generic/src/tick.rs`: the pure 64-bit-on-32 tick arithmetic the plan places here — `wrapping_add(high, low, delta)` (the low-word sum's carry already includes the delta's high word) and `le(a, b)` (explicit word comparison; tuple `PartialOrd` is not const-stable) — with five host tests. No atomics live here; the port holds the state.
- `arch/riscv/riscv32/src/trap.S`: the 128-byte trap frame — 30 GP registers at slots 0–29, `sstatus.SPP` (bit 8) at slot 30, `sepc` at slot 31 — `sw`/`lw` throughout, `.balign 4` `trap_vector` (the rv64 M0 lesson: a 2-byte-aligned stvec target is reserved mode), exit restores `sepc` and `SPP` before `sret` and sets `SPIE` unconditionally.
- `arch/riscv/riscv32/src/context_switching.S`: the 60-byte frame — `ra`, `s0`–`s11`, `a0`, `a1` (15 slots, matching `Cpu::initialize_stack`'s slot indices 0/13/14), SIE cleared on the way in.
- `arch/riscv/riscv32/src/cpu.rs`: the `Cpu` impl — `FRAME_BYTES` 60, `initialize_stack`, `swap_context` (the same register-comment asm wrapper as rv64), interrupt-flag helpers over `sstatus.SIE`, `halt` = `wfi`, `get_system_time` = `u64` from the two-word clock.
- `arch/riscv/riscv32/src/elf_arch.rs`: `Riscv32ElfArch` — `R_RISCV_RELATIVE` (3) writes `base + addend` as a `u32` (the M0 relocation fact: the real app's 34 entries are all type 3 in a `DT_RELA` table); `image_loaded` runs `fence.i`.
- `arch/riscv/riscv32/src/interrupt_controller.rs`: `PlicController` over the rv64 `virt` PLIC (the M0 spike proved source 10 at S-context 1; the enable layout is the context-major one `riscv-generic::plic` already serves).
- `arch/riscv/riscv32/src/interrupts.rs`: the per-port 32-bit tick state — `SYSTEM_TIME_MS` as high/low `AtomicU32` words read with a high-low-high retry, `NEXT_DEADLINE` as two words, `TIMEBASE_HZ` as one `u32` (10 MHz fits); the tick is the SBI TIME call re-armed from the S-timer trap at 100 Hz, resyncing when the deadline falls behind (`riscv-generic::tick`), exactly as `docs/decisions/riscv-tick-is-the-sbi-timer.md` says; `scause` constants `0x8000_0005`/`0x8000_0009`; `trap_dispatch` is an ordinary function called from the trampoline (rv64 M0 lesson 2 — a `noreturn` inline-`sret` handler drops its epilogue); the `ebreak` arm advances `sepc` by 4 when `instr & 3 == 3`, else 2 (M0 spike fact). The high-low-high retry is sound on this port because the only writer (the timer handler) runs inside the trap window with SIE=0 on a single hart: a reader sees either the whole pre-trap snapshot or the whole post-trap state, and a mismatched high pair retries. No `AtomicU64` anywhere — `HAZARD_ROOTS` enforces it from M1 on.
- `arch/riscv/riscv32/src/main.rs`: the full boot — `Platform` impl (`Cpu = Riscv32`, `ElfArch = Riscv32ElfArch`, `PortIo = NoPortIo`, `MlfqStrategy`, `FlatMemory`, the UART memory range in `IO_POOL` for `uartd`'s `IoWindow::acquire_memory`), `kstatsd` and `kpiped` scheduled, `init` loaded from the ROM with `init\0rom:init.cfg\0` as argv, `kernel.start()`.
- `arch/riscv/riscv32/src/boot.S`: `stvec` now points at `trap_vector` (the M1 park trampoline is gone).
- `usrlib`: `src/arch/riscv32.rs` — the copy-first `ebreak` stub; `src/arch/mod.rs` gates `riscv64.rs` and `riscv32.rs` separately (supersedes M1's shared gate, recorded under Decisions taken).
- `xtask/style-baseline.txt`: riscv32 `unsafe` 7 → 18, kernel 383 → 384, usrlib 71 → 72, with `docs/decisions/gate-baseline-unsafe-raised-2026-12-25-3.md`.

**New `unsafe` tokens (recorded per `record-unsafe-or-baseline-raise`).**

- `arch/riscv/riscv32/src/cpu.rs:44` — `initialize_stack` writes the initial task frame (entry point, params) through raw stack slots; the slot layout is the contract with `context_switching.S`.
- `arch/riscv/riscv32/src/cpu.rs:59` — the `swap_context` wrapper: the context switch is a bare register save/restore in the assembly pair; no safe Rust equivalent.
- `arch/riscv/riscv32/src/cpu.rs:71` — `halt`'s `wfi`.
- `arch/riscv/riscv32/src/cpu.rs:83` — the `unsafe extern "C"` declaration of `swap_context`.
- `arch/riscv/riscv32/src/elf_arch.rs:13` — `apply_relocation` writes `base + addend` through a raw pointer; the loader bounds-checked the patch site against the image span before the call.
- `arch/riscv/riscv32/src/elf_arch.rs:20` — `image_loaded`'s `fence.i` after the relocated image is written.
- `arch/riscv/riscv32/src/interrupt_controller.rs:14` — `Plic::new` over the PLIC MMIO base.
- `arch/riscv/riscv32/src/interrupts.rs:110` — `#[unsafe(no_mangle)]` on `trap_dispatch`, the symbol `trap.S` calls.
- `arch/riscv/riscv32/src/interrupts.rs:112` — the `&mut *frame` deref of the 128-byte frame `trap.S` built on the kernel stack.
- `arch/riscv/riscv32/src/interrupts.rs:119` — `read_unaligned` of the trapped instruction at `sepc` for the `ebreak` advance rule (4 when `instr & 3 == 3`, else 2 — the M0 spike's len-4/len-2 fact).
- `arch/riscv/riscv32/src/interrupts.rs:130` — `Plic::new` in the external-trap arm.
- `kernel/src/elf/mod.rs:980` — the `unsafe` block in the test builder `build_elf32_with_rela_pointing`, which rewrites the synthetic image's `DT_RELA`/`DT_RELASZ` entries through `write_at`; it mirrors `build_elf_with_rela_pointing`. Test code gets no exemption.
- `usrlib/src/arch/riscv32.rs:3` — the `ebreak` syscall stub's `norvc` asm block, a literal copy of `riscv64.rs`.
- (`arch/riscv/riscv32/src/main.rs` carries the same seven M1-recorded seams — `no_mangle` entry, initrd window, `kernel_phys_end` extern, `window_at` and its two `fdt_blob` calls — at lines 59/65/102/114/115/119/122 after the full-boot rewrite; `kernel/src/elf/mod.rs:947` is M0's builder token shifted by the loader edit; `arch/riscv/riscv-generic/src/csr.rs:111` is M1's.)

**M2 design-review invariants** (docs-for.sh mapping: `kernel/src/elf/*` → memory.md §2, §4), each with the code that keeps it true: the loader change is kernel-internal — the `ElfArch` trait and every wire format are unchanged, no ABI or syscall surface moves; the eager-load invariant holds because relocations apply inside `load_into` before it returns and the kernel retains no ELF bytes after a load; a malformed `RELA` table or reloc offset answers `ElfError::MalformedSegment` and never panics (checklist §2/§4, pinned by the two new boundary tests); the tick stays the SBI timer re-armed from the trap per `docs/decisions/riscv-tick-is-the-sbi-timer.md`; the port's tick state is `AtomicU32` words only, enforced by `HAZARD_ROOTS`.

**By-hand runs (the M2 gate's QEMU line).** `cargo xtask build riscv32` packs the ROM and builds the kernel. Boot log (run 3, the final tree; runs 1–2 on the pre-`riscv32.rs` tree showed the same chain):

```
[KERNEL] Starting
[INIT] boot config rom:init.cfg
[INIT] starting rom:vfsd
[INIT] vfs ready
[INIT] starting rom:inputd
[INIT] input ready
[INIT] starting rom:uartd
[UARTD] irq 10 events bound to irq/irq10
[INIT] uart/uartd0 ready
[INIT] running rom:mount
[VFSD] mounted ram volume at /
mount ok device=ram dir=/
[INIT] handing over to /bin/shell
[ROM] released addr=0x88200000 bytes=3429424
rose> ps
9 processes, 5868 KiB accounted
```

The prompt appears over the UART and typed input echoes and executes (`ps` lists the nine processes; runs 1–2 additionally proved the interrupt path end to end — the keystrokes arrive through PLIC source 10). The gate's negative conditions hold on every capture: no `[IRQGUARD]`, no panic, no stack-watermark tripwire line (the `STACK_WORDS` sufficiency question M0 assigned here is answered by a silent boot plus a working shell). `echo` answers `Unknown command` by name — `SEARCH_PATH` excludes `Directory::Srv` on every platform, so that is the shared design, not a port gap. Transcripts: `/home/ghisi/tmp/opencode/riscv32-m2-run{1,2,3}.log`.

**Gates.**

- `suite.sh m2-check cargo xtask check` → **PASS**, exit 0, head `7fe6b030` DIRTY-TREE (log `target/suite-logs/m2-check.log`, 46 s: all stages green, kernel units **855 passed; 0 failed** — the flipped pin test and the two new boundary tests included, tests-integration units green).
- `suite.sh m2-kernel-units cargo test -p kernel -- --test-threads=1` → **PASS**, exit 0, head `7fe6b030` DIRTY-TREE (log `target/suite-logs/m2-kernel-units.log`: **855 passed; 0 failed**).
- `suite.sh m2-generic-units cargo test -p riscv-generic` → **PASS**, exit 0, head `7fe6b030` DIRTY-TREE (log `target/suite-logs/m2-generic-units.log`: **46 passed; 0 failed**, the five new tick tests included).
- `cargo xtask build riscv32` → kernel ELF + ROM (above).
- By-hand `cargo xtask run riscv32` → the boot log above, prompt and working `ps`.

Clean-head re-runs on the committed head `11f52f79` (tree clean; the by-hand runs above ran on byte-identical tree content — the commit adds only this log, the baseline and the decision record):

- `suite.sh m2-check-clean cargo xtask check` → **PASS**, exit 0, head `11f52f79`, 28 s (log `target/suite-logs/m2-check-clean.log`: all stages green).
- `suite.sh m2-kernel-units-clean cargo test -p kernel -- --test-threads=1` → **PASS**, exit 0, head `11f52f79` (log `target/suite-logs/m2-kernel-units-clean.log`: **855 passed; 0 failed**).
- `suite.sh m2-generic-units-clean cargo test -p riscv-generic` → **PASS**, exit 0, head `11f52f79` (log `target/suite-logs/m2-generic-units-clean.log`: **46 passed; 0 failed**).
- By-hand `cargo xtask run riscv32` on the clean head → `[INIT]` plan, `rose>` prompt, working `ps` (9 processes), zero `[IRQGUARD]`/panic/watermark matches (transcript `/home/ghisi/tmp/opencode/riscv32-m2-run4-clean.log`).

The clean-head verdicts are the milestone's gate evidence. Milestone SHA: `11f52f79`.

### M3 — harness, integration parity and CI

**Edits (the repo).**

- `tests-integration/src/console/mod.rs`: `Console::for_arch` arms `"riscv64" | "riscv32"` onto the UART console (`UartStdio` + `UartKeys`, direct delivery); the console-selection pin test now loops both riscv arches (`both_riscv_arches_select_the_uart_console_with_direct_delivery`).
- `tests-integration/tests/mmio_probe.rs`: all three refusal matches take `"riscv64" | "riscv32"` — riscv32's `IO_POOL` carries only the UART memory range, the same shape as riscv64, so the refusals are the same (verified against `arch/riscv/riscv32/src/main.rs`'s pool, not copied blind; the suite run below proves the expectations on the real port).
- `tests-integration/tests/rom_release.rs`: `"riscv32" => 253930` in `pinned_free`, measured from real runs (below), not copied from any other arch.
- `tests-integration/tests/boot_and_exit_status.rs`: `requires_full_app_set` accepts `"riscv64" | "riscv32"` (the riscv32 ROM packs the same `RISCV64_APPS` roster — the xtask selection keys on the `boot_disk` fact, M1); the two skip messages that named riscv64 specifically now name the riscv ports, so they stay true when riscv32 skips.
- `.github/package-riscv32.sh`, `.github/riscv32-run.sh`: the riscv64 pair mirrored — the run template carries the pinned virt command with `qemu-system-riscv32`/`-cpu rv32`, copied from `arch/riscv/riscv-runner/src/lib.rs` (the single authority), and names its source in the drift todo.
- `.github/workflows/ci.yml`: `build-riscv32` (build + push-only package staging + artifact upload, mirroring `build-riscv64`) and `test-riscv32-integration` (the riscv64 job with `ROSX_ARCH=riscv32` and the riscv32 kernel path); the `release` job gains `build-riscv32` in `needs`, a `rosx-riscv32` artifact download, the `rosx-riscv32.tar.gz` packaging step (same find-run.sh-by-name shape as riscv64) and the tarball in the release files.
- `.github/workflows/build-artifacts.yml`: `build-riscv32` mirroring `build-riscv64` (build, stage, upload with the same comments and `retention-days`).
- `docs/todo/release-run-sh-drifts-from-the-riscv-runner.md`: generalized to both run.sh templates (the drift check stays open, now covering the riscv32 copy too).

**The classification of every test file under `tests-integration/tests/` (43 files), as the plan demands.** No file is skipped without a stated reason and none fails:

- **Runs on riscv32 (17):** `boot_and_exit_status`, `ctrl_c`, `ipc_bugs`, `ipc_bulk`, `ipc_listing`, `ipc_ping`, `ipc_random`, `ipc_vfs`, `ipc_wake_latency`, `kstats_mem`, `mmio_probe`, `pipes`, `ps_listing`, `rom_release`, `shell_background`, `shell_single_shots`, `waitset_timer_order`. (`ipc_bugs` and `ipc_listing` carry per-test `requires_ne2k` guards: their ipd-dependent cases self-skip, the rest run.) The suite run below proves each of these boots QEMU for real — the elapsed-time column separates them from the self-skipping files (0.66–5.57 s per file against 0.00 s).
- **Skipped — NE2K, stated reason `skip <case>: riscv32 does not provide the Ne2k capability` (8):** `arp_slirp`, `arp_watch`, `ip_arp_retry`, `ip_inject`, `ip_slirp`, `ne2k_smoke`, `ne2k_watch`, `tcp_slirp`.
- **Skipped — ATA, stated reason `skip <case>: riscv32 does not provide the Ata capability` (8):** `ata_identify`, `ata_read`, `ata_write`, `blockd_refresh_witness`, `expose_corrupt_hdd`, `fat_partition_flow`, `partitioned_hdd_flow`, `vfs_hdd_flow`.
- **Skipped — boot disk, stated reason `skip <case>: riscv32 has no boot disk, so the disk-boot flow does not exist here` (4):** `disk_boot`, `elf_launch_failure`, `ram_root`, `ted_edit`.
- **Ignored on every arch by their own `#[ignore]` (6):** `ata_stress`, `stress_mixed_preemption` (stress workloads), `bench_allocator`, `bench_baseline`, `fsbench`, `measure_boot` (benchmark/history gates).

**Measurements from real runs (the M0-assigned questions).**

- The `rom_release` pinned free constant: `mem` after ROM release reads `free: 253930 KiB` on three consecutive boots (transcript `/home/ghisi/tmp/opencode/riscv32-m3-mem.log` and two repeats) — stable, pinned at `253930`; the release returns ~3349 KiB (the 3429424-byte ROM page-rounded), so a release that never happens sits far below the pin.
- Peak memory during unpack: the post-unpack KSTATSD snapshot on the real boot reads `used: 5930 KiB (2%)`, `free: 253930 KiB`, `total: 259861 KiB`, `largest free block: 253797 KiB`, `free blocks: 29`, with vfsd — the process holding the unpacked ram volume — accounted at 5238 KiB (`ps` in the same transcript). The kernel heap never approaches the 256 MiB machine memory during unpack.
- The `STACK_WORDS` watermark: the M2 gate's silent boot plus these M3 runs carry no tripwire line — `STACK_WORDS` 12288 words (48 KiB on 32-bit) is sufficient; the question M0 assigned here is closed by the silent runs, pinned by the `0xDEAD_BEEF` fill and the absence of any watermark line in every transcript.

**Gates.**

- `cargo xtask build riscv32` → kernel ELF + ROM, unchanged kernel (cached).
- `suite.sh m3-riscv32-integration` with `ROSX_ARCH=riscv32 ROSX_KERNEL_ELF=<abs path>` → **PASS**, exit 0, head `577dc90e` DIRTY-TREE, 43 s (log `target/suite-logs/m3-riscv32-integration.log`: **184 passed; 0 failed**, 6 ignored files as classified; every "runs" file above shows a real QEMU boot by its elapsed time).
- `cargo test -p tests-integration --lib` → **PASS**, 118 passed (the console pin test renamed and looped over both riscv arches).
- `suite.sh m3-x86_64-integration cargo xtask test` → **PASS**, exit 0, head `577dc90e` DIRTY-TREE, 396 s (log `target/suite-logs/m3-x86_64-integration.log`: the x86_64 suite unchanged — apps, ROM, kernel and the full integration suite green).
- `suite.sh m3-riscv64-integration` with `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs path>` → **PASS**, exit 0, head `577dc90e` DIRTY-TREE, 37 s (log `target/suite-logs/m3-riscv64-integration.log`: **0 failed**; `boot_and_exit_status` 5.13 s, `mmio_probe` 1.94 s, `rom_release` 0.64 s — the real boots ran; the riscv64 arms are untouched by the M3 edits, which only widen match patterns and skip-message wording).
- `suite.sh m3-check cargo xtask check` → **PASS**, exit 0, head `577dc90e` DIRTY-TREE, 27 s (log `target/suite-logs/m3-check.log`: all stages green — kernel units 855, tests-integration units 118).

The first riscv64 attempt in the same background chain failed exit=101 with `ROSX_KERNEL_ELF ... could not be canonicalized` — the worktree had no riscv64 kernel built yet; `cargo xtask build riscv64` then the rerun above is the verdict.

Clean-head re-runs on the committed head `0bd19cc9`:

- `suite.sh m3-check-clean cargo xtask check` → **PASS**, exit 0, head `0bd19cc9`, 26 s (log `target/suite-logs/m3-check-clean.log`: all stages green).
- `suite.sh m3-riscv32-integration-clean` → **FAIL**, exit 101, 96 s (log `target/suite-logs/m3-riscv32-integration-clean.log`): `ctrl_c_cases_share_one_session` timed out 30 s waiting for `rose>`. The failing binary is hash-identical to the one that passed (`ctrl_c-91eb5294838a1bbf`) and the tree content is identical — a flake in the catalogued-flaky `ctrl_c` area (`plans/integration-flakiness-assessment-2026-11-20.md`), not a regression.
- `suite.sh m3-riscv32-integration-clean2` (the rerun the flakiness guidance prescribes, same kernel) → **PASS**, exit 0, head `0bd19cc9`, 38 s (log `target/suite-logs/m3-riscv32-integration-clean2.log`: **184 passed; 0 failed**).
- `suite.sh m3-riscv64-integration-clean` → **PASS**, exit 0, head `0bd19cc9`, 38 s (log `target/suite-logs/m3-riscv64-integration-clean.log`: 0 failed).
- CI on the pushed head: run 51833426853 **success** — the new `Build Kernel (riscv32)` and `Integration Tests (riscv32)` jobs pass on GitHub Actions alongside every existing job.

The clean-head verdicts are the milestone's gate evidence. Milestone SHA: `0bd19cc9`.

### M4 — docs and records

**Edits (the repo).**

- `docs/architecture/riscv32-virt.md`: the port's invariants and design, mirroring `riscv64-virt.md`'s shape and naming every place where 32 bits changes a mechanism — the two-word `AtomicU32` clock state with the high-low-high retry and its single-hart soundness argument (`HAZARD_ROOTS` gate-enforced), the `timeh`/`time` retry clock read and the `a0`/`a1` deadline split, the 128-byte trap frame with `sepc`/SPP in the last two slots and the aligned `stvec`, the 60-byte switch frame, the `DT_RELA`/`DT_RELASZ` relocation path with the `u32` `R_RISCV_RELATIVE` patch and `fence.i`, the `ebreak` 4-or-2 advance rule, the 48 KiB `STACK_WORDS` with the silent tripwire, and the shared-crate tick math.
- `docs/architecture/riscv64-virt.md`: cross-link to the riscv32 doc under the title.
- `docs/architecture/boot-media-and-harness.md`: the release-assets paragraph now states four assets (`rosx-riscv32.tar.gz` added) and the `build-riscv32` wait — the doc matches the CI M3 landed.
- `docs/decisions/riscv-has-no-isa-audit-yet.md`, `riscv-single-hart-no-smp.md`, `riscv-tick-is-the-sbi-timer.md`: a `## Revisit (2026-12-25, M4 of plans/riscv32-virt-port.md)` note on each — the riscv32 port inherits all three choices, each note names the 32-bit mechanism the decision now covers (the hazard-token enforcement, the single-hart soundness of the clock retry, the split-deadline/word-state tick shapes) and leaves the original `revisit-when` trigger standing.
- `AGENTS.md`: the RISC-V platform-status line, a new invariant-index line for the riscv32 port, and the toolchain/boot-media notes (riscv32 targets, "the riscv ports chain-boot nothing") — see the deviation below.

**Deviation (recorded per the plan's own rule).** The plan places the `AGENTS.md` invariant line and the README table "as a proposal that lands after approval in its own commit". `check-style` enforces that every `docs/architecture/*.md` is linked from the AGENTS.md invariant index — `m4-check` failed on its first run with `docs/architecture/riscv32-virt.md is not linked from the AGENTS.md invariant index`, and the gate is not loosened. Resolution: the AGENTS.md changes land in this commit as the gate's minimum (the platform-status line, the invariant-index line, the two toolchain notes — all factual updates the port makes true), and the **README table stays a proposal** presented to the maintainer at the plan's end (it is not gate-enforced). The proposed README text is recorded here so the approval carries the exact wording:

> `| RISC-V | `riscv64` and `riscv32` boot to the shell on QEMU `virt` under OpenSBI (ramfs root, no block driver); `docs/architecture/riscv64-virt.md`, `docs/architecture/riscv32-virt.md` |`

(replacing the current row, whose "in progress under `plans/riscv64-virt-port.md`" is stale — the riscv64 port is complete). The `cargo xtask run riscv64` comment line and the boot-media example section could gain a `cargo xtask run riscv32` row and a `qemu-system-riscv32` example the same way; both are cosmetic and fold into the same approval.

**Gate.**

- `suite.sh m4-check cargo xtask check` → first run **FAIL** (the missing AGENTS.md link, above), then **PASS**, exit 0, head `1e38f945` DIRTY-TREE, 27 s (log `target/suite-logs/m4-check.log`: all stages green).
- `suite.sh m4-check-clean cargo xtask check` → **PASS**, exit 0, head `01da3a99`, 26 s (log `target/suite-logs/m4-check-clean.log`: all stages green).

The clean-head verdict is the milestone's gate evidence. Milestone SHA: `01da3a99`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

- `suite.sh v-verify cargo xtask verify` → **PASS**, exit 0, head `7cbb3af7` (the final head, tree clean), 804 s (log `target/suite-logs/v-verify.log`, verdict re-read with `verdict.sh v-verify`).
- The run covers every stage the merge needs: the full gate (check-style, check-arch, check-modes, check-skills, check-help, skill-smoke, check-raw-surface, usrlib default surface, check-isa with the 486 audit clean on the kernel and 51 user ELFs), build + integration on **all four registered arches** (x86_64, x86_32, riscv64, riscv32 — the riscv32 leg is this port's first full-suite integration inside `verify`), and the boot-test checkpoint suite (15/15 PASS, including the deliberate-failure rows that must report failure). Zero failed test results in the log.

The plan is complete on merge: the riscv32 port boots to the shell, passes the shared integration suite and ships with CI build, integration and release-package jobs. The verify run above is the evidence for head `7cbb3af7`; this verdict commit only records it.

## Review rounds

Round 1 — head `742c52a2`, review 6510077945 (rghisi), 2026-12-25.

- **Required:** `memory_blocks` computed the top of RAM in `usize`; on a `-m 2G` machine the sum `0x80000000 + 0x80000000` wraps to 0, the free-span walk finds nothing, and the kernel panics with `allocation error` (`kernel/src/memory/memory_manager.rs:21`). No gate could see it: every boot in the harness and the suites uses the runner's fixed `-m 256M`. Fixed in `723adb1e` — the sum in `u64`, clamped to `usize::MAX`. Clamp over panic because QEMU `virt` keeps the initrd low (`kernel_entry + MIN(mem/2, cap)` — a 128 MiB cap in QEMU 8.2.2, 512 MiB in newer ones; the cap exists so the initrd never lands outside lowmem), so the addressable prefix is fully bootable. The reviewer's QEMU 8.2.2 scenario, UART input injected: `-m 2G` reaches `rose>` with `Total: 2045 MB`, free spans ending at `0xffffffff`, `ps` → 9 processes; `-m 256M` is bit-identical to the pre-fix map (`Total: 253 MB`). The reviewer's own boots at `-m 3G` and `-m 8G` on `723adb1e` both report `Total: 2045 MB`: because RAM starts at `0x80000000`, the clamp applies from **2 GiB** of RAM — 4 GiB is the address limit, not the RAM limit. The `723adb1e` commit message and the PR body then said 4 GiB; the doc and the body are corrected, the commit message stands as history.
- `suite.sh v-verify-fix cargo xtask verify` → **PASS**, exit 0, head `723adb1e`, 808 s (log `target/suite-logs/v-verify-fix.log`): the full gate, build + integration on all four arches, the 15/15 boot-test rows, zero failed test results.
- **Question — the M4 AGENTS.md text:** approved as-is by the maintainer in-session on 2026-12-25, retroactive; the gate-forced deviation stands as recorded in M4.
- Notes carried to round 2: the `subsystem-map.tsv` riscv32 row; the `STACK_WORDS` difference and the missing measured watermark depth (resolved below); the PR body's CI run id (fixed in the body refresh; round 2 confirmed it correct).

Between the rounds: `710ab34f` recorded the approved plan-boundary lesson (AGENTS.md Toolchain notes + `docs/rules-ledger.md`, docs only, maintainer-approved in-session on 2026-12-25).

Round 2 — head `723adb1e`, review 6510345569 (rghisi), 2026-12-25.

- **Required:** this section — the impl log carried no record of `710ab34f` or `723adb1e`, and the V section gave `7cbb3af7` as the final head.
- **No check pinned the clamp** (round-1 note). The computation moved to `riscv_generic::memmap::ram_top(start, size, address_max)` — `saturating_add`, then `min` — with three host tests: base `0x80000000` with a 2 GiB size and limit `0xffffffff` clamps to `0xffffffff` (the reviewer's shape); under the limit the plain sum (`0x90000000` at 256 MiB); a `u64::MAX` start saturates instead of wrapping. riscv-generic units 46 → 49. The riscv32 call site passes `usize::MAX as u64`; both by-hand boots (256M, 2G) re-run green on the refactor.
- **The RAM limit is now in the doc** (round-2 note): `docs/architecture/riscv32-virt.md`'s memory invariant states the `u64` sum, the clamp, and that at most 2 GiB of RAM is addressable with a larger machine booting on its prefix.
- **A lesson citation removed** (round-2 note): the `arch-family-dirs` M2 friction (the baseline ratchet refusing a pure rename) shows neither a milestone boundary nor a post-approval proposal, and the 2026-12-15 ledger row already records that event as a different rule; removed from the AGENTS.md line and the ledger row. The `irq-mask-standardization` M0 citation stands.
- **`subsystem-map.tsv` rows added** (round-1 note): `arch/riscv/riscv32/*` → `riscv32-virt.md`, `boot-media-and-harness.md`, `boot-plan.md`, sections 4,7, mirroring the riscv64 row; the `riscv-generic` row now lists `riscv32-virt.md` too.
- **The `STACK_WORDS` difference, recorded** (round-1 note): the plan (M0's Unverified claim) and the M0 table above give `STACK_WORDS` as 8192 words (32 KiB) on a 32-bit target — that is the **64-bit** value. The kernel's 32-bit branch sets **12288** words (48 KiB), raised from 4096 in `ab0ea6a9` (#114) before this port existed; x86_32 and riscv32 share it. M3's runs used the real 12288; the plan's claim was the error, and the real budget is larger than the plan assumed.
- **The measured watermark depth** (round-1 note; the plan's M3 asks to "measure peak memory during unpack and the watermark for `STACK_WORDS`", and M3 recorded the silent tripwire, which only proves no task reached the guard): measured with a throwaway print on `TaskStack::observe_depth` — not committed, reverted after the run — over a boot + `ps`/`ls /`/`ls /bin`/`help` session at `-m 256M`, transcript `/home/ghisi/tmp/opencode/riscv32-stackw-measure.log`: 10 task stacks deepened, the deepest suspended point **1551 words of 12288** — 6204 bytes ≈ 6.1 KiB of 48 KiB, 12.6% used, 87.4% headroom — zero tripwire lines beyond the measurement, no guard spill, no exhaustion panic, no `[IRQGUARD]`. The number is the deepest suspended stack pointer the kernel's own `deep_watermark` accounting observed; the guard panic remains the hard stop for true overflow between observations.
- `suite.sh r2-verify cargo xtask verify` → **PASS**, exit 0, head `456a8fea`, 817 s (log `target/suite-logs/r2-verify.log`): the full gate, build + integration on all four arches, the boot-test stage, zero failed test results. CI run 51853064132 on the same head: **success**. The verdict-recording commit right after this line is docs-only (this line), and its pre-commit hook re-ran the full gate on the clean tree.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | the plan's M0 asks for a real repo app built for the riscv32 user target, but `usrlib/src/arch/mod.rs` has no riscv32 module until M2, so no app compiled; resolved with a temporary cfg line reusing `riscv64.rs`, reverted after recording | PLAN-DEFECT | 1 round
M0 | spike run 1 injected stdin with immediate EOF (`echo -n X |`) and the byte never arrived (`bytes 0`, 300-tick timeout); delayed injection keeping stdin open (`(sleep 1; printf 'X'; sleep 8) |`) delivered it | ENV-TRAP | 1 round
M0 | the first PIE probe emitted no relocations at all — the optimizer folded the whole program away; realistic statics kept alive through `black_box` produced the shape, then confirmed on the real `echo` app | TASK | 1 round
M0 | the impl file was written without a final newline; `suite.sh m0-check cargo xtask check` failed on the check-style final-newline rule on its first run; fixed at the cause | TASK | 0
M1 | the M1 gate requires `cargo xtask build riscv32` to pack the ROM, but the plan places the usrlib riscv32 module in M2, so no roster app compiled for the user target; resolved by widening the usrlib arch cfg gate to reuse the width-independent `riscv64.rs` stub (the M0 probe had already proven it), deviation recorded under Decisions taken | PLAN-DEFECT | 2 rounds
M1 | every file written by the write tool again lacked a final newline; check-style caught all nine at once; fixed at the cause (repeat of the M0 TASK entry — the tool does not append one) | TASK | 1 round
M2 | the first `tick::wrapping_add` double-counted the carry (added the delta's high word on top of the low-word sum's carry) and one test expected 20 for 0x10+10; the host tests caught both before any QEMU run | TASK | 1 round
M2 | `echo` answered `Unknown command` on the fresh shell and looked like a port gap; `SEARCH_PATH` in `system::boot_disk` excludes `Directory::Srv` on every platform, so `echo` (a `/srv` app) is unfindable by name everywhere — investigated to the constant, not a defect | MISSING-FACT | 1 round
M2 | the write tool dropped final newlines on nine more files (third milestone in a row); check-style caught them in one run; fixed at the cause | TASK | 1 round
M3 | the chained background command ran the riscv64 suite before building the riscv64 kernel, so it failed exit=101 on the canonicalize check; built the kernel and reran to PASS | TASK | 1 round
M3 | the inserted build-riscv32 CI job first lacked the cache step's `with:` key and one indent level; a python yaml parse caught it before any commit | TASK | 1 round
M3 | the write tool dropped final newlines on the two new .github scripts (fourth milestone in a row); caught before the gate, fixed at the cause | TASK | 0
M3 | the clean-head riscv32 rerun failed once in `ctrl_c` (30 s `rose>` timeout) on a hash-identical binary; the catalogued-flake rerun passed — flake, not regression, both verdicts recorded | ENV-TRAP | 1 round
M4 | the plan makes the AGENTS.md invariant line a post-approval proposal, but check-style enforces the docs-architecture link and the gate failed its first run; the gate wins, the minimal AGENTS.md change lands in the milestone, the README table stays the proposal | PLAN-DEFECT | 1 round
review-1 | the `-m 2G` usize wrap was a width adaptation the port missed, and every boot in the harness and the suites uses the runner's fixed `-m 256M`, so no gate exercised a RAM top above `0xffffffff`; the reviewer's own `-m 2G` boot caught it | TASK | 1 round
review-2 | the round-1 fix pinned its clamp claim with manual boots only — no committed check fails if a later change restores the `usize` sum, and a manual boot is evidence of today, not a pin on tomorrow; moved to `riscv_generic::memmap::ram_top` with three host tests | TASK | 1 round
