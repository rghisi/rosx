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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | the plan's M0 asks for a real repo app built for the riscv32 user target, but `usrlib/src/arch/mod.rs` has no riscv32 module until M2, so no app compiled; resolved with a temporary cfg line reusing `riscv64.rs`, reverted after recording | PLAN-DEFECT | 1 round
M0 | spike run 1 injected stdin with immediate EOF (`echo -n X |`) and the byte never arrived (`bytes 0`, 300-tick timeout); delayed injection keeping stdin open (`(sleep 1; printf 'X'; sleep 8) |`) delivered it | ENV-TRAP | 1 round
M0 | the first PIE probe emitted no relocations at all — the optimizer folded the whole program away; realistic statics kept alive through `black_box` produced the shape, then confirmed on the real `echo` app | TASK | 1 round
M0 | the impl file was written without a final newline; `suite.sh m0-check cargo xtask check` failed on the check-style final-newline rule on its first run; fixed at the cause | TASK | 0
M1 | the M1 gate requires `cargo xtask build riscv32` to pack the ROM, but the plan places the usrlib riscv32 module in M2, so no roster app compiled for the user target; resolved by widening the usrlib arch cfg gate to reuse the width-independent `riscv64.rs` stub (the M0 probe had already proven it), deviation recorded under Decisions taken | PLAN-DEFECT | 2 rounds
M1 | every file written by the write tool again lacked a final newline; check-style caught all nine at once; fixed at the cause (repeat of the M0 TASK entry — the tool does not append one) | TASK | 1 round
